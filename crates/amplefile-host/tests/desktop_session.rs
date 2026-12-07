use amplefile_host::{FolderAct, HistoryAct, HostClient, Page, Surface, WindowAction};
use serde_json::Value;
use std::{
    fs, io,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

struct Session {
    child: Child,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn start(
    profile: &Path,
    home: &Path,
    data: &Path,
) -> io::Result<(Session, HostClient, HostClient)> {
    let child = Command::new(env!("CARGO_BIN_EXE_amplefile-engine"))
        .arg("--state-root")
        .arg(profile)
        .env("HOME", home)
        .env("XDG_DATA_HOME", data)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()?;
    let session = Session { child };
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let (Ok(desktop), Ok(cli)) = (
            HostClient::connect(profile),
            HostClient::connect_cli(profile),
        ) {
            return Ok((session, desktop, cli));
        }
        thread::sleep(Duration::from_millis(10));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "Test Engine did not start",
    ))
}
fn act(host: &HostClient, folder: &str, act: FolderAct) -> io::Result<Value> {
    host.act(Uuid::new_v4(), folder, act, Surface::Cli)
}
#[test]
fn new_session_keeps_receipts_and_reversible_file_effects() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("state");
    let home = scratch.path().join("home");
    let folder = home.join("My files");
    let data = home.join("xdg-data");
    fs::create_dir_all(&folder)?;
    let (mut session, window, cli) = start(&state, &home, &data)?;
    let receipt = Uuid::new_v4();
    let registration = cli.register(receipt, &folder, Surface::Cli)?;
    let id = registration["id"].as_str().unwrap();
    assert_eq!(
        cli.register(receipt, &folder, Surface::Cli)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(
        cli.window_action(WindowAction::ListTrash)
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        cli.shutdown().unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        cli.list(None).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        cli.register(Uuid::new_v4(), &folder, Surface::MainWindow)
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    act(
        &cli,
        id,
        FolderAct::Create {
            path: "hello.txt".into(),
            directory: false,
        },
    )?;
    fs::write(folder.join("hello.txt"), b"first bytes\n")?;
    act(
        &cli,
        id,
        FolderAct::History(HistoryAct::Save(Some("Original".into()))),
    )?;
    let versions = act(
        &cli,
        id,
        FolderAct::History(HistoryAct::Versions {
            path: "hello.txt".into(),
            page: Page::default(),
        }),
    )?;
    let hash = versions["versions"][0]["hashSha256"].as_str().unwrap();
    fs::write(folder.join("hello.txt"), b"second bytes\n")?;
    let restored = act(
        &cli,
        id,
        FolderAct::History(HistoryAct::RestoreFile {
            path: "hello.txt".into(),
            version: hash.into(),
        }),
    )?;
    assert!(restored["safetyCheckpointId"].is_string());
    assert_eq!(fs::read(folder.join("hello.txt"))?, b"first bytes\n");
    window.shutdown()?;
    assert!(session.child.wait()?.success());
    let (mut session, window2, cli2) = start(&state, &home, &data)?;
    assert_eq!(
        cli.receipt(Uuid::new_v4(), receipt).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        window.list(None).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(cli2.receipt(Uuid::new_v4(), receipt)?["state"], "ok");
    let pages = act(
        &cli2,
        id,
        FolderAct::History(HistoryAct::List(Page {
            limit: Some(1),
            cursor: None,
        })),
    )?;
    assert_eq!(pages["checkpoints"].as_array().unwrap().len(), 1);
    let cursor = pages["nextCursor"].as_str().unwrap();
    let changed = act(
        &cli2,
        id,
        FolderAct::History(HistoryAct::List(Page {
            limit: Some(1),
            cursor: Some(format!("{cursor}x")),
        })),
    )
    .unwrap_err();
    assert_eq!(changed.kind(), io::ErrorKind::WouldBlock);
    window2.shutdown()?;
    assert!(session.child.wait()?.success());
    Ok(())
}
#[cfg(target_os = "linux")]
#[test]
fn put_back_keeps_the_selected_item_and_refuses_a_name_collision() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let home = scratch.path().join("home");
    let plain = home.join("ordinary");
    let data = scratch.path().join("xdg-data");
    let state = scratch.path().join("state");
    fs::create_dir_all(&plain)?;
    let (mut session, window, _) = start(&state, &home, &data)?;
    let path = plain.join("original");
    fs::write(&path, b"from the system Trash")?;
    let response = window.window_action(WindowAction::Trash {
        paths: vec![path.clone()],
    })?;
    assert_eq!(response["trashed"][0], serde_json::json!(path));
    assert!(!path.exists());
    assert!(data.join("Trash/info/original.trashinfo").is_file());
    let list = window.window_action(WindowAction::ListTrash)?;
    let item = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["originalPath"] == serde_json::json!(path))
        .unwrap();
    let id = item["id"].as_str().unwrap();
    fs::write(&path, b"new occupant")?;
    assert_eq!(
        window
            .window_action(WindowAction::PutBack { id: id.into() })
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&path)?, b"new occupant");
    fs::rename(&path, plain.join("kept.txt"))?;
    window.window_action(WindowAction::PutBack { id: id.into() })?;
    assert_eq!(fs::read(path)?, b"from the system Trash");
    window.shutdown()?;
    assert!(session.child.wait()?.success());
    Ok(())
}

#[test]
fn appearance_and_setup_share_the_native_session_and_keep_undo() -> io::Result<()> {
    use amplefile_host::{AppearanceAct, ManagementAct};
    let dir = tempfile::tempdir()?;
    let profile = dir.path().join("profile");
    let home = dir.path().join("home");
    let folder = home.join("Test Folder");
    fs::create_dir_all(&folder)?;
    let (_session, window, cli) = start(&profile, &home, &home.join("xdg"))?;
    let f = cli.register(Uuid::new_v4(), &folder, Surface::Cli)?;
    let id = f["id"].as_str().unwrap();
    let edit = |action| act(&cli, id, FolderAct::Appearance(action));
    let set = edit(AppearanceAct::Apply {
        proposal: None,
        color: Some("#E45475".into()),
        icon: Some("notebook".into()),
        banner_image: None,
    })?;
    assert_eq!(set["applied"], true);
    let appearance = amplefile_core::read_appearance(&profile, id)?;
    assert_eq!(appearance["primary"]["referenceHex"], "#e45475");
    assert_eq!(
        set["appearanceRef"],
        serde_json::json!(amplefile_core::appearance_ref(&appearance))
    );
    assert_eq!(
        edit(AppearanceAct::Reset)?["priorAppearanceRef"],
        set["appearanceRef"]
    );
    assert_eq!(
        edit(AppearanceAct::Undo)?["restoredAppearanceRef"],
        set["appearanceRef"]
    );
    let proposal = dir.path().join("proposal.json");
    fs::write(&proposal,br#"{"kind":"amplefile.connected-folder-appearance","version":1,"name":"Wrong target","target":{"connectedFolderId":"different"},"customization":{"iconName":"star"}}"#)?;
    assert!(
        edit(AppearanceAct::Apply {
            proposal: Some(proposal),
            color: None,
            icon: None,
            banner_image: None
        })
        .is_err()
    );
    assert_eq!(amplefile_core::read_appearance(&profile, id)?, appearance);
    assert_eq!(
        cli.management(
            Uuid::new_v4(),
            ManagementAct::InstallCommandLine { targets: vec![] },
            Surface::Cli
        )
        .unwrap_err()
        .kind(),
        io::ErrorKind::PermissionDenied
    );
    let choices = window.management(
        Uuid::new_v4(),
        ManagementAct::FolderAutomationSuggestions { folder: id.into() },
        Surface::MainWindow,
    )?;
    assert_eq!(choices["suggestions"].as_array().unwrap().len(), 4);
    assert!(
        choices["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["enabled"] == false)
    );
    let chat = act(
        &cli,
        id,
        FolderAct::ChatEdit(amplefile_host::ChatEdit::Create),
    )?;
    let chat = chat["conversation"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        act(
            &cli,
            id,
            FolderAct::ChatEdit(amplefile_host::ChatEdit::Rename {
                chat: chat.clone(),
                title: "Meeting notes".into()
            })
        )?["priorTitle"],
        "New Chat"
    );
    assert!(
        act(
            &cli,
            id,
            FolderAct::ChatEdit(amplefile_host::ChatEdit::Archive(chat.clone()))
        )?["conversation"]["archivedAt"]
            .is_string()
    );
    assert!(
        act(
            &cli,
            id,
            FolderAct::ChatEdit(amplefile_host::ChatEdit::Resume(chat))
        )?["conversation"]["archivedAt"]
            .is_null()
    );
    Ok(())
}
