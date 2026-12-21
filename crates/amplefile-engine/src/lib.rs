//! The native host owns the Engine. Each accepted turn has an immutable identity
//! and a machine-local result that can be read after the window or harness exits.
use amplefile_core::RecoverPoison;

use std::os::unix::fs::DirBuilderExt;
mod activity;
pub use activity::EngineWork;
mod addressed_workers;
mod attachments;
mod automation_declaration;
mod automation_message;
#[cfg(target_os = "linux")]
mod automation_power;
mod automation_watch;
mod automations;
mod auxiliary;
mod background_wait;
pub mod limits;
mod titles;
pub use attachments::{Attachment, agent_references, worker_file_references};
pub use automations::Automations;
#[cfg(target_os = "macos")]
pub use automations::restart::RestartRuns;
mod catalog;
mod choices;
mod claude_login;
mod claude_permissions;
pub use catalog::{HarnessModels, ModelInfo, Reasoning};
pub use choices::{ModelChoice, ModelChoices, SavedChoice};
mod chat_tools;
mod child_chats;
mod child_tools;
mod native_children;
pub use child_chats::ChildChat;
pub use native_children::{ChildStep, NativeChild};
mod error;
pub use error::{EngineError, EngineResult};
mod generated_image;
mod harness;
mod harness_tool;
pub use harness_tool::session_token_matches;
mod image_key_migration;
mod image_keyring;
mod image_provider;
mod recall;
mod thread_tools;
pub use generated_image::{
    ChatToolImage, PicturePlacement, add_generated_image, generated_image_path,
    generated_image_placement, read_generated_image,
};
pub use image_provider::ImageModelChoice;
mod installed;
#[cfg(target_os = "macos")]
mod mac_owner;
mod pi_extension;
mod probe;
mod process;
pub use probe::{HarnessReadiness, HarnessStatus};
mod collaboration;
pub use collaboration::{QuestionInput, SettledChatChange};
mod copy_chat;
mod interactions;
mod job_output;
mod job_pattern;
mod job_tool_reply;
mod jobs;
mod journal;
mod operations;
mod overview;
mod setup;
mod steering;
pub use setup::{HarnessUpdate, InstallOwner, SetupAction, SetupPhase, SetupRequest, SetupState};
mod worktrees;
pub use operations::EngineOperation;
pub use worktrees::WorktreeAction;
mod protocol;
mod recorded_turn;
pub use recorded_turn::RecordedTurn;
mod retention;
pub use interactions::{
    Interaction, InteractionOption, InteractionQuestion, ToolActivity, ToolActivityStatus,
};
mod requests;
pub use requests::{
    Action, AttachmentReference, ChatWork, ChatWorkState, ChildRequests, ChildSummary, EngineChild,
    Field, Job, LimitHit, PersonQuestion, Question, RequestDetail, RequestRecord, RequestUsage,
    ResultEnvelope, ResultFile, ResultRecord, WorkFile, WorkPlacement, WorkerChatActivity,
};
pub const DELEGATED_FOLLOW_UP_NOTE: &str =
    "Continuing with results or questions from delegated work.";
mod store;
mod tool_catalog;
mod tool_search;
mod tool_server;
mod turn_context;
mod turn_failure;
mod turn_history;
mod turn_journal;
mod usage;
use requests::Admission;
pub use tool_server::serve_harness_tools_with;
pub use usage::{ChatContextUsage, TurnUsage};

pub use harness::Harness;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
pub use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnRequest {
    pub id: Uuid,
    pub chat_id: String,
    pub cwd: PathBuf,
    pub harness: Harness,
    pub prompt: String,
    pub model: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TurnStatus {
    Running,
    Succeeded,
    Failed,
    Stopped,
    Interrupted,
}

impl TurnStatus {
    pub fn is_terminal(self) -> bool {
        self != Self::Running
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnRecord {
    pub request: TurnRequest,
    pub status: TurnStatus,
    pub reply: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) reply_segments: Vec<protocol::ReplySegment>,
    pub error: Option<String>,
    pub started_at_ms: u64,
    pub ended_at_ms: Option<u64>,
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_folder_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_agent_task: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_changes: Option<amplefile_core::TurnFileChanges>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history_notices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TurnUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_usage: Option<ChatContextUsage>,
    #[serde(default)]
    pub user_message_persisted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delegated_follow_up: bool,
    #[serde(default)]
    pub request_id: Option<String>,
    #[serde(default)]
    pub is_agent: bool,
    #[serde(default)]
    pub tools: Vec<ToolActivity>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub native_children: Vec<NativeChild>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_question: Option<String>,
    #[serde(default)]
    pub can_steer: bool,
    #[serde(default)]
    pub compaction: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advertised_compaction: Option<bool>,
    #[serde(default)]
    pub(crate) picture_child: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addressed_connected_folder_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attachment_inputs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interaction: Option<Interaction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    interaction_answers: Vec<interactions::InteractionAnswer>,
}

impl TurnRecord {
    pub(crate) fn clear_interactions(&mut self) {
        self.interaction = None;
        self.native_question = None;
        self.can_steer = false;
        for item in &mut self.tools {
            if item.status == ToolActivityStatus::Running {
                item.status = ToolActivityStatus::Interrupted;
            }
        }
    }
    pub fn user_message_id(&self) -> String {
        format!("{}-user", self.request.id)
    }
    pub fn assistant_message_id(&self) -> String {
        format!("{}-assistant", self.request.id)
    }
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub(crate) fn stamp(ms: u64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms as i64)
        .unwrap_or(chrono::DateTime::UNIX_EPOCH)
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().recover_poison()
}

struct ActiveTurn {
    harness_token: String,
    tool_calls: harness_tool::Calls,
    background: background_wait::Work,
    pending_pictures: Vec<ToolActivity>,
    runtime_mode: &'static str,
    record: TurnRecord,
    cancelled: Arc<AtomicBool>,
    asking: bool,
    steer: Option<steering::Steer>,
    answer: Option<serde_json::Value>,
}
struct TurnReservation {
    id: Uuid,
    connected_folder_id: Option<String>,
}

#[derive(Default)]
struct State {
    turns: Vec<std::thread::JoinHandle<()>>,
    active: HashMap<Uuid, ActiveTurn>,
    admitting: Option<TurnReservation>,
    turn_count: Option<std::sync::mpsc::Sender<Option<usize>>>,
    setups: HashMap<Harness, Arc<setup::Operation>>,
    shutting_down: bool,
    auxiliary: Vec<std::sync::Weak<AtomicBool>>,
    queued_answers: std::collections::BTreeMap<String, collaboration::QueuedAnswer>,
    pending_handoffs: HashMap<(String, String), Uuid>,
}
impl State {
    fn publish_turn_count(&self) {
        if let Some(sender) = &self.turn_count {
            let _ = sender.send(Some(
                self.active
                    .values()
                    .filter(|turn| !turn.record.compaction)
                    .count(),
            ));
        }
    }
}
struct Inner {
    activity: Arc<Mutex<activity::Activity>>,
    claude_login: Mutex<Option<String>>,
    catalog_stale: AtomicBool,
    image_key_io: Mutex<()>,
    image_keys: Mutex<HashMap<String, zeroize::Zeroizing<String>>>,
    computer: amplefile_computer::ComputerControl,
    pi_extension: pi_extension::Cache,
    store: store::Store,
    state: Mutex<State>,
    // Serialize admission and persistence without excluding turn status reads.
    // When both are needed, acquire this before state.
    turn_writer: Mutex<()>,
    drained: Condvar,
    catalog: Mutex<Option<(std::time::Instant, Vec<HarnessModels>)>>,
    update_checks: setup::updates::UpdateChecks,
    choice_writer: Mutex<()>,
    chat_reasoning: Mutex<HashMap<choices::ChatReasoningKey, String>>,
    automation_observer: Mutex<Option<automations::provenance::Observer>>,
    graph: Mutex<requests::Graph>,
    parent_handle_salt: Uuid,
    jobs: jobs::Jobs,
    worktrees: worktrees::Worktrees,
    programs: HashMap<Harness, PathBuf>,
    release_helpers: Option<tempfile::TempDir>,
}

#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

/// Watch this directory for invalidation, then fetch current scoped records through the Engine.
pub fn turn_updates_dir(state: &std::path::Path) -> std::path::PathBuf {
    state.join("native-engine-v1/turns")
}

/// Turn that held the Chat when another turn tried to enter it.
#[derive(Debug)]
pub struct ChatBusy(pub Uuid);

impl std::fmt::Display for ChatBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("This Chat already has a running turn.")
    }
}

impl std::error::Error for ChatBusy {}

impl Engine {
    pub fn open(state_root: impl AsRef<Path>) -> crate::EngineResult<Self> {
        Self::open_with_programs(state_root, HashMap::new())
    }

    /// Explicit external executable locations, for managed installations and protocol fixtures.
    pub fn open_with_programs(
        state_root: impl AsRef<Path>,
        programs: HashMap<Harness, PathBuf>,
    ) -> crate::EngineResult<Self> {
        Self::open_with_provider_budget(state_root, programs, None)
    }

    /// A host can bound measured provider spend for each request and all its descendants.
    /// Default installations impose no spending cap.
    pub fn open_with_provider_budget(
        state_root: impl AsRef<Path>,
        programs: HashMap<Harness, PathBuf>,
        provider_budget_usd: Option<f64>,
    ) -> crate::EngineResult<Self> {
        if provider_budget_usd.is_some_and(|n| !n.is_finite() || n < 0.0) {
            return Err(
                invalid("The request provider budget must be a nonnegative USD amount.").into(),
            );
        }
        let store = store::Store::open(state_root.as_ref())?;
        let guides = store.base.join("guides");
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&guides)?;
        let setup = include_str!("../resources/guides/set-up-connected-folder.md")
            .replace("{{preview_cli}}", amplefile_core::identity::CLI_COMMAND);
        let setup = setup.as_bytes();
        let guide = guides.join("set-up-connected-folder.md");
        if std::fs::read(&guide).ok().as_deref() != Some(setup) {
            store::atomic(&guide, setup)?;
        }
        let mut graph = requests::Graph::open(&store, provider_budget_usd)?;
        let jobs = jobs::Jobs::open(&store, &mut graph)?;
        let graph = Mutex::new(graph);
        let worktrees = worktrees::Worktrees::new(&store.base);
        #[cfg(target_os = "linux")]
        let release_helpers = amplefile_core::rpm_installation::running()
            .map(|bundle| installed::pin_release_helpers(&store.base, &bundle))
            .transpose()?;
        #[cfg(not(target_os = "linux"))]
        let release_helpers = None;
        Ok(Self {
            inner: Arc::new(Inner {
                activity: Default::default(),
                claude_login: Mutex::default(),
                catalog_stale: AtomicBool::new(false),
                image_key_io: Mutex::default(),
                image_keys: Mutex::default(),
                computer: amplefile_computer::ComputerControl::for_profile(&store.base),
                pi_extension: Default::default(),
                graph,
                parent_handle_salt: Uuid::new_v4(),
                jobs,
                worktrees,
                store,
                state: Mutex::default(),
                turn_writer: Mutex::default(),
                drained: Condvar::new(),
                catalog: Mutex::default(),
                update_checks: Default::default(),
                choice_writer: Mutex::new(()),
                chat_reasoning: Mutex::default(),
                automation_observer: Mutex::default(),
                programs,
                release_helpers,
            }),
        })
    }

    pub fn start(&self, request: TurnRequest) -> crate::EngineResult<TurnRecord> {
        self.start_with_identity(
            request,
            None,
            false,
            Admission::Root {
                picture: false,
                automation_title: None,
                surface: "main-window",
                parent: None,
            },
        )
    }

    pub fn start_worker(
        &self,
        request: TurnRequest,
        connected_folder_id: &str,
    ) -> crate::EngineResult<TurnRecord> {
        self.start_worker_from(request, connected_folder_id, "main-window", None)
    }

    fn start_with_identity(
        &self,
        request: TurnRequest,
        expected: Option<&str>,
        is_agent: bool,
        admission: Admission,
    ) -> crate::EngineResult<TurnRecord> {
        self.start_with_attachments(request, expected, is_agent, admission, &[], &[])
    }
    fn start_with_attachments(
        &self,
        mut request: TurnRequest,
        expected: Option<&str>,
        is_agent: bool,
        admission: Admission,
        inputs: &[String],
        addressed: &[String],
    ) -> crate::EngineResult<TurnRecord> {
        let attachment_base = request.cwd.clone();
        if is_agent {
            use std::os::unix::fs::DirBuilderExt;
            let directory = self.inner.store.base.join("management");
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(&directory)?;
            if directory.canonicalize()? != directory {
                return Err(invalid("The AmpleFile Agent state directory moved.").into());
            }
            request.cwd = directory;
        }
        if !amplefile_core::valid_chat_id(&request.chat_id)
            || request.prompt.trim().is_empty()
            || request.prompt.len() > limits::RESOLVED_MESSAGE_BYTES
        {
            return Err(invalid("A turn needs a Chat id and a message of up to 8 MiB.").into());
        }
        let writer = lock(&self.inner.turn_writer);
        // A retry can still learn what happened after the folder moves or the harness disappears.
        let previous = match self.get(request.id) {
            Ok(record) => Some(record),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        if let Some(previous) = previous {
            if previous.request.cwd != request.cwd {
                request.cwd = fs::canonicalize(&request.cwd).unwrap_or(request.cwd);
            }
            return if previous.request == request
                && previous.compaction == matches!(admission, Admission::Compact)
                && previous.is_agent == is_agent
                && previous.attachment_inputs == inputs
                && expected.is_none_or(|id| previous.connected_folder_id.as_deref() == Some(id))
            {
                Ok(previous)
            } else {
                Err(invalid("This request id already belongs to another turn.").into())
            };
        }
        if lock(&self.inner.state).shutting_down {
            return Err(crate::EngineError::failure("The Engine is shutting down."));
        }
        #[cfg(target_os = "linux")]
        amplefile_core::rpm_installation::require_current()?;
        let state = lock(&self.inner.state);
        if state
            .setups
            .get(&request.harness)
            .is_some_and(|op| op.active())
        {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::WouldBlock,
                "This AI agent app is being set up in Settings.",
            ));
        }
        drop(state);
        request.cwd = fs::canonicalize(&request.cwd)?;
        if !request.cwd.is_dir() {
            return Err(invalid("The Chat folder must be a directory.").into());
        }
        let state = lock(&self.inner.state);
        if let Some(active) = state.active.values().find(|a| {
            a.record.request.chat_id == request.chat_id && a.record.request.cwd == request.cwd
        }) {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::WouldBlock,
                ChatBusy(active.record.request.id),
            ));
        }
        if expected.is_some_and(|folder| {
            state
                .pending_handoffs
                .get(&(folder.to_owned(), request.chat_id.clone()))
                .is_some_and(|id| *id != request.id)
        }) {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::WouldBlock,
                "This Chat is receiving a handoff.",
            ));
        }
        drop(state);
        let binary = self.executable(request.harness).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} is unavailable.", request.harness.label()),
            )
        })?;
        let connected_folder = if is_agent {
            None
        } else {
            self.inner.store.connected_folder(&request.cwd)?
        };
        let connected_folder_id = connected_folder.as_ref().map(|folder| folder.id.clone());
        if expected.is_some() && expected != connected_folder_id.as_deref() {
            return Err(invalid("The Connected Folder registration has changed.").into());
        }
        if connected_folder_id.is_some() {
            match amplefile_core::chat_summary(&request.cwd, &request.chat_id) {
                Ok(chat) if chat.archived_at.is_some() => {
                    return Err(crate::EngineError::with_kind(
                        io::ErrorKind::WouldBlock,
                        "Restore this Chat before sending another message.",
                    ));
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        let session_id = self
            .inner
            .store
            .session(&request, connected_folder_id.as_deref())?;
        let scope = if is_agent {
            Some("amplefile-agent")
        } else {
            connected_folder_id.as_deref()
        };
        let thinking = self
            .session_reasoning(
                scope,
                &request.chat_id,
                request.harness,
                request.model.as_deref(),
            )
            .or(self.saved_models()?.selected_thinking(
                scope,
                &request.chat_id,
                request.harness,
                request.model.as_deref(),
            ));
        let attachments = attachments::classify(
            &self.inner.store.base,
            if is_agent {
                &attachment_base
            } else {
                &request.cwd
            },
            connected_folder_id.as_deref(),
            is_agent,
            inputs,
        )?;
        let compaction = matches!(admission, Admission::Compact);
        if compaction && session_id.is_none() {
            return Err(invalid("This harness has no saved session for this Chat.").into());
        }
        let (actor, parent_agent_task) = match &admission {
            Admission::Root {
                surface, parent, ..
            } => (
                match *surface {
                    "cli" => "cli",
                    "system" => "system",
                    "main-window" | "menu-bar" | "popover" => "renderer",
                    _ if parent.is_some() => "assistant",
                    _ => "renderer",
                },
                *parent,
            ),
            _ => ("system", None),
        };
        let addressed_connected_folder_ids = if addressed.is_empty() {
            Vec::new()
        } else {
            let registry = amplefile_core::Registry::load(&self.inner.store.base)?;
            addressed_workers::resolve(&registry, connected_folder_id.as_deref(), addressed)
                .into_iter()
                .map(|worker| worker.connected_folder_id)
                .collect()
        };
        let mut record = TurnRecord {
            addressed_connected_folder_ids,
            picture_child: matches!(admission, Admission::Root { picture: true, .. }),
            actor_kind: Some(actor.into()),
            parent_agent_task,
            user_message_persisted: false,
            delegated_follow_up: matches!(admission, Admission::Delivery(_)),
            file_changes: None,
            history_notices: Vec::new(),
            usage: None,
            context_usage: None,
            compaction,
            advertised_compaction: None,
            tools: vec![],
            native_children: vec![],
            native_question: None,
            can_steer: false,
            attachments,
            attachment_inputs: inputs.to_vec(),
            interaction: None,
            interaction_answers: Vec::new(),
            is_agent,
            request_id: None,
            thinking,
            request,
            connected_folder_id,
            session_id,
            status: TurnStatus::Running,
            reply: String::new(),
            reply_segments: Vec::new(),
            error: None,
            started_at_ms: now(),
            ended_at_ms: None,
        };
        lock(&self.inner.state).admitting = Some(TurnReservation {
            id: record.request.id,
            connected_folder_id: record.connected_folder_id.clone(),
        });
        let admitted = self.admit_turn(
            &mut record,
            &admission,
            connected_folder.map(|folder| folder.name),
        );
        let mut state = lock(&self.inner.state);
        state.admitting = None;
        self.inner.drained.notify_all();
        if !admitted? {
            return Ok(record);
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        state.active.insert(
            record.request.id,
            ActiveTurn {
                runtime_mode: if record.request.harness == Harness::ClaudeCode {
                    "default"
                } else {
                    "full-access"
                },
                harness_token: format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()),
                tool_calls: Default::default(),
                background: Default::default(),
                pending_pictures: Vec::new(),
                record: record.clone(),
                asking: false,
                steer: None,
                answer: None,
                cancelled: cancelled.clone(),
            },
        );
        state.publish_turn_count();
        state.turns.retain(|thread| !thread.is_finished());
        let engine = self.clone();
        let accepted = record.clone();
        let id = record.request.id;
        let automation_title = match admission {
            Admission::Root {
                automation_title, ..
            } => automation_title.map(str::to_owned),
            _ => None,
        };
        match self.spawn_work("amplefile-turn".into(), move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let history = engine.capture_turn_history(&accepted, false);
                let outcome = process::run(
                    &engine,
                    &accepted,
                    &binary,
                    &cancelled,
                    history.as_ref().map(|(_, checkpoint)| checkpoint),
                    automation_title.as_deref(),
                );
                engine.capture_turn_result_history(&accepted, history)?;
                outcome
            }))
            .unwrap_or_else(|_| {
                Err(crate::EngineError::failure(
                    "The harness adapter stopped unexpectedly.",
                ))
            });
            engine.finish(id, outcome);
        }) {
            Ok(thread) => state.turns.push(thread),
            Err(error) => {
                drop(state);
                drop(writer);
                self.finish(id, Err(error));
                return self.get(id);
            }
        }
        Ok(record)
    }

    fn admit_turn(
        &self,
        record: &mut TurnRecord,
        admission: &Admission<'_>,
        connected_folder_name: Option<String>,
    ) -> crate::EngineResult<bool> {
        if !record.compaction && (record.is_agent || record.connected_folder_id.is_some()) {
            record.request_id =
                Some(lock(&self.inner.graph).begin(record, admission, connected_folder_name)?);
        }
        self.inner.store.admit(record)?;
        if let Err(error) = self.inner.store.deliver(record, false) {
            record.status = TurnStatus::Failed;
            record.ended_at_ms = Some(now());
            record.error = Some(format!("The Chat message could not be saved: {error}"));
            self.inner.store.settle(record)?;
            lock(&self.inner.graph).settle(record)?;
            return Ok(false);
        }
        record.user_message_persisted =
            !record.compaction && (record.is_agent || record.connected_folder_id.is_some());
        self.inner.store.mark_running(record)?;
        Ok(true)
    }

    pub fn get(&self, id: Uuid) -> crate::EngineResult<TurnRecord> {
        let active = {
            // The request journal can name this turn before the turn file is
            // durable. Readers of that ID wait for its admission to finish.
            let state = lock(&self.inner.state);
            let state = self
                .inner
                .drained
                .wait_while(state, |state| {
                    state.admitting.as_ref().is_some_and(|turn| turn.id == id)
                })
                .recover_poison();
            state.active.get(&id).map(|turn| turn.record.clone())
        };
        match active {
            Some(record) => Ok(record),
            None => self.inner.store.get(id),
        }
    }

    /// An internal waiter for a host-owned queued message. The Condvar also
    /// wakes at shutdown, and a timed wait lets a detached host close promptly.
    pub fn wait_for_turn(
        &self,
        id: Uuid,
        timeout: std::time::Duration,
    ) -> crate::EngineResult<Option<TurnRecord>> {
        let state = lock(&self.inner.state);
        let (state, _) = self
            .inner
            .drained
            .wait_timeout_while(state, timeout, |s| {
                s.active.contains_key(&id) && !s.shutting_down
            })
            .recover_poison();
        if state.active.contains_key(&id) {
            return Ok(None);
        }
        drop(state);
        self.inner.store.get(id).map(Some)
    }

    pub fn observe_running_turn_count(&self, sender: std::sync::mpsc::Sender<Option<usize>>) {
        let mut state = lock(&self.inner.state);
        state.turn_count = Some(sender);
        state.publish_turn_count();
    }

    pub fn running_worker_chat(&self, scope: &str, chat: &str) -> Option<Uuid> {
        lock(&self.inner.state)
            .active
            .values()
            .find(|a| {
                a.record.connected_folder_id.as_deref() == Some(scope)
                    && a.record.request.chat_id == chat
            })
            .map(|a| a.record.request.id)
    }

    pub fn list(&self, chat_id: Option<&str>) -> crate::EngineResult<Vec<TurnRecord>> {
        let (ids, mut active) = {
            let state = lock(&self.inner.state);
            let mut ids = self.inner.store.turn_ids(chat_id);
            if let Some(turn) = &state.admitting {
                ids.retain(|id| *id != turn.id);
            }
            let active = ids
                .iter()
                .filter_map(|id| Some((*id, state.active.get(id)?.record.clone())))
                .collect::<HashMap<_, _>>();
            (ids, active)
        };
        let mut records = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(record) = active.remove(&id) {
                records.push(record);
            } else if let Some(record) = self.inner.store.for_listing(id)? {
                records.push(record);
            }
        }
        Ok(records)
    }

    /// Stop requests interruption; the record stays running until the harness drains.
    pub fn computer_controls(&self) -> &amplefile_computer::ComputerControl {
        &self.inner.computer
    }
    pub fn stop(&self, id: Uuid) -> crate::EngineResult<TurnRecord> {
        self.stop_tasks(id)?;
        self.get(id)
    }
    fn stop_tasks(&self, id: Uuid) -> crate::EngineResult<Vec<Uuid>> {
        let writer = lock(&self.inner.turn_writer);
        let tasks = lock(&self.inner.graph).stop(id)?;
        self.inner.jobs.cancel_tasks(&tasks, "request");
        let shutdown = self.revoke_turns(&mut lock(&self.inner.state), &tasks);
        drop(writer);
        for stop_helper in shutdown {
            stop_helper();
        }
        Ok(tasks)
    }

    fn revoke_turns(&self, state: &mut State, tasks: &[Uuid]) -> Vec<impl FnOnce() + 'static> {
        tasks
            .iter()
            .map(|task| {
                if let Some(active) = state.active.get_mut(task) {
                    active.asking = false;
                    active.cancelled.store(true, Ordering::Release);
                }
                self.inner.computer.revoke(&task.to_string())
            })
            .collect()
    }

    pub fn shutdown(&self) {
        self.stop_update_checks();
        let writer = lock(&self.inner.turn_writer);
        let mut state = lock(&self.inner.state);
        state.shutting_down = true;
        for cancel in state.auxiliary.iter().filter_map(std::sync::Weak::upgrade) {
            cancel.store(true, Ordering::Release);
        }
        for op in state.setups.values() {
            op.cancel();
        }
        self.inner.drained.notify_all();
        let tasks = state.active.keys().copied().collect::<Vec<_>>();
        let shutdown = self.revoke_turns(&mut state, &tasks);
        let turns = std::mem::take(&mut state.turns);
        drop(state);
        drop(writer);
        for stop_helper in shutdown {
            stop_helper();
        }
        self.inner.jobs.close();
        // A terminal turn can still be evaluating queued answers and parent
        // deliveries. Join it before releasing the profile for the next launch.
        for turn in turns {
            let _ = turn.join();
        }
        let state = lock(&self.inner.state);
        drop(
            self.inner
                .drained
                .wait_while(state, |s| {
                    !s.active.is_empty() || s.setups.values().any(|op| op.active())
                })
                .recover_poison(),
        );
        self.inner.pi_extension.clear();
    }

    fn update<F>(&self, id: Uuid, persist: bool, update: F) -> crate::EngineResult<()>
    where
        F: FnOnce(&mut TurnRecord),
    {
        let _writer = persist.then(|| lock(&self.inner.turn_writer));
        let mut state = lock(&self.inner.state);
        let active = state
            .active
            .get_mut(&id)
            .ok_or_else(|| io::Error::other("This turn is no longer running."))?;
        update(&mut active.record);
        if persist {
            let record = active.record.clone();
            drop(state);
            self.inner.store.save(&record)?;
        }
        Ok(())
    }

    fn finish(&self, id: Uuid, outcome: crate::EngineResult<()>) {
        let mut writer = lock(&self.inner.turn_writer);
        let mut state = lock(&self.inner.state);
        let Some(active) = state.active.get(&id) else {
            return;
        };
        let asking = active.asking;
        let mut record = active.record.clone();
        for activity in &active.pending_pictures {
            generated_image::push_activity(&mut record, activity.clone());
        }
        record.status = if asking {
            TurnStatus::Succeeded
        } else if active.cancelled.load(Ordering::Acquire) {
            TurnStatus::Stopped
        } else if outcome.is_ok() {
            TurnStatus::Succeeded
        } else {
            TurnStatus::Failed
        };
        record.error = if asking {
            None
        } else {
            outcome.err().map(|error| error.to_string())
        };
        let folder = record.connected_folder_id.clone();
        let chat = record.request.chat_id.clone();
        record.ended_at_ms = Some(now());
        record.clear_interactions();
        let mut stage = store::Settlement::default();
        let mut retry = false;
        let mut backoff = std::time::Duration::from_millis(200);
        loop {
            drop(state);
            let saved = self
                .inner
                .store
                .settle_remaining(&mut record, &mut stage)
                .and_then(|()| {
                    let mut graph = lock(&self.inner.graph);
                    if retry {
                        graph.recover_pending()?;
                    }
                    graph.settle(&record)
                });
            state = lock(&self.inner.state);
            let Err(error) = saved else { break };
            if state.shutting_down {
                eprintln!("Could not persist turn {id} before Quit: {error}");
                break;
            }
            // Keep this Chat busy and the original outcome alive. A caller
            // polling for a terminal result must never observe a false failure.
            let pending = &mut state
                .active
                .get_mut(&id)
                .expect("The reservation stays in active until this settlement loop ends")
                .record;
            pending.clear_interactions();
            pending.error = Some(format!("Retrying the turn result save: {error}"));
            drop(writer);
            (state, _) = self
                .inner
                .drained
                .wait_timeout_while(state, backoff, |s| !s.shutting_down)
                .recover_poison();
            drop(state);
            writer = lock(&self.inner.turn_writer);
            state = lock(&self.inner.state);
            backoff = (backoff * 2).min(std::time::Duration::from_secs(5));
            retry = true;
        }
        state.active.remove(&id);
        state.publish_turn_count();
        let follow = !state.shutting_down;
        self.inner.drained.notify_all();
        drop(state);
        drop(writer);
        self.inner.computer.close(&id.to_string());
        if follow {
            self.deliver_queued_answers(folder.as_deref(), &chat);
            self.follow(id);
            if !asking
                && record.status == TurnStatus::Succeeded
                && (record.is_agent || record.connected_folder_id.is_some())
            {
                // Metadata is best effort and independent of the persisted result.
                let _ = self.generate_chat_title(record);
            }
        }
    }
    fn launch_delivery(
        &self,
        id: Uuid,
        template: TurnRecord,
        batch: &requests::Delivery,
    ) -> crate::EngineResult<TurnRecord> {
        let request = TurnRequest {
            id,
            prompt: batch.text.clone(),
            ..template.request
        };
        let wake = self.start_with_identity(
            request,
            template.connected_folder_id.as_deref(),
            template.is_agent,
            Admission::Delivery(batch),
        )?;
        for job in &batch.jobs {
            let _ = self.inner.jobs.delivered(job, wake.request.id, "follow_up");
        }
        Ok(wake)
    }

    fn follow(&self, id: Uuid) {
        if !lock(&self.inner.state).shutting_down {
            let targets = lock(&self.inner.graph).delivery_targets(id);
            for target in targets {
                let delivery = lock(&self.inner.graph).delivery(&target, false);
                if let Ok(Some(batch)) = delivery
                    && let Ok(template) = self.get(batch.template)
                {
                    let _ = self.launch_delivery(Uuid::new_v4(), template, &batch);
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub use amplefile_computer::run_linux_helper;
#[cfg(target_os = "macos")]
pub use amplefile_computer::verify_mac_installation;

#[cfg(test)]
mod turn_listing_tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    fn record(cwd: &Path, chat: &str) -> serde_json::Result<TurnRecord> {
        serde_json::from_value(serde_json::json!({
            "request": {"id": Uuid::new_v4(), "chatId": chat, "cwd": cwd,
                "harness": "codex", "prompt": "Fixture"},
            "status": "running", "reply": "", "startedAtMs": now()
        }))
    }

    #[test]
    fn a_turn_status_read_finishes_while_its_update_is_waiting_to_write() -> io::Result<()> {
        let profile = tempfile::tempdir()?;
        let engine = Engine::open(profile.path())?;
        let record = record(profile.path(), "chat-active")?;
        let id = record.request.id;
        engine.inner.store.save(&record)?;
        lock(&engine.inner.state).active.insert(
            id,
            ActiveTurn {
                harness_token: String::new(),
                tool_calls: Default::default(),
                background: Default::default(),
                pending_pictures: Vec::new(),
                runtime_mode: "default",
                record,
                cancelled: Arc::new(AtomicBool::new(false)),
                asking: false,
                steer: None,
                answer: None,
            },
        );
        let (entered, writing) = mpsc::channel();
        *lock(&engine.inner.store.before_save) = Some(entered);
        std::thread::scope(|scope| -> io::Result<()> {
            let writer =
                scope.spawn(|| engine.update(id, true, |turn| turn.reply = "Live reply".into()));
            let resume = writing.recv_timeout(Duration::from_secs(5));
            drop(writing);
            let resume = resume.map_err(io::Error::other)?;
            let (status, reading) = mpsc::channel();
            let engine_ref = &engine;
            scope.spawn(move || {
                let _ = status.send(engine_ref.get(id));
            });
            let snapshot = reading.recv_timeout(Duration::from_secs(3));
            resume.send(()).map_err(io::Error::other)?;
            writer.join().expect("writer thread panicked")?;
            assert_eq!(snapshot.map_err(io::Error::other)??.reply, "Live reply");
            Ok(())
        })?;
        assert_eq!(engine.inner.store.get(id)?.reply, "Live reply");
        Ok(())
    }

    #[test]
    fn a_damaged_turn_does_not_hide_other_records_in_its_chat() -> io::Result<()> {
        let profile = tempfile::tempdir()?;
        let engine = Engine::open(profile.path())?;
        let healthy = record(profile.path(), "chat-same")?;
        let damaged = record(profile.path(), "chat-same")?;
        let other = record(profile.path(), "chat-other")?;
        for turn in [&healthy, &damaged, &other] {
            engine.inner.store.save(turn)?;
        }
        fs::write(
            turn_updates_dir(profile.path()).join(format!("{}.json", damaged.request.id)),
            b"{",
        )?;
        let listed = engine.list(Some("chat-same"))?;
        assert_eq!(
            listed
                .iter()
                .map(|turn| turn.request.id)
                .collect::<Vec<_>>(),
            [healthy.request.id]
        );
        assert_eq!(engine.list(None)?.len(), 2);
        drop(engine);
        let reopened = Engine::open(profile.path())?;
        assert_eq!(
            reopened.list(Some("chat-other"))?[0].request.id,
            other.request.id
        );
        assert_eq!(
            reopened.list(Some("chat-same"))?[0].request.id,
            healthy.request.id
        );
        Ok(())
    }
}
