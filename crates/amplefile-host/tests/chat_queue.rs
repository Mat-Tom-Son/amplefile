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
        self.launch_with("--state-root")
    }

    fn launch_with(&self, state_flag: &str) -> io::Result<Session> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_amplefile-engine"))
            .arg(state_flag)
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

    fn start(&self, host: &HostClient, folder: &str) -> amplefile_host::HostResult<TurnRecord> {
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

#[test]
fn desktop_lease_allows_reattachment_to_a_busy_engine_and_retires_it_when_idle() -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

    let profile = Profile::new()?;
    let host_dir = profile.state.join("native-host");
    fs::DirBuilder::new().mode(0o700).create(&host_dir)?;
    let lock = host_dir.join("desktop.lock");
    let first = fs::OpenOptions::new()
        .write(true)
        .read(true)
        .create_new(true)
        .mode(0o600)
        .open(&lock)?;
    first.lock_shared()?;
    let mut session = profile.launch_with("--desktop-state-root")?;
    let folder = profile.register(&session.host)?;
    let turn = profile.start(&session.host, &folder)?;
    let id = turn.request.id;
    until("the accepted Worker receiving its prompt", || {
        (profile.prompts(&turn.request.prompt) == 1).then_some(())
    })?;
    let token_path = host_dir.join("cli-session");
    let original_session = fs::read(&token_path)?;
    drop(first);

    let replacement = fs::OpenOptions::new().read(true).write(true).open(&lock)?;
    replacement.lock_shared()?;
    let reattached = HostClient::connect(&profile.state)?;
    assert_eq!(reattached.get(id)?.status, TurnStatus::Running);
    assert_eq!(fs::read(&token_path)?, original_session);
    reattached.stop(id)?;
    until("the detached Worker's stop to settle", || {
        (reattached.get(id).ok()?.status == TurnStatus::Stopped).then_some(())
    })?;
    assert!(
        session.child.try_wait()?.is_none(),
        "a desktop still owns the lease"
    );
    drop(replacement);

    let status = until("the idle Engine to retire after the lease closes", || {
        session.child.try_wait().unwrap()
    })?;
    assert!(status.success());
    assert!(!token_path.exists());
    let later_desktop = fs::OpenOptions::new().read(true).write(true).open(lock)?;
    later_desktop.lock_shared()?;
    let fresh_session = profile.launch_with("--desktop-state-root")?;
    assert_ne!(fs::read(token_path)?, original_session);
    assert_eq!(fresh_session.host.get(id)?.status, TurnStatus::Stopped);
    assert_eq!(profile.prompts(&turn.request.prompt), 1);
    Ok(())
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

#[cfg(target_os = "macos")]
#[test]
fn update_shutdown_checks_the_exact_live_turn_even_in_the_same_chat() -> io::Result<()> {
    let profile = Profile::new()?;
    let mut session = profile.launch()?;
    let host = &session.host;
    let folder = profile.register(host)?;
    let first = profile.start(host, &folder)?;
    let reviewed = host.restart_runs()?;
    fs::write(profile.peer.join("settle"), [])?;
    until("the first reply", || {
        (host.get(first.request.id).ok()?.status == TurnStatus::Succeeded).then_some(())
    })?;

    let second = profile.start(host, &folder)?;
    until("the new Worker turn", || {
        (profile.prompts("fixture waiting") == 2).then_some(())
    })?;
    assert!(!HostClient::begin_update_shutdown(
        &profile.state,
        [first.request.id].into(),
        reviewed.clone(),
    )?);
    assert_eq!(host.get(second.request.id)?.status, TurnStatus::Running);
    assert!(session.child.try_wait()?.is_none());
    until("the reviewed shutdown", || {
        HostClient::begin_update_shutdown(
            &profile.state,
            [second.request.id].into(),
            reviewed.clone(),
        )
        .ok()?
        .then_some(())
    })?;
    HostClient::finish_update_shutdown(&profile.state)?;
    until("the old Engine to exit", || {
        session.child.try_wait().ok().flatten()
    })?;
    let reopened = profile.launch()?;
    assert!(reopened.host.get(second.request.id)?.status.is_terminal());
    assert_eq!(profile.prompts("fixture waiting"), 2);
    Ok(())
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

#[test]
fn agent_send_handoff_survives_lost_reply_and_restores_only_an_unsent_draft() -> io::Result<()> {
    use amplefile_host::{
        AgentDraft, AgentSubmission, agent_submission_path, desktop_chat_draft_path,
    };

    let profile = Profile::new()?;
    let session = profile.launch()?;
    let host = &session.host;
    let root = profile.state.join("management");
    let marker = agent_submission_path(&profile.state);
    fs::create_dir_all(profile.state.join("native-window"))?;
    let chat = "conversation-agent-delivery".to_owned();
    let mut send = AgentSubmission {
        id: Uuid::new_v4(),
        chat: chat.clone(),
        draft: AgentDraft {
            text: "fixture waiting".into(),
            items: vec![],
        },
        addressed_connected_folder_ids: vec![],
    };

    fs::write(&marker, serde_json::to_vec(&send)?)?;
    // A desktop that loses its last window drops the reply socket.
    drop(HostClient::submit_agent_draft(&profile.state, send.id)?);
    until("the host reconciling a send without its window", || {
        (!marker.exists()).then_some(())
    })?;
    assert!(host.get(send.id)?.user_message_persisted);
    let receipt = host.receipt(Uuid::new_v4(), send.id)?;
    assert_eq!(receipt["state"], "ok");
    assert_eq!(receipt["receipt"]["surface"], "popover");
    assert_eq!(receipt["receipt"]["conversationId"], chat);
    assert_eq!(receipt["receipt"]["taskId"], send.id.to_string());
    let draft_path = desktop_chat_draft_path(&profile.state, "amplefile-agent", &chat);
    assert!(!draft_path.exists());
    fs::write(profile.peer.join("settle"), [])?;
    until("the detached turn settling", || {
        (host.get(send.id).ok()?.status == TurnStatus::Succeeded).then_some(())
    })?;
    let delivered = amplefile_core::read_chat(&root, &chat)?;
    assert_eq!(delivered.iter().filter(|row| row.role == "user").count(), 1);
    assert!(
        delivered
            .iter()
            .any(|row| row.role == "assistant" && row.content == "The first reply is finished.")
    );

    send.id = Uuid::new_v4();
    send.draft = AgentDraft {
        text: "  Keep my unsent message.\nWith its second line.  ".into(),
        items: vec![
            profile
                .home
                .join("missing.txt")
                .to_string_lossy()
                .into_owned(),
        ],
    };
    fs::write(&marker, serde_json::to_vec(&send)?)?;
    let result = HostClient::submit_agent_draft(&profile.state, send.id)?.wait();
    assert!(
        result.is_err(),
        "A missing reference should refuse the send"
    );
    let restored: AgentDraft = serde_json::from_slice(&fs::read(draft_path)?)?;
    assert_eq!(restored.text, send.draft.text);
    assert_eq!(restored.items, send.draft.items);
    assert_eq!(
        amplefile_core::read_chat(&root, &chat)?.len(),
        delivered.len()
    );
    assert!(!marker.exists());
    Ok(())
}

#[test]
fn agent_act_lane_refuses_deleting_a_chat_waiting_for_a_person() -> io::Result<()> {
    use amplefile_host::{ConversationAct, ManagementAct};

    let profile = Profile::new()?;
    let session = profile.launch()?;
    let host = &session.host;
    let chat = "conversation-agent-question".to_owned();
    let root = profile.state.join("management");
    let turn = host.start_agent(TurnRequest {
        id: Uuid::new_v4(),
        chat_id: chat.clone(),
        cwd: root.clone(),
        harness: Harness::Pi,
        model: Some("fixture/chat-fixture".into()),
        prompt: "fixture waiting".into(),
    })?;
    assert!(
        host.worker_chat_activity()?
            .iter()
            .any(|activity| { activity.chat == chat && activity.live_tasks == [turn.request.id] })
    );
    host.conversation(
        Uuid::new_v4(),
        None,
        ConversationAct::Ask {
            task: turn.request.id,
            question: "Which draft should I use?".into(),
            respondent: "person".into(),
            options: Vec::new(),
            asynchronous: false,
        },
        Surface::Cli,
    )?;
    until("the asking turn settling", || {
        host.get(turn.request.id)
            .ok()?
            .status
            .is_terminal()
            .then_some(())
    })?;
    until("the durable question appearing in Chat activity", || {
        host.worker_chat_activity()
            .ok()?
            .into_iter()
            .find(|activity| {
                activity.chat == chat
                    && activity.question
                    && !activity.running
                    && activity.live_tasks.is_empty()
                    && !activity.live_question
            })
    })?;

    let id = Uuid::new_v4();
    let error = host
        .management(
            id,
            ManagementAct::DeleteAgentChat { chat: chat.clone() },
            Surface::Popover,
        )
        .expect_err(
            "An Agent Chat with a durable unanswered question cannot move to Recently Deleted",
        );
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    assert!(error.to_string().contains("outstanding work"));
    let receipt = host.receipt(Uuid::new_v4(), id)?;
    assert_eq!(receipt["state"], "error");
    assert_eq!(receipt["command"], "agent.chat.delete");
    assert_eq!(receipt["receipt"]["surface"], "popover");
    assert_eq!(receipt["receipt"]["errorCode"], "conflict");
    assert!(receipt["receipt"]["undoRef"].is_null());
    assert!(!amplefile_core::read_chat(&root, &chat)?.is_empty());
    assert!(
        amplefile_core::list_recently_deleted(&profile.state)?
            .entries
            .is_empty()
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn sigterm_during_an_active_turn_preserves_the_turn_and_refuses_replay_after_restart()
-> io::Result<()> {
    let profile = Profile::new()?;
    let mut session = profile.launch()?;
    let folder = profile.register(&session.host)?;
    let turn = profile.start(&session.host, &folder)?;
    let id = turn.request.id;
    let prompt = &turn.request.prompt;
    until("the Worker receiving the accepted prompt", || {
        (profile.prompts(prompt) == 1).then_some(())
    })?;
    assert_eq!(session.host.get(id)?.status, TurnStatus::Running);
    assert_eq!(profile.user_messages(prompt), 1);

    let pid = session
        .child
        .id()
        .try_into()
        .expect("Engine PID fits pid_t");
    // SAFETY: pid belongs to the disposable Engine started by this test.
    if unsafe { libc::kill(pid, libc::SIGTERM) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let status = until("the signalled Engine to retire", || {
        session.child.try_wait().unwrap()
    })?;
    assert!(status.success(), "Engine exited with {status}");
    assert!(!profile.state.join("native-host/cli-session").exists());

    let restarted = profile.launch()?;
    let host = &restarted.host;
    let recovered = host.get(id)?;
    assert_eq!(recovered.status, TurnStatus::Stopped);
    assert!(recovered.user_message_persisted);
    assert_eq!(recovered.request.prompt, *prompt);
    let receipt = host.receipt(Uuid::new_v4(), id)?;
    assert_eq!(receipt["state"], "ok");
    assert_eq!(receipt["command"], "chat.send");

    let replay = host
        .start_worker(turn.request.clone(), &folder)
        .expect_err("An already accepted turn must not be dispatched again");
    assert_eq!(replay.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(host.list(Some(CHAT))?.len(), 1);
    assert_eq!(profile.user_messages(prompt), 1);
    assert_eq!(profile.prompts(prompt), 1);
    Ok(())
}

#[test]
fn changing_ignore_rules_is_receipted_and_updates_real_search() -> io::Result<()> {
    use amplefile_host::FolderAct;
    use serde_json::json;

    let profile = Profile::new()?;
    let session = profile.launch()?;
    let host = &session.host;
    let folder = profile.register(host)?;
    fs::create_dir(profile.folder.join("Drafts"))?;
    fs::write(profile.folder.join("Drafts/note.txt"), "walrus")?;
    fs::write(profile.folder.join("visible.txt"), "walrus")?;

    let search = || {
        host.act(
            Uuid::new_v4(),
            &folder,
            FolderAct::Search {
                scope: "files".into(),
                ranked: false,
                query: "walrus".into(),
                path: None,
                cursor: None,
                limit: None,
            },
            Surface::MainWindow,
        )
    };
    assert_eq!(
        search()?["files"].as_array().expect("search files").len(),
        2
    );

    let id = Uuid::new_v4();
    let update = host.act(
        id,
        &folder,
        FolderAct::SetIgnored {
            paths: vec!["./Drafts/".into(), "Drafts".into()],
            ignored: true,
        },
        Surface::MainWindow,
    )?;
    assert_eq!(update["paths"], json!(["Drafts"]));
    assert_eq!(update["patterns"], json!(["Drafts/"]));
    let receipt = host.receipt(Uuid::new_v4(), id)?;
    assert_eq!(receipt["receipt"]["command"], "files.ignore");
    assert_eq!(receipt["state"], "ok");

    let state = fs::read_dir(profile.state.join("state/connected-folders"))?
        .next()
        .expect("Connected Folder state")?
        .path();
    let rules: serde_json::Value = serde_json::from_slice(&fs::read(state.join("ignore.json"))?)?;
    assert_eq!(rules, json!({"version": 1, "patterns": ["Drafts/"]}));
    assert!(!profile.folder.join(".amplefile/ignore.json").exists());
    let matches = search()?;
    let files = matches["files"].as_array().expect("search files");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["path"], "visible.txt");

    host.act(
        Uuid::new_v4(),
        &folder,
        FolderAct::SetIgnored {
            paths: vec!["Drafts".into()],
            ignored: false,
        },
        Surface::MainWindow,
    )?;
    assert_eq!(
        search()?["files"].as_array().expect("search files").len(),
        2
    );
    Ok(())
}

#[test]
fn worker_reports_checkpoint_coverage_before_and_after_its_reply() -> io::Result<()> {
    let profile = Profile::new()?;
    let session = profile.launch()?;
    let host = &session.host;
    let folder = profile.register(host)?;
    let oversized = profile.folder.join("oversized.txt");
    fs::File::create(&oversized)?.set_len(100 * 1024 * 1024 + 1)?;

    let first = profile.start(host, &folder)?;
    until("live History omission", || {
        let record = host.get(first.request.id).ok()?;
        (record.status == TurnStatus::Running
            && record.history_notices == ["History skipped 1 oversized file."])
        .then_some(())
    })?;
    fs::File::create(profile.folder.join("another-large.txt"))?.set_len(100 * 1024 * 1024 + 1)?;
    fs::write(profile.peer.join("settle"), [])?;
    let finished = until("first Worker settlement", || {
        let record = host.get(first.request.id).ok()?;
        record.status.is_terminal().then_some(record)
    })?;
    assert_eq!(finished.status, TurnStatus::Succeeded);
    assert_eq!(
        finished.history_notices,
        [
            "History skipped 1 oversized file.",
            "History skipped 2 oversized files."
        ]
    );

    let history = fs::read_dir(profile.state.join("state/connected-folders"))?
        .next()
        .expect("Connected Folder state")?
        .path()
        .join("history");
    fs::rename(&history, history.with_file_name("saved-history"))?;
    fs::write(&history, b"non-directory in the checkpoint store")?;
    let second = profile.start(host, &folder)?;
    until("live History warning", || {
        let record = host.get(second.request.id).ok()?;
        (record.status == TurnStatus::Running
            && record
                .history_notices
                .iter()
                .any(|s| s.starts_with("History checkpoint warning: ")))
        .then_some(())
    })?;
    fs::write(profile.peer.join("settle"), [])?;
    let finished = until("second Worker settlement", || {
        let record = host.get(second.request.id).ok()?;
        record.status.is_terminal().then_some(record)
    })?;
    assert_eq!(finished.status, TurnStatus::Succeeded);
    assert!(finished.file_changes.is_none());
    assert!(finished.history_notices[0].contains("Not a directory"));
    Ok(())
}
