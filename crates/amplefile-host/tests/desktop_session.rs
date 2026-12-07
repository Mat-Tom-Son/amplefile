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
    // The CLI token is also the one shell-capable Workers can use. Setup
    // and credentials belong exclusively to the interactive desktop session.
    assert!(window.harness_setup_states()?.is_empty());
    assert!(window.harness_updates(false)?.is_empty());
    for result in [
        cli.harness_updates(true).map(|_|()),
        cli.harness_setup_states().map(|_|()),
        cli.harness_setup(amplefile_engine::Harness::Codex,amplefile_engine::SetupRequest::Install).map(|_|()),
        cli.harness_setup(amplefile_engine::Harness::Antigravity,amplefile_engine::SetupRequest::SubmitCode{id:Uuid::new_v4(),code:"synthetic-unused-code".into()}).map(|_|()),
    ] { assert_eq!(result.unwrap_err().kind(),io::ErrorKind::PermissionDenied); }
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
    for template in choices["suggestions"].as_array().unwrap() {
        let template_id = template["templateId"].as_str().unwrap();
        let automation_id = template["automationId"].as_str().unwrap();
        window.management(
            Uuid::new_v4(),
            ManagementAct::SetTemplateEnabled {
                folder: id.into(),
                template: template_id.into(),
                enabled: true,
            },
            Surface::MainWindow,
        )?;
        let saved = cli.management(
            Uuid::new_v4(),
            ManagementAct::ShowAutomation {
                id: automation_id.into(),
            },
            Surface::Cli,
        )?;
        assert_eq!(saved["automation"]["health"], "enabled");
        let refused=cli.management(Uuid::new_v4(), ManagementAct::DeleteAutomation {id:automation_id.into()}, Surface::Cli).unwrap_err();
        assert!(refused.to_string().contains("Disable"));
        window.management(Uuid::new_v4(),ManagementAct::SetTemplateEnabled{folder:id.into(), template:template_id.into(),enabled:false},Surface::MainWindow)?;
        let deleted = Uuid::new_v4();
        cli.management(
            deleted,
            ManagementAct::DeleteAutomation {
                id: automation_id.into(),
            },
            Surface::Cli,
        )?;
        assert!(
            cli.management(
                Uuid::new_v4(),
                ManagementAct::ShowAutomation {
                    id: automation_id.into()
                },
                Surface::Cli
            )
            .is_err()
        );
        cli.management(
            Uuid::new_v4(),
            ManagementAct::RestoreAutomation {
                deleted_by: deleted,
            },
            Surface::Cli,
        )?;
        let restored = cli.management(
            Uuid::new_v4(),
            ManagementAct::ShowAutomation {
                id: automation_id.into(),
            },
            Surface::Cli,
        )?;
        assert_eq!(restored["automation"]["health"], "disabled");
    }
    window.management(
        Uuid::new_v4(),
        ManagementAct::SetRetention { days: 47 },
        Surface::MainWindow,
    )?;
    let listing = cli.management(
        Uuid::new_v4(),
        ManagementAct::ListRecentlyDeleted,
        Surface::Cli,
    )?;
    assert_eq!(listing["retentionDays"], 47);
    assert!(
        cli.management(
            Uuid::new_v4(),
            ManagementAct::SetRetention { days: 1 },
            Surface::Cli
        )
        .is_err()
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

#[test]
#[cfg(target_os = "linux")]
fn window_pins_conflict_choices_and_trash_deletion() -> io::Result<()> {
    use serde_json::json;
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    let data = home.join("xdg");
    let state = tmp.path().join("state");
    let from = home.join("from");
    let to = home.join("to");
    fs::create_dir_all(&from)?;
    fs::create_dir_all(&to)?;
    let input = from.join("notes");
    let output = to.join("notes");
    let neighbor = to.join("neighbor");
    fs::write(&input, b"chosen")?;
    fs::write(&output, b"prior")?;
    fs::write(&neighbor, b"leave me")?;
    let (mut child, win, cli) = start(&state, &home, &data)?;
    let review = || {
        win.window_action(WindowAction::ReviewTransfer {
            sources: vec![input.clone()],
            destination: to.clone(),
            cut: false,
        })
    };
    let replace = |v: &Value| WindowAction::ResolveTransfer {
        sources: vec![input.clone()],
        destination: to.clone(),
        cut: false,
        token: v["token"].as_str().unwrap().into(),
        policy: json!({"apply":"replace"}),
    };
    let first = review()?;
    assert_eq!(first["conflicts"][0]["name"], "notes");
    fs::write(&output, b"another occupant")?;
    assert!(win.window_action(replace(&first)).is_err());
    assert_eq!(fs::read(&output)?, b"another occupant");
    let fresh = review()?;
    assert_eq!(
        cli.window_action(replace(&fresh)).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    let applied = win.window_action(replace(&fresh))?;
    assert_eq!(applied["partial"], false);
    assert_eq!(fs::read(&output)?, b"chosen");
    assert_eq!(fs::read(&input)?, b"chosen");
    let trash = win.window_action(WindowAction::ListTrash)?;
    let item = &trash["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["originalPath"] == json!(output))
        .unwrap()["id"];
    let id = item.as_str().unwrap().to_string();
    let orphan = data.join("Trash/files/orphan");
    fs::create_dir_all(&orphan)?;
    symlink(&neighbor, orphan.join("link"))?;
    let list = win.window_action(WindowAction::ListTrash)?;
    let orphan_id = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "orphan")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let deleted = win.window_action(WindowAction::DeleteTrashItems {
        ids: vec![orphan_id],
    })?;
    assert_eq!(deleted["removed"].as_array().unwrap().len(), 1);
    assert!(!orphan.exists());
    assert_eq!(fs::read(&neighbor)?, b"leave me");
    fs::rename(&output, to.join("current"))?;
    win.window_action(WindowAction::PutBack { id })?;
    assert_eq!(fs::read(output)?, b"another occupant");
    win.shutdown()?;
    assert!(child.child.wait()?.success());
    Ok(())
}

#[test]
fn window_archives_are_receipted_and_cancellable_while_streaming() -> io::Result<()> {
    let temp=tempfile::tempdir()?;
    let state=temp.path().join("state");
    let home=temp.path().join("home");
    let data=home.join("xdg");
    let doc=home.join("work");
    fs::create_dir_all(&doc)?;
    let (_session,window,cli)=start(&state,&home,&data)?;
    let file=doc.join("note.md"); fs::write(&file,"portable")?;
    let copied=window.window_action(WindowAction::Compress{paths:vec![file.clone()]})?;
    let archive=doc.join("note.md.zip");
    assert_eq!(copied["path"],archive.to_str().unwrap());
    let receipt:Uuid=serde_json::from_value(copied["receiptId"].clone())?;
    let saved=cli.receipt(Uuid::new_v4(),receipt)?;
    assert_eq!(saved["state"],"ok","{saved}");
    let review=window.window_action(WindowAction::ReviewExtract{path:archive.clone()})?;
    let answer=window.window_action(WindowAction::Extract{path:archive,token:review["token"].as_str().unwrap().into(),policy:serde_json::json!({})})?;
    assert_eq!(fs::read(doc.join("note copy.md"))?,b"portable");assert!(answer["failed"].is_null());
    let large=doc.join("large.bin");fs::File::create(&large)?.set_len(128*1024*1024)?;
    let id=Uuid::new_v4();
    thread::scope(|scope|->io::Result<()>{
        let job=scope.spawn(||window.window_action_with_id(id,WindowAction::Compress{paths:vec![large]}));
        let until=Instant::now()+Duration::from_secs(10);
        while Instant::now()<until{
            if window.file_operation_status(id)?.is_some_and(|s|s.bytes_done>0){
                let result=window.window_action(WindowAction::StopOperation{operation:id})?;
                assert_eq!(result["stopping"],true);break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(job.join().unwrap()?["cancelled"],true);
        Ok(())
    })?;
    assert!(!doc.join("large.bin.zip").exists());
    assert!(cli.file_operation_status(id).is_err());
    Ok(())
}

#[test]
fn window_search_settings_write_the_released_marker_and_resume_its_index()->io::Result<()>{
 let t=tempfile::tempdir()?;let state=t.path().join("state");let home=t.path().join("home");let folder=home.join("work");fs::create_dir_all(&folder)?;
 let (_s,window,cli)=start(&state,&home,&home.join("xdg"))?;
 let registered=window.register(Uuid::new_v4(),&folder,Surface::MainWindow)?;
 let id=registered["connectedFolder"]["id"].as_str().or_else(||registered["id"].as_str()).unwrap();
 let config=window.window_action(WindowAction::ConfigureSmartSearch{folder:id.into(),mode:Some(amplefile_core::SmartSearchMode::On),pictures:Some(false)})?;
 assert_eq!(config["pictures"],false);assert_eq!(config["mode"],"on");
 let stopped=window.window_action(WindowAction::SetSmartSearchMaster{enabled:false})?;assert_eq!(stopped["enabled"],false);assert!(state.join("search-index-off").exists());
 assert!(cli.window_action(WindowAction::SetSmartSearchMaster{enabled:true}).is_err());
 let resumed=window.window_action(WindowAction::SetSmartSearchMaster{enabled:true})?;assert_eq!(resumed["enabled"],true);assert!(!state.join("search-index-off").exists());
 let info=amplefile_core::smart_search_status(&state,amplefile_core::Registry::load(&state)?.select(id)?)?;assert!(info.enabled&&!info.pictures);
 Ok(())
}
