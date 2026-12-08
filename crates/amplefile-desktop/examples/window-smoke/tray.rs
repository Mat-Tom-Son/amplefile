//! A private, standards-speaking panel accepts the native Linux status item.
use super::*;
use std::sync::{Arc, Mutex};
use zbus::blocking::{Proxy, connection};
struct Panel(Arc<Mutex<Option<String>>>);
#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Panel {
    fn register_status_notifier_item(&self, service: &str) {
        *self.0.lock().expect("private panel lock") = Some(service.into());
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.0.lock().unwrap().iter().cloned().collect()
    }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}
pub fn scenario(evidence: &Path) -> Result<()> {
    let local = Arc::new(Mutex::new(None::<String>));
    let bus = connection::Builder::session()?
        .name("org.kde.StatusNotifierWatcher")?
        .serve_at("/StatusNotifierWatcher", Panel(local.clone()))?
        .build()?;
    let home = evidence.join("home");
    fs::create_dir_all(&home)?;
    let folder = home.join("Tray Folder");
    fs::create_dir(&folder)?;
    fs::write(folder.join("visible.txt"), "native tray fixture")?;
    let bin = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing desktop executable")?
        .join("amplefile-desktop");
    let state = evidence.join("state");
    previously_onboarded(&state)?;
    let mut app = WindowProcess(
        Command::new(bin)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
            .env("PATH", "/usr/bin:/bin")
            .arg(folder)
            .spawn()?,
        state,
    );
    wait_until(
        || local.lock().unwrap().is_some(),
        "StatusNotifierItem registered with the private panel",
    )?;
    let service = local.lock().unwrap().clone().unwrap();
    let item = Proxy::new(
        &bus,
        service,
        "/StatusNotifierItem",
        "org.kde.StatusNotifierItem",
    )?;
    assert_eq!(item.get_property::<String>("Title")?, "AmpleFile Agent");
    let mut id = String::new();
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^Tray Folder"]).unwrap_or_default();
            !id.is_empty()
        },
        "file manager",
    )?;
    item.call::<_, _, ()>("Activate", &(810_i32, 31_i32))?;
    let mut first_agent = String::new();
    wait_until(
        || {
            first_agent =
                xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent"]).unwrap_or_default();
            !first_agent.is_empty()
        },
        "initial tray activation",
    )?;
    xd(&[
        "windowfocus",
        &first_agent,
        "mousemove",
        "--window",
        &first_agent,
        "135",
        "650",
    ])?;
    thread::sleep(Duration::from_millis(400));
    capture(&first_agent, evidence, "first-agent.png")?;
    xd(&["key", "ctrl+w"])?;
    wait_until(
        || xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent"]).is_err(),
        "closed Agent",
    )?;
    xd(&["windowfocus", &id, "key", "ctrl+w"])?;
    wait_until(
        || xd(&["search", "--onlyvisible", "--name", "^Tray Folder"]).is_err(),
        "closed file manager",
    )?;
    wait_until(
        || app.0.try_wait().ok().flatten().is_some(),
        "released GPU window process",
    )?;
    assert_eq!(item.get_property::<String>("Title")?, "AmpleFile Agent");
    item.call::<_, _, ()>("Activate", &(810_i32, 31_i32))?;
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent"]).unwrap_or_default();
            !id.is_empty()
        },
        "Agent opened from the panel",
    )?;
    xd(&[
        "windowfocus",
        &id,
        "mousemove",
        "--window",
        &id,
        "360",
        "26",
    ])?;
    thread::sleep(Duration::from_millis(300));
    capture(&id, evidence, "tray-agent.png")?;
    xd(&["mousemove", "--window", &id, "352", "21", "click", "1"])?;
    thread::sleep(Duration::from_millis(220));
    capture(&id, evidence, "tray-overview.png")?;
    xd(&["key", "ctrl+q"])?;
    wait_until(
        || {
            xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent"]).is_err()
                && amplefile_host::HostClient::connect(&app.1).is_err()
        },
        "Quit closed the Agent and its background host",
    )?;
    println!(
        "{}",
        json!({"result":"passed","privateStatusNotifierWatcher":true,"lastWindowClosed":true,"activatedAgent":true,"evidence":evidence})
    );
    Ok(())
}
