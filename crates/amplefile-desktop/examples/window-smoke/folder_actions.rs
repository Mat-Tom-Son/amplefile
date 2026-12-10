use super::*;
use amplefile_core::{
    Registry, create_managed_folder, list_checkpoints, list_recently_deleted, read_appearance,
    save_checkpoint, update_appearance,
};
use amplefile_engine::{Harness, TurnRequest, TurnStatus};
use amplefile_host::HostClient;
use std::os::unix::fs::MetadataExt;

pub fn scenario(ev: &Path) -> Result<()> {
    let accessibility = atspi::Session::start()?;
    let state = ev.join("state");
    let home = ev.join("home");
    fs::create_dir(&home)?;
    let linked = home.join("Field Notes");
    fs::create_dir(&linked)?;
    fs::write(linked.join("kept.txt"), b"linked original\n")?;
    previously_onboarded(&state)?;
    let linked = Registry::connect(&state, &linked)?;
    let managed = create_managed_folder(&state, "Studio")?;
    let cross_volume = fs::metadata(&state)?.dev() != fs::metadata(&managed.root)?.dev();
    fs::write(managed.root.join("score.txt"), b"managed original\n")?;
    let identity = fs::read(managed.root.join(".amplefile/connected-folder.json"))?;
    let checkpoint = save_checkpoint(&state, &managed, Some("Before deletion"))?;
    for folder in [&linked, &managed] {
        update_appearance(&state, &folder.id, |_| Ok((json!({"color":"#5f66e3"}), ())))?;
    }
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
        xd(&[
            "search",
            "--all",
            "--onlyvisible",
            "--pid",
            &pid,
            "--name",
            name,
        ])
        .ok()
        .filter(|s| !s.is_empty())
    };
    wait_until(|| visible("^Studio$").is_some(), "Studio file window")?;
    let id = visible("^Studio$").unwrap();
    xd(&["windowfocus", &id])?;
    wait_for_first_paint(&id)?;
    let title = |name: &str| window_place(&id, ev, name);
    let sidebar = |name: &str| {
        accessibility.find_when(atspi::Role::Button, name, |proxy| {
            atspi::inside(proxy, "Sidebar")
        })
    };
    let sidebar_menu = |name: &str| -> Result<()> {
        let (x, y, width, height) =
            accessibility.bounds_when(atspi::Role::Button, name, |proxy| {
                Ok(atspi::inside(proxy, "Sidebar")? && atspi::in_active_window(proxy)?)
            })?;
        xd(&[
            "mousemove",
            &(x + width / 2).to_string(),
            &(y + height / 2).to_string(),
            "click",
            "3",
        ])?;
        accessibility.find_when(
            atspi::Role::MenuItem,
            "Customize Connected Folder",
            |item| atspi::inside(item, "Context Menu"),
        )?;
        Ok(())
    };
    let actions = || accessibility.activate(atspi::Role::Button, "Action");
    let command = |label: &str| accessibility.activate(atspi::Role::MenuItem, label);
    let confirm = |question: &str, answer: &str| -> Result<()> {
        accessibility.find(atspi::Role::Dialog, question)?;
        accessibility
            .find_when(atspi::Role::Button, answer, |item| {
                atspi::inside(item, question)
            })?
            .activate(&accessibility.bus)
    };
    let unfinished_work = || -> Result<()> {
        accessibility.bounds_when(
            atspi::Role::Notification,
            "This Connected Folder has unfinished work.",
            atspi::in_active_window,
        )?;
        Ok(())
    };
    let has =
        |id: &str| Registry::load(&state).is_ok_and(|r| r.folders().iter().any(|f| f.id == id));
    let check_customize = |expected: &str| -> Result<()> {
        accessibility.activate(atspi::Role::MenuItem, "Customize Connected Folder")?;
        accessibility.find(atspi::Role::Dialog, "Customize Connected Folder")?;
        let name = accessibility.find(
            atspi::Role::Entry,
            &format!("Connected Folder name for {expected}"),
        )?;
        wait_until(
            || {
                name.text(&accessibility.bus)
                    .is_ok_and(|value| value == expected)
            },
            &format!("Customize is pinned to {expected}"),
        )?;
        accessibility.activate(atspi::Role::Button, "Close Customize Connected Folder")?;
        wait_until(
            || {
                matches!(
                    accessibility.visible(atspi::Role::Dialog, "Customize Connected Folder"),
                    Ok(false)
                )
            },
            "Customize closes in the file window",
        )
    };
    // The sidebar menu must target its row even while another folder is in front.
    sidebar_menu("Field Notes")?;
    check_customize("Field Notes")?;
    title("Studio")?;
    xd(&["windowfocus", &id])?;
    sidebar_menu("Field Notes")?;
    command("Disconnect…")?;
    confirm("Disconnect Field Notes?", "Cancel")?;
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
            prompt: "Wait across closed windows. Crash continuity.".into(),
            model: Some("smoke-model".into()),
        },
        &linked.id,
    )?;
    wait_until(
        || home.join("turn-started").is_file(),
        "running linked Worker",
    )?;
    sidebar_menu("Field Notes")?;
    command("Disconnect…")?;
    confirm("Disconnect Field Notes?", "Disconnect")?;
    unfinished_work()?;
    assert!(has(&linked.id));
    host.stop(task)?;
    wait_until(
        || {
            host.get(task)
                .is_ok_and(|t| t.status == TurnStatus::Stopped)
        },
        "Worker stopped",
    )?;
    fs::remove_file(home.join("turn-started"))?;
    sidebar_menu("Field Notes")?;
    command("Disconnect…")?;
    confirm("Disconnect Field Notes?", "Disconnect")?;
    wait_until(
        || {
            !has(&linked.id)
                && read_appearance(&state, &linked.id).is_ok_and(|value| value.is_null())
        },
        "linked registration and appearance retired",
    )?;
    title("Studio")?;
    assert!(read_appearance(&state, &linked.id)?.is_null());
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
    check_customize("Studio")?;
    title("Studio")?;
    xd(&["windowfocus", &id])?;
    actions()?;
    command("Delete Connected Folder…")?;
    confirm("Delete Studio?", "Cancel")?;
    assert!(has(&managed.id) && managed.root.join("score.txt").is_file());
    let task = Uuid::new_v4();
    host.start_worker(
        TurnRequest {
            id: task,
            chat_id: "chat-managed-busy".into(),
            cwd: managed.root.clone(),
            harness: Harness::ClaudeCode,
            prompt: "Wait across closed windows. Crash continuity.".into(),
            model: Some("smoke-model".into()),
        },
        &managed.id,
    )?;
    wait_until(
        || home.join("turn-started").is_file(),
        "running managed Worker",
    )?;
    actions()?;
    command("Delete Connected Folder…")?;
    confirm("Delete Studio?", "Delete")?;
    unfinished_work()?;
    assert!(has(&managed.id) && managed.root.join("score.txt").is_file());
    assert!(list_recently_deleted(&state)?.entries.is_empty());
    host.stop(task)?;
    wait_until(
        || {
            host.get(task)
                .is_ok_and(|t| t.status == TurnStatus::Stopped)
        },
        "managed Worker stopped",
    )?;

    xd(&["key", "ctrl+t"])?;
    accessibility.find(atspi::Role::PageTab, "Studio")?;
    sidebar_menu("Studio")?;
    command("Delete Connected Folder…")?;
    // The confirmation is centered in the 1280×800 fixture. Exclude the
    // blurred file window so sparse-text OCR reads the dialog itself.
    label_position(
        &id,
        ev,
        &["Recently", "Deleted,"],
        Some((390, 320, 890, 480)),
    )?;
    confirm("Delete Studio?", "Delete")?;
    wait_until(
        || {
            !has(&managed.id)
                && read_appearance(&state, &managed.id).is_ok_and(|value| value.is_null())
        },
        "managed registration and appearance retired",
    )?;
    title("home")?;
    xd(&["key", "ctrl+Tab"])?;
    title("home")?;
    assert!(!managed.root.exists());
    capture(&id, ev, "removed.png")?;
    assert!(read_appearance(&state, &managed.id)?.is_null());
    let entries = list_recently_deleted(&state)?.entries;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["connectedFolderId"], managed.id);
    xd(&["windowfocus", &id, "key", "ctrl+comma"])?;
    accessibility.find(atspi::Role::Button, "Close Settings")?;
    accessibility.activate(atspi::Role::PageTab, "Recently Deleted")?;
    let restore = format!(
        "Restore {}",
        managed
            .root
            .file_name()
            .ok_or("Missing managed folder name")?
            .to_string_lossy(),
    );
    accessibility.find(atspi::Role::Button, &restore)?;
    capture(&id, ev, "recently-deleted.png")?;
    accessibility.activate(atspi::Role::Button, &restore)?;
    wait_until(|| has(&managed.id), "restored managed registration")?;
    assert_eq!(
        fs::read(managed.root.join("score.txt"))?,
        b"managed original\n"
    );
    assert_eq!(
        fs::read(managed.root.join(".amplefile/connected-folder.json"))?,
        identity
    );
    assert!(
        list_checkpoints(&state, &managed.root)?
            .iter()
            .any(|c| c.checkpoint_id == checkpoint.checkpoint.checkpoint_id)
    );
    assert!(list_recently_deleted(&state)?.entries.is_empty());
    accessibility.activate(atspi::Role::Button, "Close Settings")?;
    xd(&["windowfocus", &id])?;
    sidebar("Studio")?.activate(&accessibility.bus)?;
    title("Studio")?;
    capture(&id, ev, "restored.png")?;
    let evidence = json!({"sidebarPinnedToClickedFolder":true,"toolbarCustomize":true,"cancelledDisconnectAndDelete":true,"activeWorkRefused":true,"linkedFilesAndIdentityPreserved":true,"managedMovedToRecentlyDeletedAndRestored":true,"backgroundTabRelocated":true,"restoredThroughSettings":true,"appearanceRetired":true,"historyRestored":true,"crossVolume":cross_volume});
    fs::write(
        ev.join("folder-actions.json"),
        serde_json::to_vec_pretty(&evidence)?,
    )?;
    println!("{evidence}");
    Ok(())
}
