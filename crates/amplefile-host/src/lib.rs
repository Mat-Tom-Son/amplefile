//! A window can disappear while its Worker runs. One private Engine process
//! per app profile owns turns; windows and the CLI only hold client handles.
mod agent_submission;
pub use agent_submission::{AgentDraft, AgentSendReply, AgentSubmission, agent_submission_path};
mod appearance;
mod chat_edit;
mod chat_queue;
mod cli_input;
mod client;
mod error;
pub use chat_queue::{ChatQueue, QueueEdit, QueueVersion, QueuedMessage, queue_event};
pub use client::{CliTransportTimeout, HostClient};
pub use error::{HostError, HostResult};
mod desktop_lifetime;
pub use desktop_lifetime::own_desktop_session;
mod conversation;
#[cfg(target_os = "linux")]
mod linux_tray;
#[cfg(target_os = "linux")]
mod termination;
#[cfg(target_os = "linux")]
pub use termination::watch_termination;
mod person_questions;
pub use appearance::AppearanceAct;
pub use chat_edit::{ChatEdit, desktop_chat_draft_path};
pub use person_questions::PersonQuestion;
mod endpoint;
mod folder_act;
pub use cli_input::{ActText, CliFile, InputPath};
pub use conversation::{ConversationAct, Selection};
mod history;
mod window;
mod window_undo;
pub use history::{HistoryAct, Page};
pub use window::WindowAction;
mod wire;
pub use folder_act::{FolderAct, FolderReference, folder_ref};
mod command_line;
pub use command_line::outside_agent_skill;
mod computer_control;
pub mod folder_setup;
mod pictures;
pub use computer_control::ComputerControlAction;
mod automation_proposals;
mod automation_settings;
mod ledger;
mod lineage;
mod login_environment;
mod management;
mod receipt_journal;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod release_handoff;
mod suggestions;
mod templates;
use ledger::{Admission, Ledger};
pub use management::ManagementAct;
pub use suggestions::FolderSuggestions;
pub use wire::{ReceiptError, Surface};

use amplefile_engine::{Engine, TurnRecord, TurnRequest, session_token_matches};
use endpoint::{Endpoint, private_directory, state_directory};
use std::{
    fs, io,
    os::unix::{
        fs::{DirBuilderExt, OpenOptionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
use wire::{Command, Request, Response};

pub fn normalize_cli_request_id(value: &str) -> Result<Uuid, &'static str> {
    let value = value.trim().to_ascii_lowercase();
    value
        .parse::<Uuid>()
        .ok()
        .filter(|id| {
            id.hyphenated().to_string() == value
                && matches!(value.as_bytes()[14], b'1'..=b'8')
                && matches!(value.as_bytes()[19], b'8' | b'9' | b'a' | b'b')
        })
        .ok_or("--request-id must be a UUID.")
}

pub fn normalize_receipt_target(value: &str) -> Result<String, &'static str> {
    let value = value.trim();
    if let Ok(id) = normalize_cli_request_id(value) {
        return Ok(id.to_string());
    }
    if value.len() <= 256
        && !value.chars().any(char::is_control)
        && let Some((prefix @ ("settings" | "work-ui"), suffix)) = value.split_once(':')
        && !suffix.is_empty()
    {
        return Ok(match normalize_cli_request_id(suffix) {
            Ok(id) => format!("{prefix}:{id}"),
            Err(_) => value.to_owned(),
        });
    }
    Err("Provide a UUID or a Settings or Work UI receipt id of up to 256 bytes.")
}

/// Resolve the same trimmed scope for local CLI reads and admitted CLI acts.
pub fn select_cli_folder<'a>(
    registry: &'a amplefile_core::Registry,
    selector: &str,
) -> crate::HostResult<&'a amplefile_core::ConnectedFolder> {
    use crate::error::HostProblem;
    use amplefile_core::FolderSelectionError;

    let selector = selector.trim();
    registry.select_folder(selector).map_err(|error| {
        let label = if selector.is_empty() {
            "(empty)"
        } else {
            selector
        }
        .to_owned();
        match error {
            FolderSelectionError::AmbiguousName => HostProblem::AmbiguousFolder(label),
            FolderSelectionError::Missing => HostProblem::MissingFolder {
                label,
                absolute: Path::new(selector).is_absolute(),
            },
        }
        .into()
    })
}

const IO_TIMEOUT: Duration = Duration::from_secs(15);

enum ChatAdmission {
    Send,
    FollowUp,
}

struct ChatStart<'a> {
    expected_folder: Option<&'a str>,
    surface: Surface,
    parent: Option<Uuid>,
    attachments: &'a [String],
    addressed_connected_folder_ids: &'a [String],
    admission: ChatAdmission,
}

struct Server {
    chat_queues: Mutex<chat_queue::Queues>,
    file_undo: Mutex<window_undo::Tokens>,
    window_requests: Mutex<window::WindowRequests>,
    file_operations: Mutex<std::collections::HashMap<Uuid, amplefile_core::FileOperation>>,
    suggestions: Mutex<suggestions::SuggestionsCache>,
    appearance_slots: Mutex<std::collections::HashMap<String, appearance::Slot>>,
    automations: amplefile_engine::Automations,
    scheduler: management::Scheduler,
    ledger: Mutex<Ledger>,
    work_fence: std::sync::RwLock<()>,
    index: amplefile_core::SmartSearchService,
    engine: Engine,
    root: PathBuf,
    cli_token: String,
    token: String,
    quitting: AtomicBool,
    desktop_detached: AtomicBool,
    desktop_background: Arc<desktop_lifetime::Background>,
    general: RequestLane,
    window: RequestLane,
}

struct RequestLane {
    endpoint: Endpoint,
    peers: Arc<wire::PeerSlots>,
    budget: wire::RequestBudget,
}

impl RequestLane {
    fn new(endpoint: Endpoint, budget: wire::RequestBudget) -> Self {
        Self {
            endpoint,
            peers: Arc::default(),
            budget,
        }
    }
}

impl Server {
    fn dispatch(self: &Arc<Self>, request: Request, window_only: bool) -> Response {
        let cli_session = !window_only
            && session_token_matches(&self.cli_token, &request.token)
            && request.command.available_to_cli();
        let harness_session = !window_only
            && matches!(&request.command,
                Command::HarnessTool { task, .. } if self.engine.authorize_harness_token(*task, &request.token)
            );
        if request.version != wire::VERSION
            || !(session_token_matches(&self.token, &request.token)
                || cli_session
                || harness_session)
        {
            return Response::from_result::<()>(Err(crate::HostError::with_kind(
                io::ErrorKind::PermissionDenied,
                "Invalid Engine session",
            )));
        }
        let expires = if cli_session {
            match wire::cli_admission_deadline(request.created_at_ms) {
                Ok(deadline) => Some(deadline),
                Err(error) => return Response::from_result::<()>(Err(error)),
            }
        } else {
            None
        };
        let admission = |surface| Admission { surface, expires };
        if self.quitting.load(Ordering::Acquire) {
            return Response::from_result::<()>(Err(crate::HostError::failure(
                "AmpleFile Engine is quitting",
            )));
        }
        let _work = match self.engine.begin_work() {
            Ok(work) => work,
            Err(error) => return Response::from_result::<()>(Err(error.into())),
        };
        match request.command {
            Command::FileOperationStatus { operation } => Response::from_result(
                self.file_operations
                    .lock()
                    .map(|ops| ops.get(&operation).map(|op| op.status()))
                    .map_err(|_| io::Error::other("File operations unavailable"))
                    .map_err(crate::HostError::from),
            ),
            Command::WindowAction { id, action } => {
                Response::from_result(self.dispatch_window_action(id, action))
            }
            Command::SubmitAgentDraft { id } => self.submit_agent_draft(id),
            Command::StartAgent {
                request,
                surface,
                attachments,
                addressed_connected_folder_ids,
            } => self.perform(request.id, "agent.send", surface, || {
                let _fence = self
                    .work_fence
                    .read()
                    .map_err(|_| io::Error::other("Chat reservation unavailable"))?;
                self.engine
                    .start_agent_message(
                        request,
                        surface.label(),
                        None,
                        &attachments,
                        &addressed_connected_folder_ids,
                    )
                    .map_err(Into::into)
            }),
            Command::AnswerInteraction {
                turn,
                interaction,
                answers,
            } => Response::from_result(
                self.engine
                    .answer_interaction(turn, &interaction, answers)
                    .map_err(Into::into),
            ),
            Command::ChildChats { folders } => {
                Response::from_result(self.engine.child_chats(&folders).map_err(Into::into))
            }
            Command::ListAgent => Response::from_result(
                self.engine
                    .list(None)
                    .map(|all| all.into_iter().filter(|r| r.is_agent).collect::<Vec<_>>())
                    .map_err(Into::into),
            ),
            Command::Conversation {
                id,
                selector,
                mut act,
                surface,
                reader,
                parent,
            } => {
                let name = act.name(selector.is_none());
                if act.has_text_file()
                    && let Err(response) =
                        ledger::preflight(&self.ledger, id, name, surface, || {
                            act.resolve_text_files().map_err(Into::into)
                        })
                {
                    return response;
                }
                self.perform_attributed(
                    id,
                    name,
                    admission(surface),
                    parent.as_deref().or(reader.as_deref()),
                    |task| {
                        match &mut act {
                            ConversationAct::Send { parent, .. } if task.is_some() => {
                                *parent = task
                            }
                            ConversationAct::Copy { agent_parent, .. } if task.is_some() => {
                                *agent_parent = task
                            }
                            _ => {}
                        }
                        let reg = amplefile_core::Registry::load(&self.root)?;
                        let folder = selector
                            .as_deref()
                            .map(|s| match surface {
                                Surface::Cli => select_cli_folder(&reg, s),
                                _ => reg.select(s).map_err(Into::into),
                            })
                            .transpose()?;
                        if let Some(folder) = folder {
                            let _ = amplefile_core::Registry::repair_identity(&self.root, folder);
                        }
                        let read = match &act {
                            ConversationAct::Status(Selection::Task(_)) => Some(false),
                            ConversationAct::Result {
                                selection: Selection::Task(_),
                                ..
                            } => Some(true),
                            _ => None,
                        };
                        let data = self.conversation(id, folder, act, surface)?;
                        // A wait follows the original task through handoffs and
                        // answers. Acknowledge exactly the turn returned to this
                        // reader, even if the request advances again meanwhile.
                        if let (Some(reader), Some(result)) = (task, read)
                            && let Some(child) = data["task"]["taskId"].as_str()
                        {
                            self.engine
                                .note_child_read(&reader.to_string(), child, result)?;
                        }
                        Ok(data)
                    },
                )
            }
            Command::HarnessTool {
                id,
                task,
                name,
                arguments,
            } => {
                if name.is_empty()
                    || name.len() > 96
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                {
                    return Response::from_result::<()>(Err(crate::HostError::with_kind(
                        io::ErrorKind::InvalidInput,
                        "Unknown harness tool.",
                    )));
                }
                let execute = |tool: &str, args: &serde_json::Value| {
                    self.perform_for(
                        id,
                        &format!("harness.{tool}"),
                        Surface::System,
                        Some(task),
                        || {
                            self.engine
                                .harness_tool(task, id, tool.to_owned(), args.clone())
                                .map_err(Into::into)
                        },
                    )
                };
                if harness_session {
                    Response::from_result(
                        self.engine
                            .execute_harness_tool(task, id, &name, arguments, |tool, args| {
                                execute(tool, args)
                                    .into_result()
                                    .map_err(std::io::Error::from)
                            })
                            .map_err(Into::into),
                    )
                } else {
                    execute(&name, &arguments)
                }
            }
            Command::Management {
                id,
                surface,
                act,
                parent,
            } => self.perform_attributed(
                id,
                act.name(),
                admission(surface),
                parent.as_deref(),
                |_| self.management(id, surface, act).map_err(Into::into),
            ),
            Command::Requests { id, cwd, target } => self.perform(
                id,
                if target.is_some() {
                    "requests.show"
                } else {
                    "requests.list"
                },
                admission(Surface::Cli),
                || {
                    self.request_read(&cwd, target.as_deref())
                        .map_err(Into::into)
                },
            ),
            Command::HarnessUpdates { refresh } => {
                Response::from_result(Ok(self.engine.harness_updates(refresh)))
            }
            Command::TerminalSetupCommand { harness, action } => Response::from_result(
                self.engine
                    .terminal_setup_command(harness, action)
                    .map_err(Into::into),
            ),
            Command::HarnessSetupStates => {
                Response::from_result(Ok(amplefile_engine::Harness::ALL
                    .into_iter()
                    .filter_map(|h| self.engine.setup_state(h).map(|s| (h, s)))
                    .collect::<Vec<_>>()))
            }
            Command::HarnessSetup { harness, request } => {
                Response::from_result(self.engine.setup(harness, request).map_err(Into::into))
            }
            Command::Catalog { refresh } => {
                Response::from_result(Ok(self.engine.model_catalog(refresh)))
            }
            Command::ComputerControl { id, action } => match action {
                ComputerControlAction::RequestPermissions => self.perform(
                    id,
                    "computer-control.request-permissions",
                    Surface::MainWindow,
                    || self.computer_control(action).map_err(Into::into),
                ),
                ComputerControlAction::StartSharing => self.perform(
                    id,
                    "computer-control.start-sharing",
                    Surface::MainWindow,
                    || self.computer_control(action).map_err(Into::into),
                ),
                ComputerControlAction::StopSharing => self.perform(
                    id,
                    "computer-control.stop-sharing",
                    Surface::MainWindow,
                    || self.computer_control(action).map_err(Into::into),
                ),
                ComputerControlAction::TakeOver { task } => self.perform_for(
                    id,
                    "computer-control.take-over",
                    Surface::MainWindow,
                    Some(task),
                    || self.computer_control(action).map_err(Into::into),
                ),
                _ => Response::from_result(self.computer_control(action)),
            },
            Command::AutomationSettings {
                selected,
                folder,
                proposals,
            } => Response::from_result(self.automation_settings(
                selected.as_deref(),
                folder.as_deref(),
                proposals,
            )),
            Command::SmartSearchActivity { folders } => {
                Response::from_result(Ok(self.index.activity(folders)))
            }
            Command::ContinuationSettings => {
                Response::from_result(self.engine.continuation_settings().map_err(Into::into))
            }
            Command::ImageSettings => {
                Response::from_result(self.engine.image_settings().map_err(Into::into))
            }
            Command::SetImageProviderKey { provider, key } => Response::from_result(
                self.engine
                    .set_image_provider_key(&provider, key.as_deref())
                    .map_err(Into::into),
            ),
            Command::ChangeImageProviderKey {
                provider,
                key,
                revision,
            } => Response::from_result(
                self.engine
                    .change_image_provider_key(&provider, key.as_deref(), Some(&revision))
                    .map_err(Into::into),
            ),
            Command::SetImageModel { model } => {
                Response::from_result(self.engine.set_image_model(model).map_err(Into::into))
            }
            Command::AddGeneratedImage {
                id,
                folder,
                picture,
            } => self.perform(id, "files.add-generated-image", Surface::MainWindow, || {
                let _guard = self
                    .work_fence
                    .read()
                    .map_err(|_| io::Error::other("Connected Folder reservation unavailable"))?;
                let registry = amplefile_core::Registry::load(&self.root)?;
                let placed = amplefile_engine::add_generated_image(
                    &self.root,
                    registry.select(&folder)?,
                    &picture,
                )?;
                Ok(serde_json::json!({"receiptId":id,"result":placed}))
            }),
            Command::GeneratedImagePlacement { folder, picture } => Response::from_result(
                (|| {
                    let registry = amplefile_core::Registry::load(&self.root)?;
                    amplefile_engine::generated_image_placement(
                        &self.root,
                        registry.select(&folder)?,
                        &picture,
                    )
                })()
                .map_err(Into::into),
            ),
            Command::WorkerChatActivity => {
                Response::from_result(Ok(self.engine.worker_chat_activity()))
            }
            Command::ChatWork { folder, chat } => {
                Response::from_result(self.chat_work(&folder, &chat))
            }
            Command::ContinueChatWork {
                id,
                folder,
                chat,
                request,
            } => {
                let surface = if folder == "amplefile-agent" {
                    Surface::Popover
                } else {
                    Surface::MainWindow
                };
                self.perform(id, "chat.continue", surface, || {
                    let _reservation = self
                        .work_fence
                        .read()
                        .map_err(|_| io::Error::other("Active work reservation unavailable."))?;
                    self.engine
                        .continue_chat_work(id, &folder, &chat, &request)
                        .map_err(Into::into)
                })
            }
            Command::ReadChatQueue { folder, chat } => self.read_queue(folder, chat),
            Command::EditChatQueue {
                folder,
                chat,
                expected,
                draft,
            } => Response::from_result(self.edit_queue(folder, chat, expected, draft)),
            Command::PersonQuestions { folder, chat } => Response::from_result(Ok(self
                .engine
                .open_person_questions(folder.as_deref(), &chat))),
            Command::ModelPreferences => {
                Response::from_result(self.engine.saved_models().map_err(Into::into))
            }
            Command::SavedModel { scope, chat } => Response::from_result(
                self.engine
                    .saved_model(scope.as_deref(), chat.as_deref())
                    .map_err(Into::into),
            ),
            Command::ResolveModel { scope, chat } => Response::from_result(
                self.engine
                    .resolve_model(scope.as_deref(), chat.as_deref())
                    .map_err(Into::into),
            ),
            Command::ChooseModel {
                id,
                surface,
                scope,
                chat,
                choice,
            } => self.perform(id, "connected-folders.worker.model", surface, || {
                self.engine
                    .choose_model(scope.as_deref(), chat.as_deref(), choice)
                    .map_err(Into::into)
            }),
            Command::CompactChat {
                id,
                scope,
                chat,
                instructions,
            } => self.perform(id, "chat.compact", Surface::MainWindow, || {
                let _read = self.work_fence.read().map_err(|_| {
                    io::Error::other(crate::error::HostProblem::WorkReservationUnavailable)
                })?;
                self.engine
                    .compact(id, scope.as_deref(), &chat, instructions.as_deref())
                    .map_err(Into::into)
            }),
            Command::SetModelReasoning {
                id,
                scope,
                chat,
                expected,
                level,
            } => self.perform(
                id,
                "connected-folders.worker.reasoning",
                Surface::MainWindow,
                || {
                    self.engine
                        .set_reasoning(&scope, chat.as_deref(), Some(&expected), &level)
                        .map(|_| ())
                        .map_err(Into::into)
                },
            ),
            Command::ActiveTasks { folder_id } => {
                Response::from_result(self.active_tasks(&folder_id))
            }
            Command::FolderAct {
                id,
                selector,
                act,
                surface,
                parent,
            } => self.perform_attributed(
                id,
                act.name(),
                admission(surface),
                parent.as_deref(),
                |task| {
                    self.folder_act(id, selector, act, task, surface)
                        .map_err(Into::into)
                },
            ),
            Command::EngineOperation {
                id,
                selector,
                op,
                parent,
            } => self.perform_attributed(
                id,
                op.name(),
                admission(Surface::Cli),
                parent.as_deref(),
                |_| {
                    self.engine_operation(id, selector.as_deref(), op)
                        .map_err(Into::into)
                },
            ),
            Command::FolderSuggestions {
                folder,
                path,
                dismissed,
            } => Response::from_result(self.begin_suggestions(folder, path, dismissed)),
            Command::PollFolderSuggestions { reader, leave } => {
                Response::from_result(self.poll_suggestions(reader, leave))
            }
            Command::Ping => Response::from_result(Ok(request
                .report_build
                .then(wire::Build::current)
                .flatten())),
            Command::DesktopBackgrounded { backgrounded } => {
                self.desktop_background.set(backgrounded);
                Response::from_result(Ok(()))
            }
            Command::Get { id } => Response::from_result(self.engine.get(id).map_err(Into::into)),
            Command::List { chat_id } => {
                Response::from_result(self.engine.list(chat_id.as_deref()).map_err(Into::into))
            }
            Command::Stop {
                id,
                receipt_id,
                surface,
            } => self.perform(receipt_id, "chat.abort", surface, || {
                self.engine.stop(id).map_err(Into::into)
            }),
            Command::Start {
                request,
                surface,
                expected,
                attachments,
                addressed_connected_folder_ids,
            } => self.perform(request.id, "chat.send", surface, || {
                self.start(
                    request,
                    ChatStart {
                        expected_folder: expected.as_deref(),
                        surface,
                        parent: None,
                        attachments: &attachments,
                        addressed_connected_folder_ids: &addressed_connected_folder_ids,
                        admission: ChatAdmission::Send,
                    },
                )
                .map_err(Into::into)
            }),
            Command::Register {
                id,
                folder,
                surface,
                parent,
                container,
            } => self.perform_attributed(
                id,
                "connected-folders.register",
                admission(surface),
                parent.as_deref(),
                |_| {
                    let _fence = self.work_fence.write().map_err(|_| {
                        io::Error::other(crate::error::HostProblem::WorkReservationUnavailable)
                    })?;
                    let (folder, new_identity) = if let Some(container) = container {
                        amplefile_core::Registry::connect_nested_with_identity(
                            &self.root, &container, &folder,
                        )?
                    } else {
                        amplefile_core::Registry::connect_with_identity(&self.root, &folder)?
                    };
                    let _ = self.automations.note_folder_registered(&folder.id);
                    if new_identity && matches!(surface, Surface::MainWindow) {
                        folder_setup::offer(&self.root, &folder.id)?;
                    }
                    Ok(folder_ref(&folder))
                },
            ),
            Command::Receipt { id, target } => {
                self.perform(id, "receipts.show", admission(Surface::Cli), || {
                    let target = normalize_receipt_target(&target)
                        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
                    Ok(self
                        .ledger
                        .lock()
                        .map_err(|_| io::Error::other("Receipt journal unavailable"))?
                        .lookup(&target))
                })
            }
            #[cfg(target_os = "macos")]
            Command::RestartRuns => Response::from_result(Ok(self.automations.restart_runs())),
            #[cfg(target_os = "macos")]
            Command::ShutdownForUpdate { turns, runs } => {
                let accepted = self.automations.begin_update_shutdown(&turns, &runs);
                if accepted {
                    self.request_quit();
                }
                Response::from_result(Ok(accepted))
            }
            Command::Shutdown => {
                self.request_quit();
                Response::from_result(Ok(()))
            }
        }
    }
    fn active_tasks(&self, selector: &str) -> crate::HostResult<Vec<serde_json::Value>> {
        let registry = amplefile_core::Registry::load(&self.root)?;
        let folder = registry.select(selector)?;
        let mut tasks = Vec::new();
        for task in self.engine.list(None)? {
            if task.connected_folder_id.as_ref() == Some(&folder.id) && !task.status.is_terminal() {
                tasks.push(serde_json::json!({
                    "id": task.request.id,
                    "label": if task.compaction {"Chat compaction"} else {"Worker turn"},
                    "status": "running",
                    "connectedFolderId": folder.id,
                    "updatedAt": conversation::timestamp(task.started_at_ms)
                }));
            }
        }
        Ok(tasks)
    }

    fn engine_operation(
        &self,
        id: Uuid,
        selector: Option<&str>,
        op: amplefile_engine::EngineOperation,
    ) -> crate::HostResult<serde_json::Value> {
        let registry = amplefile_core::Registry::load(&self.root)?;
        let owner = selector
            .map(|s| select_cli_folder(&registry, s))
            .transpose()?
            .map(|f| f.id.as_str());
        let Some(removed) = self.engine.removed_folder(owner, &op)? else {
            return self.engine.operate(id, owner, op).map_err(Into::into);
        };
        let folder = registry.select(&removed)?;
        self.remove_connected_folder_when_settled(folder, || {
            self.engine.operate(id, owner, op).map_err(Into::into)
        })
    }

    fn perform<T: serde::Serialize>(
        &self,
        id: Uuid,
        name: &str,
        admission: impl Into<Admission>,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> Response {
        self.perform_for(id, name, admission, None, effect)
    }
    fn perform_for<T: serde::Serialize>(
        &self,
        id: Uuid,
        name: &str,
        admission: impl Into<Admission>,
        parent: Option<Uuid>,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> Response {
        ledger::perform(
            &self.ledger,
            id,
            name,
            admission.into(),
            parent.map(|id| id.to_string()).as_deref(),
            |_| true,
            |_| effect(),
        )
    }
    fn start(
        &self,
        mut request: TurnRequest,
        start: ChatStart<'_>,
    ) -> crate::HostResult<TurnRecord> {
        let ChatStart {
            expected_folder,
            surface,
            parent,
            attachments,
            addressed_connected_folder_ids,
            admission,
        } = start;
        let _admission = self
            .work_fence
            .read()
            .map_err(|_| io::Error::other(crate::error::HostProblem::WorkReservationUnavailable))?;
        let path = request.cwd.canonicalize()?;
        let reg = amplefile_core::Registry::load(&self.root)?;
        let folder = reg.root_at(&path).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Connect this folder before starting a Worker Chat",
            )
        })?;
        if expected_folder.is_some_and(|id| id != folder.id) {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::PermissionDenied,
                "The selected Connected Folder has changed.",
            ));
        }
        amplefile_core::Registry::repair_identity(&self.root, folder)?;
        let identity = amplefile_core::read_identity(&path)?;
        if identity.map(|manifest| manifest.id) != Some(folder.id.clone()) {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::InvalidData,
                "The Connected Folder identity has changed",
            ));
        }
        if matches!(admission, ChatAdmission::FollowUp) {
            // Chat deletion takes this same reservation exclusively. A queued
            // continuation can only enter the existing Chat it was written in.
            amplefile_core::chat_summary(&path, &request.chat_id)?;
        }
        request.cwd = path;
        self.engine
            .start_worker_message(
                request,
                &folder.id,
                surface.label(),
                parent,
                attachments,
                addressed_connected_folder_ids,
            )
            .map_err(Into::into)
    }
    fn handle(
        self: &Arc<Self>,
        stream: UnixStream,
        deadline: Instant,
        window_only: bool,
    ) -> crate::HostResult<()> {
        let lane = if window_only {
            &self.window
        } else {
            &self.general
        };
        let reply = match wire::read_request(&stream, &lane.budget, deadline) {
            Ok((request, _reservation)) => self.dispatch(request, window_only),
            Err(e) => Response::from_result::<()>(Err(e)),
        };
        // On Darwin the client may already have closed its reply socket.
        // A complete, authenticated Agent handoff still needs dispatch.
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        wire::write_response(stream, &reply)
    }

    fn request_quit(&self) {
        if !self.quitting.swap(true, Ordering::AcqRel) {
            // A peer can be waiting on a vendor version check. Signal it
            // before waiting for the peers that must drain before shutdown.
            self.engine.stop_update_checks();
            self.desktop_background.set(false);
            for lane in [&self.general, &self.window] {
                lane.peers.wake();
                let _ = lane.endpoint.connect();
            }
        }
    }

    fn accept_peers(
        self: &Arc<Self>,
        listener: UnixListener,
        window_only: bool,
    ) -> crate::HostResult<()> {
        let (lane, capacity) = if window_only {
            (&self.window, 4)
        } else {
            (&self.general, 32)
        };
        while lane.peers.wait_for_capacity(capacity, &self.quitting) {
            match listener.accept() {
                Ok((stream, _)) => {
                    if self.quitting.load(Ordering::Acquire) {
                        break;
                    }
                    let deadline = Instant::now() + IO_TIMEOUT;
                    let slot = lane.peers.take();
                    let server = Arc::clone(self);
                    thread::Builder::new().spawn(move || {
                        let _slot = slot;
                        let _ = server.handle(stream, deadline, window_only);
                    })?;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
}

fn publish_token(directory: &Path, name: &str) -> crate::HostResult<String> {
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    amplefile_core::write_atomic(&directory.join(name), token.as_bytes())?;
    Ok(token)
}
pub fn serve(root: &Path) -> crate::HostResult<()> {
    serve_with_owner(root, None, false)
}

/// Entry point for the separate Engine process. Library-owned test hosts
/// retain the caller's signal disposition.
pub fn serve_process(root: &Path, desktop: bool) -> crate::HostResult<()> {
    let lease = desktop
        .then(|| desktop_lifetime::monitor_lock(root))
        .transpose()?;
    serve_with_owner(root, lease, true)
}

fn serve_with_owner(
    root: &Path,
    desktop_lease: Option<Arc<fs::File>>,
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))] watch_signals: bool,
) -> crate::HostResult<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root)?;
    let state = state_directory(root)?;
    private_directory(&state)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(state.join("owner.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(()),
        Err(fs::TryLockError::Error(e)) => return Err(e.into()),
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let release_lock = (amplefile_core::identity::RELEASED_LINUX
        || amplefile_core::identity::MAC_PACKAGED)
        .then(|| release_handoff::ProfileLock::acquire(root))
        .transpose()?;
    let (endpoint, listener) = Endpoint::listen(&state)?;
    let window_endpoint = endpoint.window();
    let window_listener = window_endpoint.bind()?;
    endpoint.publish(&state)?;
    amplefile_core::recover_folder_edits(root)?;
    amplefile_core::recover_archive_work(root)?;
    #[cfg(target_os = "macos")]
    if let Err(error) = amplefile_core::recover_interrupted_copies(root) {
        eprintln!("Could not inspect interrupted copies: {error}");
    }
    for item in amplefile_core::recover_pending_transfers(root)? {
        if item.status == "held" {
            eprintln!(
                "Transfer {} needs recovery: {}",
                item.receipt,
                item.error
                    .as_deref()
                    .unwrap_or("source or destination changed")
            );
        }
    }
    let engine = Engine::open(root)?;
    if let Err(error) = agent_submission::recover(root, &engine) {
        eprintln!("Could not reconcile the AmpleFile Agent draft: {error}");
    }
    #[cfg(target_os = "linux")]
    let _status_item = linux_tray::start(root, &engine);
    #[cfg(target_os = "linux")]
    let index = amplefile_core::SmartSearchService::start_with_power(
        root,
        amplefile_platform::linux_power::pause_background_indexing,
    )?;
    #[cfg(not(target_os = "linux"))]
    let index = amplefile_core::SmartSearchService::start(root)?;
    let automations = amplefile_engine::Automations::open(root, engine.clone())?;
    let cli_dir = root.join("cli");
    private_directory(&cli_dir)?;
    let receipts = cli_dir.join("receipts");
    private_directory(&receipts)?;
    let mut ledger = Ledger::open(&receipts)?;
    ledger.import_prior(&state)?;
    let token = publish_token(&state, "session")?;
    let cli_token = publish_token(&state, "cli-session")?;
    let server = Arc::new(Server {
        chat_queues: Default::default(),
        file_operations: Default::default(),
        file_undo: Default::default(),
        window_requests: Default::default(),
        suggestions: Default::default(),
        appearance_slots: Default::default(),
        automations,
        scheduler: management::Scheduler::default(),
        ledger: Mutex::new(ledger),
        cli_token,
        work_fence: std::sync::RwLock::default(),
        index,
        engine,
        root: root.canonicalize()?,
        token,
        quitting: AtomicBool::new(false),
        desktop_detached: AtomicBool::new(false),
        desktop_background: Default::default(),
        general: RequestLane::new(endpoint, wire::RequestBudget::default()),
        window: RequestLane::new(window_endpoint, wire::RequestBudget::window()),
    });
    server.queue_changed();
    #[cfg(target_os = "linux")]
    if watch_signals {
        let owner = Arc::downgrade(&server);
        watch_termination(move || {
            if let Some(server) = owner.upgrade() {
                server.request_quit();
            }
        })?;
    }
    #[cfg(target_os = "linux")]
    let power_watch = {
        let owner = Arc::downgrade(&server);
        server
            .automations
            .power_watch(move || {
                if let Some(owner) = owner.upgrade() {
                    owner.scheduler.wake();
                }
            })
            .ok()
    };
    let owner = Arc::clone(&server);
    let scheduler = thread::Builder::new()
        .name("amplefile-automations".into())
        .spawn(move || owner.scheduler.run(&owner))?;
    let owner = Arc::clone(&server);
    let retention = thread::Builder::new()
        .name("amplefile-retention".into())
        .spawn(move || owner.scheduler.run_retention(&owner))?;
    if let Some(lease) = desktop_lease.clone() {
        let owner = Arc::downgrade(&server);
        thread::Builder::new()
            .name("amplefile-desktop-lifetime".into())
            .spawn(move || {
                if let Err(error) = desktop_lifetime::watch(owner, &lease) {
                    eprintln!("Could not observe the desktop session: {error}");
                }
            })?;
    }
    // Each listener has its own handler and frame budget, so general clients
    // can wait in their backlog without also queueing desktop actions.
    let owner = Arc::clone(&server);
    let window = thread::Builder::new()
        .name("amplefile-window-requests".into())
        .spawn(move || {
            let result = owner.accept_peers(window_listener, true);
            owner.request_quit();
            result
        })?;
    let accepted = server.accept_peers(listener, false);
    server.request_quit();
    let window = window.join().unwrap_or_else(|_| {
        Err(crate::HostError::failure(
            "The Engine window listener stopped unexpectedly.",
        ))
    });
    server.general.peers.wait_until_idle();
    server.window.peers.wait_until_idle();
    server.scheduler.wake();
    let _ = scheduler.join();
    let _ = retention.join();
    #[cfg(target_os = "linux")]
    drop(power_watch);
    server.index.shutdown();
    server.automations.shutdown();
    server.engine.shutdown();
    let _ = fs::remove_file(state.join("cli-session"));
    let _ = fs::remove_file(state.join("session"));
    server.window.endpoint.remove_socket();
    server.general.endpoint.remove(&state);
    drop(server);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    drop(release_lock);
    drop(lock);
    drop(desktop_lease);
    accepted.and(window)
}
