use super::*;
use amplefile_core::{Registry, create_managed_folder, list_recently_deleted};
use amplefile_engine::{Harness, TurnRequest, TurnStatus};
use amplefile_host::{HostClient, ManagementAct, Surface};

pub fn scenario(ev: &Path) -> Result<()> {
    let _wm = questions::private_manager(ev)?;
    let state = ev.join("state");
    let home = ev.join("home");
    fs::create_dir(&home)?;
    let linked = home.join("Field Notes");
    fs::create_dir(&linked)?;
    fs::write(linked.join("kept.txt"), b"linked original\n")?;
    previously_onboarded(&state)?;
    let linked = Registry::connect(&state, &linked)?;
    let managed = create_managed_folder(&state, "Studio")?;
    fs::write(managed.root.join("score.txt"), b"managed original\n")?;
    let exe = env::current_exe()?;
    let bundle = exe
        .parent()
        .and_then(Path::parent)
        .ok_or("missing binaries")?;
    let bin = ev.join("bin");
    fs::create_dir(&bin)?;
    symlink(&exe, bin.join("claude"))?;
    let app = WindowProcess(
        Command::new(bundle.join("amplefile-desktop"))
            .arg(&managed.root)
            .env_remove("WAYLAND_DISPLAY")
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env(
                "PATH",
                env::join_paths([bin.as_path(), Path::new("/usr/bin")])?,
            )
            .spawn()?,
        state.clone(),
    );
    let pid = app.0.id().to_string();
    let visible = |name: &str| {
        xd(&["search", "--all", "--onlyvisible", "--pid", &pid, "--name", name])
            .ok()
            .filter(|s| !s.is_empty())
    };
    wait_until(
        || visible("Studio.*AmpleFile").is_some(),
        "Studio file window",
    )?;
    let id = visible("Studio.*AmpleFile").unwrap();
    xd(&["windowactivate", "--sync", &id])?;
    let title = |name: &str| {
        wait_until(
            || xd(&["getwindowname", &id]).is_ok_and(|s| s == format!("{name} — AmpleFile")),
            "folder window title",
        )
    };
    let sidebar = |name: &[&str], button: &str| {
        click_label_in(&id, ev, name, None, Some((0, 100, 225, 610)), button)
    };
    let actions = || xd(&["mousemove", "--window", &id, "822", "61", "click", "1"]);
    let click = |words: &[&str]| click_label(&id, ev, words, None);
    let confirm = |question: &[&str], answer: &str| -> Result<()> {
        label_position(&id, ev, question, Some((380, 100, 905, 205)))?;
        click_label_in(&id, ev, &[answer], None, Some((375, 200, 910, 330)), "1")
    };
    let has =
        |id: &str| Registry::load(&state).is_ok_and(|r| r.folders().iter().any(|f| f.id == id));
    // The sidebar menu must target its row even while another folder is in front.
    sidebar(&["Field", "Notes"], "3")?;
    click(&["Customize", "Connected", "Folder"])?;
    wait_until(
        || visible("Customize Connected Folder").is_some(),
        "customize window",
    )?;
    let cust = visible("Customize Connected Folder").unwrap();
    label_position(&cust, ev, &["Field", "Notes"], None)?;
    xd(&["windowactivate", "--sync", &cust, "key", "alt+F4"])?;
    xd(&["windowactivate", "--sync", &id])?;
    sidebar(&["Field", "Notes"], "3")?;
    click(&["Disconnect"])?;
    confirm(&["Disconnect", "Field", "Notes?"], "Cancel")?;
    assert!(has(&linked.id));
    assert_eq!(
        fs::read(linked.root.join("kept.txt"))?,
        b"linked original\n"
    );

    let host = HostClient::connect(&state)?;
    let task = Uuid::new_v4();
    host.start_worker(
        TurnRequest {
            id: task,
            chat_id: "chat-folder-busy".into(),
            cwd: linked.root.clone(),
            harness: Harness::ClaudeCode,
            prompt: "Echo this test message".into(),
            model: Some("smoke-model".into()),
        },
        &linked.id,
    )?;
    sidebar(&["Field", "Notes"], "3")?;
    click(&["Disconnect"])?;
    confirm(&["Disconnect", "Field", "Notes?"], "Disconnect")?;
    label_position(&id, ev, &["unfinished", "work"], None)?;
    assert!(has(&linked.id));
    host.stop(task)?;
    wait_until(
        || {
            host.get(task)
                .is_ok_and(|t| t.status == TurnStatus::Stopped)
        },
        "Worker stopped",
    )?;
    sidebar(&["Field", "Notes"], "3")?;
    click(&["Disconnect"])?;
    confirm(&["Disconnect", "Field", "Notes?"], "Disconnect")?;
    wait_until(|| !has(&linked.id), "linked registration removed")?;
    title("Studio")?;
    assert_eq!(
        fs::read(linked.root.join("kept.txt"))?,
        b"linked original\n"
    );
    assert!(
        linked
            .root
            .join(".amplefile/connected-folder.json")
            .is_file()
    );
    assert!(has(&managed.id));

    actions()?;
    click(&["Customize", "Connected", "Folder"])?;
    wait_until(
        || visible("Customize Connected Folder").is_some(),
        "toolbar customize",
    )?;
    let cust = visible("Customize Connected Folder").unwrap();
    label_position(&cust, ev, &["Studio"], None)?;
    xd(&["windowactivate", "--sync", &cust, "key", "alt+F4"])?;
    xd(&["windowactivate", "--sync", &id])?;
    actions()?;
    click(&["Delete", "Connected", "Folder"])?;
    confirm(&["Delete", "Studio?"], "Cancel")?;
    assert!(has(&managed.id) && managed.root.join("score.txt").is_file());
    xd(&["key", "ctrl+t"])?;
    // The tab strip changes the toolbar position; the sidebar stays visible.
    sidebar(&["Studio"], "3")?;
    click(&["Delete", "Connected", "Folder"])?;
    label_position(&id, ev, &["Recently", "Deleted,"], None)?;
    confirm(&["Delete", "Studio?"], "Delete")?;
    wait_until(|| !has(&managed.id), "managed registration removed")?;
    title("home")?;
    xd(&["key", "ctrl+Tab"])?;
    title("home")?;
    assert!(!managed.root.exists());
    let entries = list_recently_deleted(&state)?.entries;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["connectedFolderId"], managed.id);
    let entry = entries[0]["id"].as_str().ok_or("missing restore id")?;
    host.management(
        Uuid::new_v4(),
        ManagementAct::RestoreRecentlyDeleted { id: entry.into() },
        Surface::MainWindow,
    )?;
    assert!(has(&managed.id));
    assert_eq!(
        fs::read(managed.root.join("score.txt"))?,
        b"managed original\n"
    );
    let evidence = json!({"sidebarPinnedToClickedFolder":true,"toolbarCustomize":true,"cancelledDisconnectAndDelete":true,"activeWorkRefused":true,"linkedFilesAndIdentityPreserved":true,"managedMovedToRecentlyDeletedAndRestored":true,"backgroundTabRelocated":true});
    fs::write(
        ev.join("folder-actions.json"),
        serde_json::to_vec_pretty(&evidence)?,
    )?;
    println!("{evidence}");
    Ok(())
}
