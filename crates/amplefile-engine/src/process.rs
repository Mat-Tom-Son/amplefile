//! Each turn owns a process group. Pipe reads/writes never block the host or
//! prevent Stop from reaping a harness that stopped reading its stdin.
use crate::{Engine, Harness, TurnRecord, Uuid, protocol};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs,
    io::{self, BufRead, BufReader, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};

const MAX_LINE: usize = 8 * 1024 * 1024;
pub(crate) const MAX_REPLY: usize = 8 * 1024 * 1024;
const SETUP: Duration = Duration::from_secs(30);

fn check_cancelled(cancelled: &AtomicBool) -> crate::EngineResult<()> {
    if cancelled.load(Ordering::Acquire) {
        return Err(crate::EngineError::with_kind(
            io::ErrorKind::Interrupted,
            "The turn was stopped.",
        ));
    }
    Ok(())
}

pub(crate) struct Wire {
    child: Child,
    #[cfg(target_os = "macos")]
    owner_pipe: Option<crate::mac_owner::OwnerPipe>,
    input: Option<SyncSender<Vec<u8>>>,
    output: Receiver<io::Result<Value>>,
    cancelled: Arc<AtomicBool>,
    cancel: Option<Value>,
    next_id: u64,
    pub(crate) deadline: Option<Instant>,
    pub(crate) turn: Option<(Engine, Uuid)>,
    pending: Option<crate::interactions::Pending>,
    session: Option<String>,
    steering: Option<crate::steering::Steering>,
    external_turn: Option<String>,
    acp_compaction: Option<(String, bool)>,
}
impl Wire {
    pub(crate) fn launch_command(
        mut command: Command,
        args: &[OsString],
        cwd: &Path,
        cancelled: Arc<AtomicBool>,
    ) -> crate::EngineResult<Self> {
        command
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0);
        // On Linux a crashed owner also drops its immediate external harness.
        #[cfg(target_os = "linux")]
        {
            let parent = std::process::id() as libc::pid_t;
            // SAFETY: the child configures its death signal and checks its parent via syscalls before exec.
            unsafe {
                command.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) < 0 {
                        return Err(io::Error::last_os_error());
                    }
                    if libc::getppid() != parent {
                        return Err(io::Error::from_raw_os_error(libc::ESRCH));
                    }
                    Ok(())
                });
            }
        }
        // Stop may have arrived during setup, before there was a process to reap.
        check_cancelled(&cancelled)?;
        let mut child = command.spawn()?;
        let mut input = child
            .stdin
            .take()
            .expect("The harness is spawned with piped stdin");
        let output = child
            .stdout
            .take()
            .expect("The harness is spawned with piped stdout");
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(8);
        let (lines, received) = mpsc::sync_channel(16);
        let wire = Self {
            child,
            #[cfg(target_os = "macos")]
            owner_pipe: None,
            input: Some(tx),
            output: received,
            cancelled,
            cancel: None,
            next_id: 0,
            deadline: None,
            turn: None,
            pending: None,
            session: None,
            steering: None,
            external_turn: None,
            acp_compaction: None,
        };
        #[cfg(target_os = "macos")]
        let wire = {
            // The Wire now owns shutdown even if the monitor cannot start.
            let mut wire = wire;
            wire.owner_pipe = Some(crate::mac_owner::OwnerPipe::attach(&wire.child)?);
            wire
        };
        std::thread::Builder::new()
            .name("harness-stdin".into())
            .spawn(move || {
                while let Ok(message) = rx.recv() {
                    if input
                        .write_all(&message)
                        .and_then(|_| input.flush())
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        std::thread::Builder::new()
            .name("harness-stdout".into())
            .spawn(move || {
                let mut reader = BufReader::new(output);
                let mut line = Vec::new();
                loop {
                    let message = match read_turn_line(&mut reader, &mut line) {
                        Ok(false) => break,
                        Ok(true) if line.iter().all(u8::is_ascii_whitespace) => {
                            line.clear();
                            continue;
                        }
                        Ok(true) => match serde_json::from_slice(&line) {
                            Ok(value) => Ok(value),
                            Err(e) if e.is_eof() && line.ends_with(b"\n") => continue,
                            Err(_) => Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "The harness sent invalid JSON.",
                            )),
                        },
                        Err(e) => Err(std::io::Error::from(e)),
                    };
                    line.clear();
                    let failed = message.is_err();
                    if lines.send(message).is_err() || failed {
                        break;
                    }
                }
            })?;
        Ok(wire)
    }
    pub(crate) fn provider_pid(&self) -> u32 {
        self.child.id()
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
    pub fn send(&mut self, value: Value) -> crate::EngineResult<()> {
        let mut bytes = serde_json::to_vec(&value)?;
        bytes.push(b'\n');
        self.send_bytes(bytes)
    }
    pub(crate) fn send_bytes(&mut self, bytes: Vec<u8>) -> crate::EngineResult<()> {
        self.input
            .as_ref()
            .ok_or_else(|| io::Error::other("The harness input is closed."))?
            .try_send(bytes)
            .map_err(|_| io::Error::other("The harness stopped accepting commands."))
            .map_err(Into::into)
    }
    pub fn close_input(&mut self) {
        self.input.take();
    }
    pub fn steering(
        &mut self,
        harness: Harness,
        session: &str,
        turn_id: &str,
    ) -> crate::EngineResult<()> {
        if let Some((engine, id)) = &self.turn {
            engine.update(*id, false, |r| r.can_steer = true)?;
        }
        self.external_turn = Some(turn_id.into());
        self.steering = Some(crate::steering::Steering::new(harness, session, turn_id));
        Ok(())
    }
    pub fn acp_steer_id(&self) -> Option<u64> {
        self.steering.as_ref()?.acp_prompt()
    }
    pub fn settle_acp_steer(&mut self, v: &Value, retry: bool) -> crate::EngineResult<()> {
        if self.steering.as_mut().is_some_and(|s| s.resolve(v))
            && retry
            && let Some((engine, id)) = &self.turn
        {
            engine.steering_available(*id)?;
        }
        Ok(())
    }
    pub fn steer_pending(&self) -> bool {
        self.steering.as_ref().is_some_and(|s| !s.idle())
    }
    pub fn claude_result_owed(&self, message: &Value) -> bool {
        self.steering
            .as_ref()
            .is_some_and(|s| s.claude() && !s.owns_claude_result(message))
    }
    pub fn set_cancel(&mut self, command: Value) {
        self.cancel = Some(command);
    }
    pub fn next(&mut self, deadline: Option<Instant>) -> crate::EngineResult<Value> {
        loop {
            if self.cancelled.load(Ordering::Acquire) {
                if let Some(value) = self.cancel.take()
                    && self.send(value).is_ok()
                {
                    let until = Instant::now() + Duration::from_millis(400);
                    while let Ok(Ok(v)) = self
                        .output
                        .recv_timeout(until.saturating_duration_since(Instant::now()))
                    {
                        if v["method"] == "turn/completed"
                            || v["type"] == "result"
                            || v["type"] == "agent_settled"
                            || v["result"]["stopReason"] == "cancelled"
                            || Instant::now() >= until
                        {
                            break;
                        }
                    }
                }
                return Err(crate::EngineError::with_kind(
                    io::ErrorKind::Interrupted,
                    "The turn was stopped.",
                ));
            }
            if self.steering.as_ref().is_some_and(|s| s.idle())
                && let Some((engine, id)) = &self.turn
                && let Some(req) = engine.take_steer(*id)
            {
                let mut steering = self
                    .steering
                    .take()
                    .expect("The idle steering slot was checked above");
                let res = steering.launch(self, req);
                self.steering = Some(steering);
                res?;
            }
            if self.pending.is_some()
                && let Some((engine, turn)) = &self.turn
                && let Some(answer) = engine.take_answer(*turn)
            {
                let response = self
                    .pending
                    .take()
                    .expect("The pending interaction was checked above")
                    .answer(answer);
                self.send(response)?;
            }
            if deadline
                .into_iter()
                .chain(self.deadline)
                .any(|d| Instant::now() >= d)
            {
                return Err(crate::EngineError::with_kind(
                    io::ErrorKind::TimedOut,
                    "The harness did not finish connecting in time.",
                ));
            }
            match self.output.recv_timeout(Duration::from_millis(25)) {
                Ok(Ok(v))
                    if self.acp_steer_id().is_none()
                        && self.steering.as_mut().is_some_and(|s| s.resolve(&v)) =>
                {
                    if let Some((engine, id)) = &self.turn {
                        engine.steering_available(*id)?;
                    }
                    if self.steering.as_ref().is_some_and(|s| s.claude()) {
                        return Ok(v);
                    }
                    continue;
                }
                Ok(result) => return result.map_err(Into::into),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(crate::EngineError::with_kind(
                        io::ErrorKind::UnexpectedEof,
                        "The harness closed before completing its turn.",
                    ));
                }
            }
        }
    }
    pub fn request(&mut self, method: &str, params: Value) -> crate::EngineResult<u64> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        Ok(id)
    }
    pub fn call(&mut self, method: &str, params: Value) -> crate::EngineResult<Value> {
        let id = self.request(method, params)?;
        let deadline = Instant::now() + SETUP;
        loop {
            let event = self.next(Some(deadline))?;
            if event.get("method").is_some() {
                self.handle_server_request(&event)?;
                continue;
            }
            if event["id"].as_u64() == Some(id) {
                return result(&event);
            }
        }
    }
    pub fn session(&mut self, id: &str) {
        self.session = Some(id.into());
    }
    pub fn interaction(&mut self, value: &Value) -> crate::EngineResult<bool> {
        if let Some(own) = &self.session
            && ["threadId", "sessionId"]
                .iter()
                .any(|k| value["params"][k].as_str().is_some_and(|s| s != own))
        {
            return Ok(false);
        }
        if let Some(turn) = &self.external_turn
            && value["params"]["turnId"]
                .as_str()
                .is_some_and(|s| s != turn)
        {
            return Ok(false);
        }
        self.scoped_interaction(value, None)
    }
    pub fn scoped_interaction(
        &mut self,
        value: &Value,
        child: Option<&str>,
    ) -> crate::EngineResult<bool> {
        let Some((engine, turn)) = &self.turn else {
            return Ok(false);
        };
        let Some(p) = crate::interactions::Pending::parse(value) else {
            return Ok(false);
        };
        if self.pending.is_some() {
            return Err(crate::EngineError::failure(
                "The harness requested two simultaneous interactions.",
            ));
        }
        engine.update(*turn, true, |r| {
            r.interaction = Some(p.view.clone());
            r.native_question = child.map(str::to_owned);
        })?;
        self.pending = Some(p);
        Ok(true)
    }
    pub fn wait_for_acp_compact(&mut self, session: &str) -> crate::EngineResult<()> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some((id, offered)) = &self.acp_compaction
                && id == session
            {
                return if *offered {
                    Ok(())
                } else {
                    Err(
                        crate::invalid("This harness does not offer /compact for this Chat.")
                            .into(),
                    )
                };
            }
            match self.next(Some(deadline)) {
                Ok(event) => self.handle_server_request(&event)?,
                Err(error) if error.kind() == io::ErrorKind::TimedOut => {
                    return Err(crate::invalid(
                        "This harness does not offer /compact for this Chat.",
                    )
                    .into());
                }
                Err(error) => return Err(error),
            }
        }
    }
    pub fn record_acp_compaction(&self) -> crate::EngineResult<()> {
        if let Some((session, offered)) = &self.acp_compaction
            && self.session.as_deref() == Some(session.as_str())
            && let Some((engine, turn)) = &self.turn
        {
            engine.update(*turn, false, |record| {
                record.advertised_compaction = Some(*offered);
            })?;
        }
        Ok(())
    }

    pub fn handle_server_request(&mut self, value: &Value) -> crate::EngineResult<()> {
        let params = &value["params"];
        if value["method"] == "session/update"
            && params["update"]["sessionUpdate"] == "available_commands_update"
            && let Some(id) = params["sessionId"].as_str()
            && self.session.as_deref().is_none_or(|session| session == id)
            && let Some(commands) = params["update"]["availableCommands"].as_array()
        {
            let offered = commands
                .iter()
                .any(|command| matches!(command["name"].as_str(), Some("compact" | "/compact")));
            self.acp_compaction = Some((id.to_owned(), offered));
            self.record_acp_compaction()?;
        }
        if self.interaction(value)? {
            return Ok(());
        }
        self.decline_server_request(value)
    }

    pub fn decline_server_request(&mut self, value: &Value) -> crate::EngineResult<()> {
        const FEEDBACK: &str = "Ask the person through AmpleFile’s chat ask verb.";
        let response = if value["type"] == "control_request"
            && value["request"]["subtype"] == "can_use_tool"
        {
            let id = &value["request_id"];
            let message = if value["request"]["tool_name"] == "AskUserQuestion" {
                "This question could not be shown in its Chat."
            } else {
                FEEDBACK
            };
            json!({
                "type": "control_response",
                "response": {
                    "subtype": "success",
                    "request_id": id,
                    "response": {"behavior": "deny", "message": message}
                }
            })
        } else if let (Some(method), Some(id)) = (value["method"].as_str(), value.get("id")) {
            let result = match method {
                "mcpServer/elicitation/request" => json!({"action":"decline"}),
                "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                    json!({"decision":"decline"})
                }
                "execCommandApproval" | "applyPatchApproval" => {
                    json!({"decision":{"denied":{"rejection":FEEDBACK}}})
                }
                "session/request_permission" => {
                    let reject = value["params"]["options"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|option| option["kind"] == "reject_once")
                        .and_then(|option| option["optionId"].as_str());
                    let outcome = match reject {
                        Some(id) => json!({"outcome": "selected", "optionId": id}),
                        None => json!({"outcome": "cancelled"}),
                    };
                    json!({"outcome": outcome})
                }
                _ => {
                    return self.send(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {
                            "code": -32601,
                            "message": "This AmpleFile adapter cannot answer this request."
                        }
                    }));
                }
            };
            json!({"jsonrpc":"2.0","id":id,"result":result})
        } else {
            return Ok(());
        };
        self.send(response).map_err(|error| {
            if error.kind() == io::ErrorKind::Interrupted {
                error
            } else {
                crate::EngineError::failure("The harness requested input outside this Chat. Continue the Chat and ask the Worker to use chat ask.")
            }
        })
    }
}
impl Drop for Wire {
    fn drop(&mut self) {
        self.input.take();
        let id = self.child.id() as i32;
        // Keep the leader unreaped until group shutdown, so its pid cannot be reused.
        if self.cancelled.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(80));
        }
        // SAFETY: id is the owned child process group created at launch.
        unsafe {
            libc::kill(-id, libc::SIGTERM);
        }
        std::thread::sleep(Duration::from_millis(60));
        // SAFETY: the same owned process group is still reserved for cleanup.
        unsafe {
            libc::kill(-id, libc::SIGKILL);
        }
        let _ = self.child.wait();
    }
}
/// Model events and MCP calls can include an entire editable value as well
/// as its expected result. Keep sign-in and stored Chat budgets independent.
pub(crate) fn read_turn_line(
    reader: &mut impl BufRead,
    line: &mut Vec<u8>,
) -> crate::EngineResult<bool> {
    #[cfg(target_os = "macos")]
    {
        if line.is_empty() && line.capacity() > MAX_LINE {
            *line = Vec::new();
        }
        Ok(reader.read_until(b'\n', line)? != 0)
    }
    #[cfg(not(target_os = "macos"))]
    read_line(reader, line)
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn large_turn_frame_keeps_next_event_separate_and_login_stays_bounded() {
    let mut frames = vec![b'a'; MAX_LINE + 1];
    frames.extend_from_slice(b"\n{}\n");
    let mut input = frames.as_slice();
    let mut line = Vec::new();
    assert!(read_turn_line(&mut input, &mut line).unwrap());
    assert_eq!(line.len(), MAX_LINE + 2);
    line.clear();
    assert!(read_turn_line(&mut input, &mut line).unwrap());
    assert_eq!(line, b"{}\n");
    assert!(!read_turn_line(&mut input, &mut line).unwrap());
    assert!(read_line(&mut frames.as_slice(), &mut Vec::new()).is_err());
}

pub(crate) fn read_line(
    reader: &mut impl BufRead,
    line: &mut Vec<u8>,
) -> crate::EngineResult<bool> {
    let before = line.len();
    loop {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            return Ok(line.len() > before);
        }
        let end = bytes.iter().position(|b| *b == b'\n');
        let n = end.map(|i| i + 1).unwrap_or(bytes.len());
        if line.len() + n > MAX_LINE {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::InvalidData,
                "A harness event exceeded 8 MiB.",
            ));
        }
        line.extend_from_slice(&bytes[..n]);
        reader.consume(n);
        if end.is_some() {
            return Ok(true);
        }
    }
}
pub(crate) fn result(value: &Value) -> crate::EngineResult<Value> {
    if let Some(e) = value.get("error") {
        return Err(crate::turn_failure::harness(
            &e["message"],
            "The harness rejected the request.",
        )
        .into());
    }
    value
        .get("result")
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "The harness did not return a result.",
            )
        })
        .map_err(Into::into)
}

pub(crate) struct Sink<'a> {
    engine: &'a Engine,
    id: Uuid,
    last_saved: Option<Instant>,
    cwd: &'a Path,
    pub files: crate::automations::provenance::ToolFiles,
    reply_len: usize,
    thought: Option<(String, Instant, String)>,
    next_thought: usize,
    tool_starts: std::collections::HashMap<String, Instant>,
    picture_calls: std::collections::HashMap<String, String>,
}
fn copilot_instructions_token(record: &TurnRecord, session: &str, instructions: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for value in [
        session,
        record.request.model.as_deref().unwrap_or(""),
        instructions,
    ] {
        hash.update((value.len() as u64).to_be_bytes());
        hash.update(value);
    }
    hash.finalize().into()
}

impl Sink<'_> {
    fn copilot_instructions_path(&self, record: &TurnRecord) -> std::path::PathBuf {
        self.engine
            .inner
            .store
            .session_path(&record.request, record.connected_folder_id.as_deref())
            .with_extension("copilot-instructions")
    }

    pub(super) fn copilot_instructions_due(
        &self,
        record: &TurnRecord,
        session: &str,
        instructions: &str,
    ) -> bool {
        let token = copilot_instructions_token(record, session, instructions);
        std::fs::read(self.copilot_instructions_path(record))
            .ok()
            .as_deref()
            != Some(token.as_slice())
    }

    pub(super) fn remember_copilot_instructions(
        &self,
        record: &TurnRecord,
        session: &str,
        instructions: &str,
    ) -> crate::EngineResult<()> {
        let token = copilot_instructions_token(record, session, instructions);
        crate::store::atomic(&self.copilot_instructions_path(record), &token).map_err(Into::into)
    }
    pub fn save_native_children(
        &mut self,
        nodes: &[crate::NativeChild],
        first: bool,
    ) -> crate::EngineResult<()> {
        self.engine
            .update(self.id, true, |turn| turn.native_children = nodes.to_vec())?;
        if first {
            crate::lock(&self.engine.inner.graph).mark_native_children(self.id)?;
        }
        Ok(())
    }
    pub fn session(&self, id: &str) -> crate::EngineResult<()> {
        if id.is_empty() || id.len() > 4096 {
            return Err(crate::EngineError::failure(
                "The harness returned an invalid session id.",
            ));
        }
        self.engine
            .update(self.id, true, |r| r.session_id = Some(id.to_owned()))
    }
    pub fn append(&mut self, text: &str) -> crate::EngineResult<()> {
        if text.is_empty() {
            return Ok(());
        }
        self.reply_len += text.len();
        if self.reply_len > MAX_REPLY {
            return Err(crate::EngineError::failure("The reply exceeds 8 MiB."));
        }
        let save = self.checkpoint_due();
        self.engine
            .update(self.id, save, |r| r.reply.push_str(text))
    }
    pub fn tool(&mut self, id: &str, name: &str, status: &str) -> crate::EngineResult<()> {
        self.tool_detail(id, name, status, None)
    }

    pub fn bind_picture_call(
        &mut self,
        id: &str,
        tool: &str,
        args: &Value,
    ) -> crate::EngineResult<()> {
        let direct = matches!(tool, "generate_image" | "mcp__amplefile__generate_image");
        let proxy = matches!(tool, "tool_call" | "mcp__amplefile__tool_call")
            && args["name"] == "generate_image";
        if !(direct || proxy)
            || id.is_empty()
            || id.len() > 1024
            || self.picture_calls.contains_key(id)
        {
            return Ok(());
        }
        let Some(call) = args["amplefileCall"]
            .as_str()
            .and_then(|call| crate::harness_tool::call_id(self.id, call).ok())
        else {
            return Ok(());
        };
        self.bind_picture_activity(id, crate::generated_image::activity_id(call))
    }

    pub fn bind_picture_result(&mut self, id: &str, result: &Value) -> crate::EngineResult<()> {
        if id.is_empty() || id.len() > 1024 || self.picture_calls.contains_key(id) {
            return Ok(());
        }
        let Some(image_id) = result["structuredContent"]["imageId"]
            .as_str()
            .or_else(|| result["structured_content"]["imageId"].as_str())
        else {
            return Ok(());
        };
        let canonical = {
            let state = crate::lock(&self.engine.inner.state);
            let Some(active) = state.active.get(&self.id) else {
                return Ok(());
            };
            active
                .pending_pictures
                .iter()
                .chain(&active.record.tools)
                .find(|step| {
                    step.id.starts_with("picture-")
                        && step
                            .image
                            .as_ref()
                            .is_some_and(|image| image.id == image_id)
                })
                .map(|step| step.id.clone())
        };
        if let Some(canonical) = canonical {
            self.bind_picture_activity(id, canonical)?;
        }
        Ok(())
    }

    fn bind_picture_activity(&mut self, id: &str, canonical: String) -> crate::EngineResult<()> {
        let _writer = crate::lock(&self.engine.inner.turn_writer);
        let mut state = crate::lock(&self.engine.inner.state);
        let Some(active) = state.active.get_mut(&self.id) else {
            return Ok(());
        };
        let record = &mut active.record;
        let image = active
            .pending_pictures
            .iter()
            .position(|step| step.id == canonical)
            .map(|idx| active.pending_pictures.remove(idx));
        if let Some(index) = record
            .tools
            .iter()
            .position(|step| step.id == id && step.id != canonical)
        {
            if record.tools.iter().any(|step| step.id == canonical) {
                record.tools.remove(index);
            } else {
                record.tools[index].id = canonical.clone();
                record.tools[index].name = "generate_image".into();
            }
        }
        if let Some(image) = image {
            if let Some(step) = record.tools.iter_mut().find(|step| step.id == canonical) {
                step.image = image.image;
                step.status = image.status;
            } else {
                crate::generated_image::push_activity(record, image);
            }
            let record = record.clone();
            drop(state);
            self.engine.inner.store.save(&record)?;
        }
        self.picture_calls.insert(id.to_owned(), canonical);
        Ok(())
    }

    pub fn tool_detail(
        &mut self,
        id: &str,
        name: &str,
        status: &str,
        detail: Option<&str>,
    ) -> crate::EngineResult<()> {
        self.tool_activity(id, name, status, detail, Vec::new(), None)
    }

    pub fn tool_paths(
        &mut self,
        id: &str,
        name: &str,
        status: &str,
        detail: Option<&str>,
        paths: impl Iterator<Item = impl AsRef<str>>,
        duration_ms: Option<u64>,
    ) -> crate::EngineResult<()> {
        let paths = paths
            .filter_map(|path| {
                let path = path.as_ref();
                (!path.is_empty() && path.len() <= 4096).then(|| path.to_owned())
            })
            .take(32)
            .collect();
        self.tool_activity(id, name, status, detail, paths, duration_ms)
    }

    pub fn thought(&mut self, delta: &str) -> crate::EngineResult<()> {
        let (id, began, text) = self.thought.get_or_insert_with(|| {
            self.next_thought += 1;
            (
                format!("thought-{}", self.next_thought),
                Instant::now(),
                String::new(),
            )
        });
        let limit = delta.floor_char_boundary(8192usize.saturating_sub(text.len()));
        text.push_str(&delta[..limit]);
        let (id, duration, text) = (id.clone(), began.elapsed().as_millis() as u64, text.clone());
        self.tool_activity(
            &id,
            "Thinking",
            "running",
            Some(&text),
            Vec::new(),
            Some(duration),
        )
    }

    pub fn finish_thought(&mut self) -> crate::EngineResult<()> {
        if let Some((id, began, text)) = self.thought.take() {
            self.tool_activity(
                &id,
                "Thinking",
                "succeeded",
                Some(&text),
                Vec::new(),
                Some(began.elapsed().as_millis() as u64),
            )?;
        }
        Ok(())
    }

    fn tool_activity(
        &mut self,
        id: &str,
        name: &str,
        status: &str,
        detail: Option<&str>,
        paths: Vec<String>,
        duration_ms: Option<u64>,
    ) -> crate::EngineResult<()> {
        if id.is_empty() || id.len() > 1024 {
            return Ok(());
        }
        // Claude Code, Pi and ACP normally send separate start and finish
        // events without a duration. Prefer a provider's own timing when given.
        let duration_ms = if status == "running" {
            if name != "Thinking" && self.tool_starts.len() < 128 {
                self.tool_starts
                    .entry(id.to_owned())
                    .or_insert_with(Instant::now);
            }
            duration_ms
        } else {
            let began = self.tool_starts.remove(id);
            duration_ms.or_else(|| began.map(|start| start.elapsed().as_millis() as u64))
        };
        if status != "running"
            && let Some(paths) = self.files.settle(id)
            && status == "succeeded"
        {
            self.engine.note_tool_placement(self.id, self.cwd, paths);
        }
        let detail = detail
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(8192).collect());
        let save = self.checkpoint_due();
        let (id, name) = self.picture_calls.get(id).map_or((id, name), |canonical| {
            (canonical.as_str(), "generate_image")
        });
        self.engine.update(self.id, save, |r| {
            if let Some(t) = r.tools.iter_mut().find(|t| t.id == id) {
                t.status = status.into();
                if detail.is_some() {
                    t.detail = detail;
                }
                if !paths.is_empty() {
                    t.paths = paths;
                }
                if duration_ms.is_some() {
                    t.duration_ms = duration_ms;
                }
                if !name.is_empty() {
                    t.name = name.chars().take(200).collect();
                }
            } else {
                if r.tools.len() >= 128 {
                    r.tools.remove(0);
                }
                r.tools.push(crate::ToolActivity {
                    image: None,
                    detail,
                    paths,
                    duration_ms,
                    id: id.into(),
                    name: name.chars().take(200).collect(),
                    status: status.into(),
                });
            }
        })
    }
    pub fn codex_image(&self, id: &str, item: &Value) -> crate::EngineResult<()> {
        let base = &self.engine.inner.store.base;
        let bytes = crate::generated_image::codex_bytes(base, item)?;
        let record = self.engine.get(self.id)?;
        let image = if record.is_agent && record.picture_child {
            crate::generated_image::temporary_picture(&bytes, "Picture")?
        } else {
            crate::generated_image::save(base, &bytes, "Picture")?
        };
        self.engine.update(self.id, true, |r| {
            if let Some(t) = r.tools.iter_mut().find(|t| t.id == id) {
                t.image = Some(image);
            }
        })
    }
    pub fn claude_usage(
        &self,
        v: &Value,
        model: Option<&str>,
        resumed: bool,
    ) -> crate::EngineResult<()> {
        let previous = self.engine.get(self.id)?.usage;
        let Some(mut u) = crate::usage::claude(
            &self.engine.inner.store.root,
            v,
            model,
            resumed || previous.is_some(),
        )?
        else {
            return Ok(());
        };
        if let Some(prev) = previous {
            u.input_tokens = u
                .input_tokens
                .checked_add(prev.input_tokens)
                .ok_or_else(|| io::Error::other("Invalid Claude token count."))?;
            u.output_tokens = u
                .output_tokens
                .checked_add(prev.output_tokens)
                .ok_or_else(|| io::Error::other("Invalid Claude token count."))?;
            u.amount_usd = u.amount_usd.zip(prev.amount_usd).map(|(a, b)| a + b);
        }
        self.usage(Some(u))
    }
    pub fn context_usage(
        &self,
        used: Option<u64>,
        capacity: Option<u64>,
    ) -> crate::EngineResult<()> {
        if let Some(used) = used {
            let context = crate::ChatContextUsage {
                used,
                capacity: capacity.filter(|n| *n > 0),
            };
            self.engine
                .update(self.id, false, |r| r.context_usage = Some(context))?;
        }
        Ok(())
    }
    pub fn tool_count(&self) -> usize {
        crate::lock(&self.engine.inner.state)
            .active
            .get(&self.id)
            .map_or(0, |active| active.record.tools.len())
    }

    pub fn reply_segments(
        &self,
        segments: Vec<crate::protocol::ReplySegment>,
    ) -> crate::EngineResult<()> {
        self.engine
            .update(self.id, false, |record| record.reply_segments = segments)
    }

    pub fn usage(&self, usage: Option<crate::TurnUsage>) -> crate::EngineResult<()> {
        if usage.is_some() {
            self.engine.update(self.id, false, |r| r.usage = usage)?;
        }
        Ok(())
    }
    pub fn replace(&mut self, text: &str) -> crate::EngineResult<()> {
        if text.len() > MAX_REPLY {
            return Err(crate::EngineError::failure("The reply exceeds 8 MiB."));
        }
        self.reply_len = text.len();
        let save = self.checkpoint_due();
        self.engine.update(self.id, save, |r| {
            r.reply_segments.clear();
            r.reply.clear();
            r.reply.push_str(text);
        })
    }
    fn checkpoint_due(&mut self) -> bool {
        let save = self
            .last_saved
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
        if save {
            self.last_saved = Some(Instant::now());
        }
        save
    }
}
pub(crate) fn run(
    engine: &Engine,
    record: &TurnRecord,
    program: &Path,
    cancel: &Arc<AtomicBool>,
    before: Option<&amplefile_core::TurnCheckpointCoverage>,
    automation_title: Option<&str>,
) -> crate::EngineResult<()> {
    check_cancelled(cancel)?;
    let mut prepared = record.clone();
    if !prepared.compaction {
        engine.inner.store.prepare_prompt(&mut prepared)?;
    } else if prepared.connected_folder_id.is_some()
        && engine.inner.store.folder_id(&prepared.request.cwd)? != prepared.connected_folder_id
    {
        return Err(crate::invalid("The Connected Folder moved before compaction.").into());
    }
    let standing =
        crate::turn_context::standing(&engine.inner.store.base, &prepared, automation_title)?;
    let context = crate::turn_context::turn(engine, &prepared, before)?;
    let (refs, pictures) = crate::attachments::context(engine, &prepared)?;
    if !refs.is_empty() {
        prepared.request.prompt = format!("{refs}\n\n{}", prepared.request.prompt);
    }
    if !context.is_empty() {
        prepared.request.prompt = format!("{context}\n\n{}", prepared.request.prompt);
    }
    let tool_server = crate::tool_server::ToolServer::for_turn(engine, &prepared);
    if tool_server.is_some() && !prepared.compaction {
        let guide = crate::harness_tool::call_guide(prepared.request.id);
        prepared.request.prompt = format!(
            "{guide} For collaboration actions it is also the receipt ID.\n\n{}",
            prepared.request.prompt
        );
    }
    let record = &prepared;
    let mut sink = Sink {
        engine,
        id: record.request.id,
        last_saved: None,
        reply_len: 0,
        thought: None,
        next_thought: 0,
        tool_starts: Default::default(),
        picture_calls: Default::default(),
        cwd: &record.request.cwd,
        files: Default::default(),
    };
    let request = &record.request;
    let session = record.session_id.as_deref();
    let mut args: Vec<OsString> = match request.harness {
        Harness::Codex => vec!["app-server".into(), "--listen".into(), "stdio://".into()],
        Harness::ClaudeCode => {
            let mut args: Vec<OsString> = [
                "--print",
                "--verbose",
                "--output-format",
                "stream-json",
                "--input-format",
                "stream-json",
                "--include-partial-messages",
                "--replay-user-messages",
                "--setting-sources",
                "project,local",
                "--strict-mcp-config",
                "--permission-prompt-tool",
                "stdio",
            ]
            .into_iter()
            .map(Into::into)
            .collect();
            if let Some(session) = session {
                args.extend(["--resume".into(), session.into()]);
            }
            if let Some(level) = &record.thinking {
                args.extend(["--effort".into(), level.into()]);
            }
            if let Some(model) = &request.model {
                args.extend(["--model".into(), model.into()]);
            }
            args
        }
        Harness::Antigravity => {
            crate::setup::auth::antigravity_args(&engine.inner.store.base, program)
        }
        Harness::Copilot => vec!["--acp".into(), "--stdio".into()],
        Harness::Pi => {
            let key = session
                .map(Uuid::parse_str)
                .transpose()
                .map_err(io::Error::other)?
                .unwrap_or_else(Uuid::new_v4);
            sink.session(&key.to_string())?;
            let path: PathBuf =
                fs::canonicalize(engine.inner.store.root.join("pi"))?.join(format!("{key}.jsonl"));
            let mut args: Vec<OsString> = ["--mode", "rpc", "--session"]
                .into_iter()
                .map(Into::into)
                .collect();
            args.push(path.into_os_string());
            // Only an admitted Chat gets Pi's own Skills and Extensions.
            // Keep compaction, probes and other maintenance work isolated.
            if tool_server.is_none() || record.compaction {
                args.extend(["--no-extensions".into(), "--no-skills".into()]);
            }
            args.push("--no-prompt-templates".into());
            if let Some(level) = &record.thinking {
                args.extend(["--thinking".into(), level.into()]);
            }
            if let Some(model) = request.model.as_deref().filter(|model| *model != "default") {
                args.extend(["--model".into(), model.into()]);
            }
            args
        }
    };
    let claude_policy = (request.harness == Harness::ClaudeCode)
        .then(crate::claude_permissions::Restrictions::local);
    if let Some(policy) = &claude_policy {
        policy.launch_args(&mut args);
    }
    let mut instruction_file = None;
    if !standing.is_empty() && matches!(request.harness, Harness::ClaudeCode | Harness::Pi) {
        // A released instructions entry may exceed the OS limit for one argv string.
        let mut file = tempfile::NamedTempFile::new_in(&engine.inner.store.root)?;
        file.write_all(standing.as_bytes())?;
        file.flush()?;
        let key = if request.harness == Harness::ClaudeCode {
            args.extend(["--system-prompt-snapshot".into(), "off".into()]);
            "--append-system-prompt-file"
        } else {
            "--append-system-prompt"
        };
        args.extend([key.into(), file.path().as_os_str().to_owned()]);
        instruction_file = Some(file);
    }
    if let Some(tools) = &tool_server {
        match request.harness {
            Harness::ClaudeCode => {
                args.extend([
                    "--mcp-config".into(),
                    serde_json::to_string(&json!({"mcpServers":{"amplefile":tools.mcp()?}}))?
                        .into(),
                ]);
            }
            Harness::Codex => {
                for (key, value) in [
                    ("command", serde_json::to_string(&tools.host)?),
                    ("args", r#"["--harness-tools"]"#.into()),
                    (
                        "env.AMPLEFILE_TOOL_CONTEXT",
                        serde_json::to_string(&tools.context()?)?,
                    ),
                ] {
                    args.extend([
                        "-c".into(),
                        format!("mcp_servers.amplefile.{key}={value}").into(),
                    ]);
                }
            }
            _ => {}
        }
    }
    #[cfg(target_os = "linux")]
    amplefile_core::rpm_installation::require_current()?;
    let mut command = engine.external_command(request.harness, program)?;
    command.env("AMPLEFILE_CLI_STATE_DIR", &engine.inner.store.base);
    if request.harness == Harness::Pi
        && let Some(tools) = &tool_server
    {
        let extension = engine.inner.pi_extension.path(&engine.inner.store.root)?;
        args.extend(["--extension".into(), extension.into_os_string()]);
        command.env("AMPLEFILE_TOOL_CONTEXT", tools.context()?);
        command.env("AMPLEFILE_TOOL_SERVER", &tools.host);
        // prepare_prompt revalidated the exact registration and portable ID.
        // Do not inherit a parent turn's project scope.
        command.env_remove("AMPLEFILE_PI_CONNECTED_FOLDER");
        if record.connected_folder_id.is_some() && !record.is_agent && !record.compaction {
            command.env("AMPLEFILE_PI_CONNECTED_FOLDER", &request.cwd);
        }
    }
    let claude_login = (request.harness == Harness::ClaudeCode)
        .then(|| engine.claude_turn_login(program, cancel))
        .flatten();
    let mut wire = Wire::launch_command(command, &args, &request.cwd, cancel.clone())?;
    wire.turn = Some((engine.clone(), request.id));
    if let Some(policy) = claude_policy {
        let mode = policy.select(&mut wire)?;
        if let Some(turn) = crate::lock(&engine.inner.state).active.get_mut(&request.id) {
            turn.runtime_mode = mode;
        }
    }
    let result = match request.harness {
        Harness::Codex => protocol::codex(
            &mut wire,
            &mut sink,
            record,
            &standing,
            &pictures,
            tool_server.is_some(),
        ),
        Harness::ClaudeCode => {
            let outcome = protocol::claude(&mut wire, &mut sink, record, &pictures);
            if !cancel.load(Ordering::Acquire)
                && let Err(e) = engine.observe_claude_result(claude_login.as_deref(), &outcome)
            {
                eprintln!("Could not save Claude Code sign-in status: {e}");
            }
            outcome
        }
        Harness::Pi => protocol::pi(&mut wire, &mut sink, record, &pictures),
        Harness::Antigravity | Harness::Copilot => protocol::acp(
            &mut wire,
            &mut sink,
            record,
            tool_server.as_ref(),
            &standing,
            &pictures,
        ),
    };
    drop(instruction_file);
    result
}
