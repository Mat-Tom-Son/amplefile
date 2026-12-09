//! No tray watcher is present. Only a private D-Bus Notifications service runs.
use super::*;
use amplefile_core::Registry;
use amplefile_engine::{Harness, TurnRequest, TurnStatus};
use amplefile_host::HostClient;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use zbus::{blocking::connection, zvariant::Value as Variant};

#[derive(Debug)]
struct Notice {
    title: String,
    body: String,
    actions: Vec<String>,
}

struct Notifications(Arc<Mutex<Vec<Notice>>>);

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Notifications {
    #[allow(
        clippy::too_many_arguments,
        reason = "The D-Bus Notify method has a fixed signature"
    )]
    fn notify(
        &self,
        app_name: &str,
        _replaces_id: u32,
        _icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<String>,
        _hints: HashMap<String, Variant<'_>>,
        _expire_timeout: i32,
    ) -> u32 {
        assert_eq!(app_name, "AmpleFile");
        let mut receipts = self.0.lock().unwrap();
        receipts.push(Notice {
            title: summary.into(),
            body: body.into(),
            actions,
        });
        receipts.len() as u32
    }
}

pub fn scenario(evidence: &Path) -> Result<()> {
    let accessibility = atspi::Session::start()?;
    let notices = Arc::new(Mutex::new(Vec::new()));
    let _service = connection::Builder::session()?
        .name("org.freedesktop.Notifications")?
        .serve_at(
            "/org/freedesktop/Notifications",
            Notifications(notices.clone()),
        )?
        .build()?;
    let home = evidence.join("home");
    let folder = home.join("Notice Fixture");
    let profile = evidence.join("profile");
    let quit_profile = evidence.join("quit-profile");
    fs::create_dir_all(&folder)?;
    previously_onboarded(&profile)?;
    previously_onboarded(&quit_profile)?;
    fs::write(
        profile.join("desktop-preferences.json"),
        r#"{"closeToTray":false}"#,
    )?;
    let connected = Registry::connect(&profile, &folder)?;
    let exe = env::current_exe()?;
    let bin = evidence.join("bin");
    fs::create_dir(&bin)?;
    symlink(&exe, bin.join("claude"))?;
    let desktop = exe
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing binary directory")?
        .join("amplefile-desktop");
    let command = |profile: &Path| -> Result<Command> {
        let mut app = Command::new(&desktop);
        app.env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_CURRENT_DESKTOP", "GNOME")
            .env("AMPLEFILE_DESKTOP_STATE_DIR", profile)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env(
                "PATH",
                env::join_paths([bin.as_path(), Path::new("/usr/bin")])?,
            )
            .env_remove("WAYLAND_DISPLAY");
        Ok(app)
    };
    let mut first = WindowProcess(command(&profile)?.arg(&folder).spawn()?, profile.clone());
    let visible = |title: &str| {
        xd(&["search", "--onlyvisible", "--name", title])
            .ok()
            .filter(|v| !v.is_empty())
    };
    wait_until(|| visible("^Notice Fixture$").is_some(), "first window")?;
    let id = visible("^Notice Fixture$").unwrap();
    xd(&["windowfocus", &id])?;
    wait_for_first_paint(&id)?;
    let mut host = None;
    wait_until(
        || {
            host = HostClient::connect(&profile).ok();
            host.is_some()
        },
        "desktop Engine",
    )?;
    let host = host.unwrap();
    let turn = Uuid::new_v4();
    host.start_worker(
        TurnRequest {
            id: turn,
            chat_id: "chat-still-running".into(),
            cwd: folder.clone(),
            harness: Harness::ClaudeCode,
            prompt: "Crash continuity: Wait across closed windows".into(),
            model: Some("smoke-model".into()),
        },
        &connected.id,
    )?;
    wait_until(|| home.join("turn-started").is_file(), "running Worker")?;
    assert!(command(&profile)?.arg("--new-window").status()?.success());
    let mut second = None;
    wait_until(
        || {
            second = visible("^Notice Fixture$")
                .and_then(|windows| windows.lines().find(|win| *win != id).map(str::to_owned));
            second.is_some()
        },
        "second window at the current folder",
    )?;
    let second = second.ok_or("Missing second window")?;
    xd(&["windowfocus", &second])?;
    wait_for_first_paint(&second)?;
    xd(&["key", "ctrl+w"])?;
    wait_until(
        || xd(&["getwindowname", &second]).is_err(),
        "closed second window",
    )?;
    assert!(notices.lock().unwrap().is_empty());

    xd(&["windowfocus", &id, "key", "ctrl+comma"])?;
    accessibility.find(atspi::Role::Button, "Close Settings")?;
    assert!(notices.lock().unwrap().is_empty());
    accessibility.activate(atspi::Role::Button, "Close Settings")?;
    wait_until(
        || {
            accessibility
                .visible(atspi::Role::Button, "Close Settings")
                .is_ok_and(|open| !open)
        },
        "Settings dismissed while the file window remains open",
    )?;
    assert_eq!(visible("^Notice Fixture$").as_deref(), Some(id.as_str()));
    assert!(notices.lock().unwrap().is_empty());
    xd(&["windowfocus", &id, "key", "ctrl+w"])?;
    wait_until(
        || visible("^Notice Fixture$").is_none(),
        "last file window closed",
    )?;
    wait_until(
        || notices.lock().unwrap().len() == 1,
        "last-window notification",
    )?;
    wait_until(
        || first.0.try_wait().is_ok_and(|status| status.is_some()),
        "GPUI process exit",
    )?;
    assert!(first.0.wait()?.success(), "desktop exited with an error");
    assert_eq!(host.get(turn)?.status, TurnStatus::Running);
    {
        let receipts = notices.lock().unwrap();
        let notice = &receipts[0];
        assert_eq!(notice.title, "AmpleFile is still running");
        assert_eq!(
            notice.body,
            "Your Workers and the AmpleFile Agent can keep working in the background. Open AmpleFile again to bring back its window, or choose File → Quit to end it."
        );
        assert!(notice.actions.is_empty());
    }
    let preferences: Value =
        serde_json::from_slice(&fs::read(profile.join("desktop-preferences.json"))?)?;
    assert_eq!(
        preferences,
        json!({"closeToTray":false,"trayNoticeShown":true})
    );
    fs::write(home.join("release-turn"), b"go")?;
    wait_until(
        || {
            host.get(turn)
                .is_ok_and(|t| t.status == TurnStatus::Succeeded)
        },
        "persisted Worker reply",
    )?;
    // The same host token still works after an idle interval and across reopen.
    thread::sleep(Duration::from_millis(400));
    assert!(
        host.get(turn)?
            .reply
            .contains("The native window received this reply.")
    );
    let mut reopened = WindowProcess(command(&profile)?.arg(&folder).spawn()?, profile.clone());
    wait_until(
        || visible("^Notice Fixture$").is_some(),
        "reopened file window",
    )?;
    let id = visible("^Notice Fixture$").unwrap();
    xd(&["windowfocus", &id])?;
    wait_for_first_paint(&id)?;
    xd(&["key", "ctrl+w"])?;
    wait_until(
        || reopened.0.try_wait().is_ok_and(|status| status.is_some()),
        "second last window closed",
    )?;
    assert!(reopened.0.wait()?.success(), "desktop exited with an error");
    assert_eq!(notices.lock().unwrap().len(), 1);
    assert!(command(&profile)?.arg("--quit").status()?.success());
    wait_until(
        || HostClient::connect(&profile).is_err(),
        "explicit Quit stopped retained Engine",
    )?;

    let mut quit = WindowProcess(
        command(&quit_profile)?.arg(&folder).spawn()?,
        quit_profile.clone(),
    );
    wait_until(
        || visible("^AmpleFile$").is_some() && HostClient::connect(&quit_profile).is_ok(),
        "fresh Quit fixture",
    )?;
    let id = visible("^AmpleFile$").unwrap();
    xd(&["windowfocus", &id])?;
    wait_for_first_paint(&id)?;
    accessibility.activate(atspi::Role::MenuItem, "File")?;
    accessibility.activate(atspi::Role::MenuItem, "Quit")?;
    wait_until(
        || quit.0.try_wait().is_ok_and(|status| status.is_some()),
        "File → Quit",
    )?;
    assert!(quit.0.wait()?.success(), "desktop exited with an error");
    assert_eq!(notices.lock().unwrap().len(), 1);
    assert!(!quit_profile.join("desktop-preferences.json").exists());
    fs::write(
        evidence.join("still-running.json"),
        serde_json::to_vec_pretty(&json!({
            "privateNotificationService": true,
            "trayWatcherPresent": false,
            "firstOfTwoWindowsSilent": true,
            "settingsOnLastFileWindowSilent": true,
            "lastWindowNotifiedDuringWorkerTurn": true,
            "title": notices.lock().unwrap()[0].title,
            "onceAcrossDesktopProcesses": true,
            "explicitQuitSilent": true,
            "workerCompletedWithoutWindow": true,
            "engineStayedAvailableAfterWorkerSettled": true
        }))?,
    )?;
    Ok(())
}
