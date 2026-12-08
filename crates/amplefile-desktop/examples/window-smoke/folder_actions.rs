use super::*;
use amplefile_core::{
    Registry, create_managed_folder, list_checkpoints, list_recently_deleted, read_appearance,
    save_checkpoint, update_appearance,
};
use amplefile_engine::{Harness, TurnRequest, TurnStatus};
use amplefile_host::HostClient;
use std::os::unix::fs::MetadataExt;
use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask};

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
    wait_until(
        || visible("Studio.*AmpleFile").is_some(),
        "Studio file window",
    )?;
    let id = visible("Studio.*AmpleFile").unwrap();
    xd(&["windowfocus", &id])?;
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
    let confirm = |question: &str, answer: &str| -> Result<()> {
        accessibility.find(atspi::Role::Dialog, question)?;
        accessibility.activate(atspi::Role::Button, answer)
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
    close_aux_window(&cust)?;
    xd(&["windowfocus", &id])?;
    sidebar(&["Field", "Notes"], "3")?;
    click(&["Disconnect"])?;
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
    sidebar(&["Field", "Notes"], "3")?;
    click(&["Disconnect"])?;
    confirm("Disconnect Field Notes?", "Disconnect")?;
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
    fs::remove_file(home.join("turn-started"))?;
    sidebar(&["Field", "Notes"], "3")?;
    click(&["Disconnect"])?;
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
    click(&["Customize", "Connected", "Folder"])?;
    wait_until(
        || visible("Customize Connected Folder").is_some(),
        "toolbar customize",
    )?;
    let cust = visible("Customize Connected Folder").unwrap();
    label_position(&cust, ev, &["Studio"], None)?;
    close_aux_window(&cust)?;
    xd(&["windowfocus", &id])?;
    actions()?;
    click(&["Delete", "Connected", "Folder"])?;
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
    click(&["Delete", "Connected", "Folder"])?;
    confirm("Delete Studio?", "Delete")?;
    label_position(&id, ev, &["unfinished", "work"], None)?;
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
    // Wait for the tab strip and the newly activated tab's sidebar to render
    // together. A screenshot from the preceding frame has the old sidebar y.
    label_position(&id, ev, &["Studio"], Some((12, 32, 210, 75)))?;
    let (x, y) = label_position(&id, ev, &["Studio"], Some((24, 250, 205, 305)))?;
    xd(&[
        "mousemove",
        "--window",
        &id,
        &x.to_string(),
        &y.to_string(),
        "click",
        "3",
    ])?;
    click(&["Delete", "Connected", "Folder"])?;
    label_position(&id, ev, &["Recently", "Deleted,"], None)?;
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
    sidebar(&["Studio"], "1")?;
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

pub(super) fn close_aux_window(window: &str) -> Result<()> {
    let (conn, _) = x11rb::connect(None)?;
    let xid = window.parse()?;
    let protocols = conn.intern_atom(false, b"WM_PROTOCOLS")?.reply()?.atom;
    let delete = conn.intern_atom(false, b"WM_DELETE_WINDOW")?.reply()?.atom;
    conn.send_event(
        false,
        xid,
        EventMask::NO_EVENT,
        ClientMessageEvent::new(32, xid, protocols, [delete, 0, 0, 0, 0]),
    )?
    .check()?;
    Ok(())
}
