use amplefile_engine::{Harness, TurnRecord, TurnRequest, TurnStatus};
use amplefile_host::{ChatQueue, HostClient, QueuedMessage, Surface};
use std::{
    fs, io,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

const CHAT: &str = "queue-journey";
const PEER: &[u8] =
    include_bytes!("../../../benchmarks/native/product-parity/worker-chat/pi-fixture.py");

struct Profile {
    _scratch: tempfile::TempDir,
    state: PathBuf,
    home: PathBuf,
    folder: PathBuf,
    peer: PathBuf,
    bin: PathBuf,
}
struct Session {
    child: Child,
    host: HostClient,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.host.shutdown();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Profile {
    fn new() -> io::Result<Self> {
        let scratch = tempfile::tempdir()?;
        let home = scratch.path().join("home");
        let bin = home.join("bin");
        let folder = home.join("Workshop");
        let peer = home.join("peer");
        let state = home.join("state");
        for dir in [&bin, &folder, &peer, &state] {
            fs::create_dir_all(dir)?;
        }
        let pi = bin.join("pi");
        fs::write(&pi, PEER)?;
        fs::set_permissions(&pi, fs::Permissions::from_mode(0o700))?;
        Ok(Self {
            _scratch: scratch,
            state,
            home,
            folder,
            peer,
            bin,
        })
    }

    fn launch(&self) -> io::Result<Session> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_amplefile-engine"))
            .arg("--state-root")
            .arg(&self.state)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join("config"))
            .env("XDG_DATA_HOME", self.home.join("data"))
            .env("XDG_CACHE_HOME", self.home.join("cache"))
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env("PATH", &self.bin)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env("PI_CODING_AGENT_DIR", self.home.join("pi"))
            .stdin(Stdio::null())
            .spawn()?;
        match until("host socket", || {
            let host = HostClient::connect(&self.state).ok()?;
            host.list(None).ok()?;
            Some(host)
        }) {
            Ok(host) => Ok(Session { child, host }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    fn register(&self, host: &HostClient) -> io::Result<String> {
        let folder = host.register(Uuid::new_v4(), &self.folder, Surface::MainWindow)?;
        Ok(folder["id"].as_str().expect("registration id").into())
    }

    fn start(&self, host: &HostClient, folder: &str) -> io::Result<TurnRecord> {
        host.start_worker(
            TurnRequest {
                id: Uuid::new_v4(),
                chat_id: CHAT.into(),
                cwd: self.folder.clone(),
                harness: Harness::Pi,
                model: Some("fixture/chat-fixture".into()),
                prompt: "fixture waiting".into(),
            },
            folder,
        )
    }

    fn user_messages(&self, content: &str) -> usize {
        amplefile_core::read_chat(&self.folder, CHAT)
            .unwrap()
            .iter()
            .filter(|row| row.role == "user" && row.content == content)
            .count()
    }

    fn prompts(&self, content: &str) -> usize {
        fs::read_to_string(self.peer.join("calls.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter(|call| {
                call["type"] == "prompt"
                    && call["message"]
                        .as_str()
                        .is_some_and(|message| message.ends_with(content))
            })
            .count()
    }
}

fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> io::Result<T> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(value) = check() {
            return Ok(value);
        }
        thread::sleep(Duration::from_millis(20));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        format!("Waiting for {what}"),
    ))
}

fn message(content: &str, files: &[&str]) -> QueuedMessage {
    QueuedMessage {
        content: content.into(),
        attachments: files.iter().map(|path| (*path).into()).collect(),
        addressed_connected_folder_ids: vec![],
    }
}

fn edit(
    host: &HostClient,
    folder: &str,
    after: Uuid,
    draft: QueuedMessage,
) -> io::Result<ChatQueue> {
    let current = host.chat_queue(folder, CHAT)?;
    let update = host.edit_chat_queue(folder, CHAT, current.version, Some((after, draft)))?;
    assert!(!update.conflict);
    Ok(update.current)
}

#[test]
fn follow_up_waits_through_a_competing_admission_and_sends_once() -> io::Result<()> {
    let profile = Profile::new()?;
    let session = profile.launch()?;
    let host = &session.host;
    let folder = profile.register(host)?;
    let first = profile.start(host, &folder)?;
    let follow_up = "send this follow-up once";
    edit(host, &folder, first.request.id, message(follow_up, &[]))?;
    // This blocks the real model query in the window between the queue's idle
    // check and admission. The CLI/window start path doesn't need the catalog.
    let barrier = profile.peer.join("pause-catalog");
    fs::write(&barrier, [])?;
    fs::write(profile.peer.join("settle"), [])?;
    until("queue dispatch entering model discovery", || {
        profile.peer.join("catalog-entered").is_file().then_some(())
    })?;
    let second = profile.start(host, &folder)?;
    let dispatching = host.chat_queue(&folder, CHAT)?;
    assert!(dispatching.sending);
    assert_eq!(dispatching.draft.as_ref().unwrap().content, follow_up);
    assert_eq!(
        host.edit_chat_queue(&folder, CHAT, dispatching.version, None)
            .unwrap_err()
            .kind(),
        io::ErrorKind::WouldBlock,
    );
    fs::remove_file(&barrier)?;

    until("the queue following the admitted turn", || {
        let queue = host.chat_queue(&folder, CHAT).unwrap();
        (!queue.sending
            && queue
                .draft
                .as_ref()
                .is_some_and(|draft| draft.content == follow_up))
        .then_some(queue)
    })
    .map(|queue| assert!(queue.error.is_none() && !queue.held))?;
    assert_eq!(host.get(second.request.id)?.status, TurnStatus::Running);
    assert_eq!(profile.user_messages(follow_up), 0);
    fs::write(profile.peer.join("settle"), [])?;
    let sent = until("the follow-up's settled turn", || {
        host.list(Some(CHAT))
            .unwrap()
            .into_iter()
            .find(|turn| turn.request.prompt == follow_up && turn.status.is_terminal())
    })?;
    assert_eq!(sent.status, TurnStatus::Succeeded);
    assert_eq!(profile.user_messages(follow_up), 1);
    assert_eq!(profile.prompts(follow_up), 1);
    assert_eq!(host.list(Some(CHAT))?.len(), 3);
    assert!(host.chat_queue(&folder, CHAT)?.draft.is_none());
    Ok(())
}

#[test]
fn conflicting_edits_stop_and_restart_do_not_dispatch_a_draft() -> io::Result<()> {
    let profile = Profile::new()?;
    let session = profile.launch()?;
    let host = &session.host;
    let folder = profile.register(host)?;
    let first = profile.start(host, &folder)?;
    let empty = host.chat_queue(&folder, CHAT)?;
    let draft = message("held after Stop", &[]);
    let queued = edit(host, &folder, first.request.id, draft.clone())?;
    let conflict = host.edit_chat_queue(&folder, CHAT, empty.version, None)?;
    assert!(conflict.conflict && conflict.taken.is_none());
    assert_eq!(conflict.current, queued);
    host.stop(first.request.id)?;
    let held = until("Stop holding the queued draft", || {
        let queue = host.chat_queue(&folder, CHAT).unwrap();
        queue.held.then_some(queue)
    })?;
    assert_eq!(held.draft.as_ref(), Some(&draft));
    assert_eq!(profile.user_messages(&draft.content), 0);
    drop(session);

    let session = profile.launch()?;
    let host = &session.host;
    let restarted = host.chat_queue(&folder, CHAT)?;
    assert_ne!(restarted.version.session, empty.version.session);
    assert_eq!(restarted.version.revision, empty.version.revision);
    assert!(!restarted.held && restarted.draft.is_none());
    assert_eq!(host.get(first.request.id)?.status, TurnStatus::Stopped);
    let second = profile.start(host, &folder)?;
    let stale = host.edit_chat_queue(
        &folder,
        CHAT,
        empty.version,
        Some((second.request.id, draft.clone())),
    )?;
    assert!(stale.conflict);
    assert_eq!(stale.current, restarted);
    let updated = edit(host, &folder, second.request.id, draft.clone())?;
    let taken = host.edit_chat_queue(&folder, CHAT, updated.version, None)?;
    assert!(!taken.conflict);
    assert_eq!(taken.taken.as_ref(), Some(&draft));
    fs::write(profile.peer.join("settle"), [])?;
    until("the second turn settling", || {
        host.get(second.request.id)
            .ok()
            .filter(|r| r.status == TurnStatus::Succeeded)
    })?;
    assert_eq!(profile.user_messages(&draft.content), 0);
    assert_eq!(host.list(Some(CHAT))?.len(), 2);
    Ok(())
}

#[test]
fn failed_admission_returns_the_original_follow_up_for_editing() -> io::Result<()> {
    let profile = Profile::new()?;
    let session = profile.launch()?;
    let host = &session.host;
    let folder = profile.register(host)?;
    let first = profile.start(host, &folder)?;
    let draft = message("file disappeared before sending", &["gone.txt"]);
    let path = profile.folder.join("gone.txt");
    fs::write(&path, "attachment")?;
    let queued = edit(host, &folder, first.request.id, draft.clone())?;
    fs::remove_file(path)?;
    fs::write(profile.peer.join("settle"), [])?;
    let restored = until("the refused follow-up to return", || {
        let queue = host.chat_queue(&folder, CHAT).unwrap();
        queue.error.is_some().then_some(queue)
    })?;
    assert_eq!(restored.draft.as_ref(), Some(&draft));
    assert!(restored.version.revision > queued.version.revision && !restored.held);
    assert_eq!(host.list(Some(CHAT))?.len(), 1);
    assert_eq!(profile.user_messages(&draft.content), 0);
    let taken = host.edit_chat_queue(&folder, CHAT, restored.version, None)?;
    assert!(!taken.conflict);
    assert_eq!(taken.taken.as_ref(), Some(&draft));
    assert!(taken.current.draft.is_none() && taken.current.error.is_none());
    Ok(())
}

#[test]
fn settled_delete_removes_only_the_deleted_chats_saved_draft() -> io::Result<()> {
    use amplefile_host::{ChatEdit, FolderAct, desktop_chat_draft_path};

    let profile = Profile::new()?;
    let session = profile.launch()?;
    let host = &session.host;
    let folder = profile.register(host)?;
    let turn = profile.start(host, &folder)?;
    let draft = desktop_chat_draft_path(&profile.state, &folder, CHAT);
    let other = desktop_chat_draft_path(&profile.state, &folder, "other-chat");
    fs::create_dir_all(draft.parent().unwrap())?;
    fs::write(&draft, br#"{"text":"Keep until deleted"}"#)?;
    fs::write(&other, br#"{"text":"An unrelated draft"}"#)?;
    let cli = HostClient::connect_cli(&profile.state)?;
    let delete = || {
        cli.act(
            Uuid::new_v4(),
            &folder,
            FolderAct::ChatEdit(ChatEdit::Delete(CHAT.into())),
            Surface::Cli,
        )
    };
    assert_eq!(delete().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    assert!(draft.is_file());

    let follow_up = "this must not recreate a deleted Chat";
    edit(host, &folder, turn.request.id, message(follow_up, &[]))?;
    let barrier = profile.peer.join("pause-catalog");
    fs::write(&barrier, [])?;
    fs::write(profile.peer.join("settle"), [])?;
    until("the queued send preparing its model", || {
        profile.peer.join("catalog-entered").is_file().then_some(())
    })?;
    assert!(delete()?["recentlyDeleted"].is_object());
    assert!(!draft.exists());
    assert_eq!(fs::read(other)?, br#"{"text":"An unrelated draft"}"#);

    fs::remove_file(barrier)?;
    until("the queued send refusing a deleted Chat", || {
        let queue = host.chat_queue(&folder, CHAT).ok()?;
        queue.error.is_some().then_some(())
    })?;
    assert_eq!(host.list(Some(CHAT))?.len(), 1);
    assert_eq!(profile.prompts(follow_up), 0);
    assert_eq!(
        amplefile_core::chat_summary(&profile.folder, CHAT)
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound,
    );
    Ok(())
}
