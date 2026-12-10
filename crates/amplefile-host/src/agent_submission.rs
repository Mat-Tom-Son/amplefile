//! The desktop retires the editable draft before handing its send to the
//! host. The host resolves that handoff even if the popover process exits.
use super::*;

#[derive(Debug, serde::Deserialize, serde::Serialize)]
pub struct AgentSubmission {
    pub id: Uuid,
    pub chat: String,
    pub draft: AgentDraft,
    pub addressed_connected_folder_ids: Vec<String>,
}

#[derive(Clone, Default, Debug, serde::Deserialize, serde::Serialize)]
pub struct AgentDraft {
    pub text: String,
    pub items: Vec<String>,
}

pub fn agent_submission_path(root: &Path) -> PathBuf {
    root.join("native-window/agent-send.json")
}

impl AgentSubmission {
    pub fn restore_unsent(&self, root: &Path) -> crate::HostResult<()> {
        let path = desktop_chat_draft_path(root, "amplefile-agent", &self.chat);
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("Missing Chat draft directory."))?;
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(parent)?;
        let file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(file.as_file(), &self.draft)?;
        match file.persist_noclobber(path) {
            Err(error) if error.error.kind() != io::ErrorKind::AlreadyExists => {
                return Err(error.error.into());
            }
            _ => {}
        }
        fs::remove_file(agent_submission_path(root)).map_err(Into::into)
    }
}

pub struct AgentSendReply(UnixStream);

impl AgentSendReply {
    pub fn wait(self) -> crate::HostResult<TurnRecord> {
        wire::read_response(&self.0)?.into_result()
    }
}

impl HostClient {
    pub fn submit_agent_draft(root: &Path, id: Uuid) -> crate::HostResult<AgentSendReply> {
        let client = Self::client_for(root, "session")?;
        let mut stream = client.socket.connect()?;
        stream.set_read_timeout(Some(Duration::from_secs(120)))?;
        stream.set_write_timeout(Some(Duration::from_millis(300)))?;
        // This small frame commits the handoff. No UI work waits for a reply
        // or for the host to select a model or start the turn.
        wire::write_request(
            &mut stream,
            &Request {
                version: wire::VERSION,
                report_build: false,
                request_id: None,
                created_at_ms: None,
                token: client.token,
                command: Command::SubmitAgentDraft { id },
            },
        )?;
        Ok(AgentSendReply(stream))
    }
}

fn read(root: &Path) -> crate::HostResult<AgentSubmission> {
    let file = fs::File::open(agent_submission_path(root))?;
    let submission: AgentSubmission = serde_json::from_reader(file)?;
    if !amplefile_core::valid_chat_id(&submission.chat) {
        return Err(crate::HostError::failure("Invalid AmpleFile Agent Chat."));
    }
    Ok(submission)
}

/// Only the profile's new host, after taking the owner lock, can reconcile
/// an interrupted submission. It never replays the send.
pub(super) fn recover(root: &Path, engine: &Engine) -> crate::HostResult<()> {
    let submission = match read(root) {
        Ok(value) => value,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let delivered = match engine.get(submission.id) {
        Ok(turn) => turn.user_message_persisted,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    let message_id = format!("{}-user", submission.id);
    let saved = if delivered {
        true
    } else {
        match amplefile_core::read_chat(&root.join("management"), &submission.chat) {
            Ok(messages) => messages.iter().any(|message| message.id == message_id),
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.into()),
        }
    };
    if saved {
        fs::remove_file(agent_submission_path(root)).map_err(Into::into)
    } else {
        submission.restore_unsent(root)
    }
}

impl Server {
    pub(super) fn submit_agent_draft(&self, id: Uuid) -> Response {
        let submission = match read(&self.root) {
            Ok(value) if value.id == id => value,
            Ok(_) => {
                return Response::from_result::<()>(Err(crate::HostError::failure(
                    "The draft changed.",
                )));
            }
            Err(error) => return Response::from_result::<()>(Err(error)),
        };
        let response = self.perform(id, "agent.send", Surface::Popover, || {
            let _fence = self
                .work_fence
                .read()
                .map_err(|_| io::Error::other("Chat reservation unavailable"))?;
            let choice = self
                .engine
                .resolve_model(Some("amplefile-agent"), Some(&submission.chat))?;
            let request = TurnRequest {
                id,
                chat_id: submission.chat.clone(),
                cwd: self.root.join("management"),
                harness: choice.id,
                model: Some(choice.model.clone()),
                prompt: submission.draft.text.trim().to_owned(),
            };
            self.engine
                .start_agent_message(
                    request,
                    Surface::Popover.label(),
                    None,
                    &submission.draft.items,
                    &submission.addressed_connected_folder_ids,
                )
                .map_err(Into::into)
        });
        if let Err(error) = recover(&self.root, &self.engine) {
            eprintln!("Could not reconcile the AmpleFile Agent draft: {error}");
        }
        response
    }
}
