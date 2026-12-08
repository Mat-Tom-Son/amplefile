//! Installed shell entry point for AmpleFile's read and act lanes.
mod conversation;
mod engine_operations;
mod management;
mod output;
mod wait;
use amplefile_core::{ConnectedFolder, Registry};
use amplefile_engine::Harness;
use amplefile_host::{FolderAct, HostClient, Surface};
use clap::{Args, CommandFactory, Parser, Subcommand};
use conversation::Chat;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use uuid::Uuid;

#[derive(Parser)]
#[command(
    name = "amplefile-native",
    bin_name = "amplefile-native",
    disable_help_subcommand = true,
    about = "Work with files, Connected Folders, and Worker Chats in AmpleFile."
)]
struct Cli {
    /// Print the versioned JSON response.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    #[command(subcommand)]
    Jobs(engine_operations::Jobs),
    #[command(subcommand)]
    Worktrees(engine_operations::Worktrees),
    /// Show help for the command or its optional topic.
    Help {
        topic: Vec<String>,
    },
    /// Print the Skill for shell-capable AI coding harnesses.
    Skill,
    Version,
    #[command(subcommand)]
    Automations(management::Automations),
    #[command(subcommand)]
    RecentlyDeleted(management::RecentlyDeleted),
    Search {
        #[arg(
            long,
            required_unless_present = "everywhere",
            conflicts_with = "everywhere"
        )]
        connected_folder: Option<String>,
        #[command(flatten)]
        receipt: ReceiptId,
        #[arg(long)]
        ranked: bool,
        #[arg(long,requires="ranked",conflicts_with_all=["path","cursor"])]
        everywhere: bool,
        #[arg(long)]
        query: String,
        #[arg(long)]
        path: Option<PathBuf>,
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long = "scope", default_value = "all", value_parser = ["all", "files", "chats"])]
        scope_kind: String,
    },
    #[command(subcommand)]
    History(History),
    #[command(subcommand)]
    Files(Files),
    /// Show the Connected Folder that owns the current working directory.
    Context(OptionalScope),
    #[command(subcommand)]
    ConnectedFolders(ConnectedFolders),
    #[command(subcommand)]
    Tasks(Tasks),
    #[command(subcommand)]
    Chats(Chats),
    #[command(subcommand)]
    Chat(Chat),
    #[command(subcommand)]
    Agent(conversation::Agent),
    #[command(subcommand)]
    Requests(Requests),
    #[command(subcommand)]
    Receipts(Receipts),
    /// Ask a local AI coding harness about its connection.
    #[command(subcommand)]
    Harness(HarnessAction),
}
#[derive(Args)]
struct OptionalScope {
    #[arg(long)]
    connected_folder: Option<String>,
}
#[derive(Args)]
struct ReceiptId {
    #[arg(long, value_parser = request_id)]
    request_id: Option<Uuid>,
}
impl ReceiptId {
    fn get(self) -> Uuid {
        self.request_id.unwrap_or_else(Uuid::new_v4)
    }
}
#[derive(Args)]
struct Scoped {
    #[arg(long)]
    parent_task: Option<String>,
    #[arg(long)]
    connected_folder: String,
    #[command(flatten)]
    receipt: ReceiptId,
}
#[derive(Subcommand)]
enum ConnectedFolders {
    #[command(subcommand)]
    Appearance(Appearance),
    Create {
        #[arg(long)]
        parent_task: Option<String>,
        #[arg(long)]
        name: String,
        #[command(flatten)]
        receipt: ReceiptId,
    },
    Rename {
        #[command(flatten)]
        scope: Scoped,
        #[arg(long)]
        name: String,
    },
    Unregister(Scoped),
    Delete(Scoped),
    #[command(subcommand)]
    Role(Role),
    #[command(subcommand)]
    Worker(Worker),
    List(OptionalScope),
    Register {
        #[arg(long)]
        parent_task: Option<String>,
        #[arg(long)]
        path: PathBuf,
        #[command(flatten)]
        receipt: ReceiptId,
    },
}
#[derive(Subcommand)]
enum Appearance {
    Apply {
        #[command(flatten)]
        scope: Scoped,
        #[arg(long,conflicts_with_all=["color","icon","banner_image"])]
        proposal: Option<PathBuf>,
        #[arg(long)]
        color: Option<String>,
        #[arg(long)]
        icon: Option<String>,
        #[arg(long)]
        banner_image: Option<PathBuf>,
    },
    Reset(Scoped),
    Undo(Scoped),
}
#[derive(Subcommand)]
enum Role {
    Show(Scoped),
    Clear(Scoped),
    Set {
        #[command(flatten)]
        scope: Scoped,
        #[arg(long)]
        purpose: Option<String>,
        #[arg(long = "ask-for")]
        ask_for: Option<Vec<String>>,
        #[arg(long)]
        produces: Option<Vec<String>>,
        #[arg(long)]
        accepts: Option<Vec<String>>,
    },
}
#[derive(Args)]
#[group(required = true, multiple = false)]
struct InstructionInput {
    #[arg(long)]
    instructions: Option<String>,
    #[arg(long)]
    instructions_file: Option<PathBuf>,
    #[arg(long)]
    append: Option<String>,
    #[arg(long)]
    clear: bool,
}
#[derive(Subcommand)]
enum Worker {
    Instructions {
        #[command(flatten)]
        scope: Scoped,
        #[command(flatten)]
        input: InstructionInput,
    },
    Show(Scoped),
    Model {
        #[command(flatten)]
        scope: Scoped,
        #[arg(long)]
        provider: Harness,
        #[arg(long)]
        model: String,
    },
}
#[derive(Args)]
struct Paging {
    #[arg(long)]
    limit: Option<usize>,
    #[arg(long)]
    cursor: Option<String>,
}
impl From<Paging> for amplefile_host::Page {
    fn from(p: Paging) -> Self {
        Self {
            limit: p.limit,
            cursor: p.cursor,
        }
    }
}
#[derive(Args)]
struct FilePath {
    #[command(flatten)]
    scope: Scoped,
    #[arg(long)]
    path: PathBuf,
}
#[derive(Subcommand)]
enum Files {
    Move {
        #[command(flatten)]
        selected: FilePath,
        #[arg(long)]
        to: Option<PathBuf>,
    },
    Delete(FilePath),
    Rename {
        #[command(flatten)]
        selected: FilePath,
        #[arg(long)]
        name: String,
    },
    Create(FilePath),
    Mkdir(FilePath),
    Add {
        #[command(flatten)]
        scope: Scoped,
        #[arg(long = "from", required = true)]
        sources: Vec<PathBuf>,
        #[arg(long, default_value = "")]
        to: String,
    },
}
#[derive(Subcommand)]
enum History {
    Read {
        #[command(flatten)]
        selected: FilePath,
        #[arg(long)]
        checkpoint: String,
        #[arg(long)]
        offset_bytes: Option<u64>,
        #[arg(long)]
        length_bytes: Option<usize>,
        #[arg(long)]
        expected_sha256: Option<String>,
    },
    Diff {
        #[command(flatten)]
        selected: FilePath,
        #[arg(long)]
        from_checkpoint: String,
        #[arg(long)]
        to_checkpoint: Option<String>,
    },
    Restore {
        #[command(flatten)]
        scope: Scoped,
        #[arg(long)]
        checkpoint: String,
    },
    List {
        #[command(flatten)]
        scope: Scoped,
        #[command(flatten)]
        page: Paging,
    },
    Save {
        #[command(flatten)]
        scope: Scoped,
        #[arg(long)]
        label: Option<String>,
    },
    Versions {
        #[command(flatten)]
        scope: Scoped,
        #[arg(long)]
        path: PathBuf,
        #[command(flatten)]
        page: Paging,
    },
    RestoreFile {
        #[command(flatten)]
        scope: Scoped,
        #[arg(long)]
        path: PathBuf,
        #[arg(long)]
        version: String,
    },
}
#[derive(Subcommand)]
enum Tasks {
    List(OptionalScope),
}
#[derive(Subcommand)]
enum Chats {
    List(Scoped),
}
#[derive(Subcommand)]
enum Requests {
    Checklist(engine_operations::Checklist),
    List(ReceiptId),
    Show {
        #[arg(long)]
        request: String,
        #[command(flatten)]
        receipt: ReceiptId,
    },
}
#[derive(Subcommand)]
enum Receipts {
    Show {
        #[arg(long, value_parser = receipt_lookup_id)]
        id: String,
        #[command(flatten)]
        receipt: ReceiptId,
    },
}

fn request_id(value: &str) -> Result<Uuid, &'static str> {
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

fn receipt_lookup_id(value: &str) -> Result<String, &'static str> {
    let value = value.trim();
    if let Ok(id) = request_id(value) {
        return Ok(id.to_string());
    }
    if value.len() <= 256
        && !value.chars().any(char::is_control)
        && let Some((prefix @ ("settings" | "work-ui"), suffix)) = value.split_once(':')
        && !suffix.is_empty()
    {
        return Ok(match request_id(suffix) {
            Ok(id) => format!("{prefix}:{id}"),
            Err(_) => value.to_owned(),
        });
    }
    Err("Provide a UUID or a Settings or Work UI receipt id of up to 256 bytes.")
}

#[derive(Subcommand)]
enum HarnessAction {
    Probe {
        #[arg(long)]
        harness: Harness,
    },
}
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s)
}
fn profile() -> io::Result<PathBuf> {
    env::var_os("AMPLEFILE_CLI_STATE_DIR")
        .filter(|p| !p.is_empty())
        .map_or_else(amplefile_core::state_root, std::path::absolute)
}
fn client(root: &Path) -> io::Result<HostClient> {
    let timeout = env::var_os("AMPLEFILE_CLI_TIMEOUT_MS")
        .filter(|value| !value.is_empty())
        .map_or(Some(1_800_000), |value| value.to_str()?.parse::<u64>().ok())
        .filter(|value| *value >= 100)
        .ok_or_else(|| invalid("AMPLEFILE_CLI_TIMEOUT_MS must be an integer of at least 100."))?;
    HostClient::connect_cli_with_timeout(root, Duration::from_millis(timeout))
        .map(|host| {
            host.with_receipt_warning(|| {
                eprintln!("AmpleFile: warning: the act outcome receipt could not be recorded.");
            })
        })
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => io::Error::new(
                io::ErrorKind::NotConnected,
                "Open AmpleFile to run this command. Act commands need the AmpleFile app running.",
            ),
            _ => e,
        })
}
struct Output {
    exit_code: ExitCode,
    command: &'static str,
    data: Value,
    receipt: Option<Uuid>,
}
impl Output {
    fn read(command: &'static str, data: Value) -> Self {
        Self {
            command,
            data,
            receipt: None,
            exit_code: ExitCode::SUCCESS,
        }
    }
    fn act(command: &'static str, id: Uuid, data: Value) -> Self {
        Self {
            command,
            data,
            receipt: Some(id),
            exit_code: ExitCode::SUCCESS,
        }
    }
    fn json(&self) -> Value {
        let mut v = json!({"ok":true,"command":self.command,"data":self.data});
        if let Some(id) = self.receipt {
            v["receiptId"] = json!(id);
        }
        v
    }
}
fn summary(reg: &Registry, f: &ConnectedFolder, active: bool, role: bool) -> io::Result<Value> {
    let mut v = amplefile_host::folder_ref(f);
    v["active"] = json!(active);
    if let Some(p) = reg.parent(f) {
        v["parentConnectedFolderId"] = json!(p.id);
    }
    if role && let Some(purpose) = amplefile_core::read_role_purpose(&f.root)? {
        v["rolePurpose"] = json!(purpose);
    }
    Ok(v)
}
fn read(command: &'static str, root: &Path, scope: OptionalScope) -> io::Result<Output> {
    let cwd = env::current_dir()?;
    let reg = Registry::load(root)?;
    let explicit = scope
        .connected_folder
        .as_deref()
        .map(|s| reg.select(s.trim()))
        .transpose()?;
    let active = explicit.or_else(|| reg.context(&cwd));
    let data = match command {
        "context" => {
            json!({"cwd":cwd,"connectedFolder":active.map(|f|summary(&reg,f,true,false)).transpose()?,"selectedPath":null,"activeSurface":null})
        }
        "tasks.list" => {
            let tasks = match active {
                Some(f) => match client(root) {
                    Ok(host) => host.active_tasks(&f.id)?,
                    Err(e) if e.kind() == io::ErrorKind::NotConnected => vec![],
                    Err(e) => return Err(e),
                },
                None => vec![],
            };
            json!({"connectedFolderId":active.map(|f|&f.id),"total":tasks.len(),"tasks":tasks})
        }
        _ => {
            let folders = reg
                .folders()
                .iter()
                .filter(|f| explicit.is_none_or(|selected| selected.id == f.id))
                .map(|f| summary(&reg, f, active.is_some_and(|sel| sel.id == f.id), true))
                .collect::<io::Result<Vec<_>>>()?;
            json!({"total":folders.len(),"connectedFolders":folders})
        }
    };
    Ok(Output::read(command, data))
}
fn perform(root: &Path, scope: Scoped, act: FolderAct) -> io::Result<Output> {
    let id = scope.receipt.get();
    let name = act.name();
    if scope.parent_task.is_some()
        && matches!(
            name,
            "connected-folders.role.show"
                | "connected-folders.worker.show"
                | "chats.list"
                | "history.list"
                | "history.versions"
                | "history.read"
                | "history.diff"
                | "search"
        )
    {
        return Err(invalid(&format!(
            "--parent-task cannot be used with '{}'.",
            name.replace('.', " ")
        )));
    }
    let data = client(root)?.with_parent(scope.parent_task).act(
        id,
        scope.connected_folder.trim(),
        act,
        Surface::Cli,
    )?;
    Ok(Output::act(name, id, data))
}
fn read_prompt(path: PathBuf) -> io::Result<String> {
    let mut input: Box<dyn Read> = if path == Path::new("-") {
        Box::new(io::stdin())
    } else {
        Box::new(fs::File::open(path)?)
    };
    let mut text = String::new();
    input
        .by_ref()
        .take(1024 * 1024 + 1)
        .read_to_string(&mut text)?;
    if text.len() > 1024 * 1024 {
        return Err(invalid("The message exceeds 1 MiB."));
    }
    Ok(text)
}
fn collaboration_help(command: &clap::Command) -> io::Result<String> {
    let mut text = String::from("Collaborate through AmpleFile\n\n");
    for (group, verb, description) in [
        (
            "chat",
            "report",
            "Attach an outcome to your own task. A summary can contain up to 4 MiB and optional JSON data up to 16 MiB.",
        ),
        (
            "chat",
            "ask",
            "Ask the person or your parent. The task waits for an answer. Use --asynchronous when independent work can continue.",
        ),
        (
            "chat",
            "answer",
            "Give the owning Chat one answer and start one continuation when it is idle.",
        ),
        (
            "chat",
            "handoff",
            "Send work to another Connected Folder. Named files are copied with a History restore point.",
        ),
        ("chat", "steer", "Redirect a running Chat."),
        (
            "chat",
            "copy",
            "Start a Chat from a copy of another Chat's settled history.",
        ),
        (
            "chat",
            "wait",
            "Return on settlement or a pending question.",
        ),
        (
            "agent",
            "ask",
            "Ask a question from an AmpleFile Agent turn.",
        ),
        (
            "agent",
            "answer",
            "Answer a question the AmpleFile Agent owns.",
        ),
        (
            "agent",
            "wait",
            "Wait for the AmpleFile Agent to settle or ask a question.",
        ),
        (
            "requests",
            "list",
            "List durable requests above Connected Folders.",
        ),
        (
            "requests",
            "show",
            "Read the linked work, questions and results for one request.",
        ),
    ] {
        let verb = command
            .find_subcommand(group)
            .and_then(|group| group.find_subcommand(verb))
            .ok_or_else(|| invalid("Unknown collaboration help topic."))?;
        text.push_str(&verb.clone().render_usage().to_string());
        text.push('\n');
        text.push_str(description);
        text.push_str("\n\n");
    }
    text.push_str("Example\nSend a Worker a task with 'amplefile-native chat send --connected-folder Projects --new --message \"Summarize the drafts\" --json'. Pass its task id to 'amplefile-native chat wait --connected-folder Projects --task <task-id> --json'. If it is waiting, send the answer with 'amplefile-native chat answer'. When it settles, read 'amplefile-native chat result'.\n");
    Ok(text)
}

const RECEIPTS_HELP: &str =
    "Choose an act's UUID before sending it, for example with id=$(uuidgen).
Pass --request-id \"$id\" and keep it if your wait ends early.
Use amplefile-native receipts show --id <request-id> --json to see what happened.
An accepted receipt can still be running or awaiting a recorded outcome.
An ok or error receipt says how it ended. A rejected receipt ran no effect.
The journalSince field says how far back retained receipts reach.
Retry with the same id to avoid repeating an accepted act. A replay returns
exit code 5 and the earlier outcome. Use a new id for a new act.
";
fn execute(cli: Action) -> io::Result<Output> {
    let root = profile()?;
    match cli {
        Action::Jobs(jobs) => engine_operations::jobs(&root, jobs),
        Action::Worktrees(trees) => engine_operations::worktrees(&root, trees),
        Action::Help { topic } => {
            let mut command = Cli::command();
            command.build();
            let help = if matches!(topic.as_slice(), [name] if matches!(name.as_str(), "collaborate" | "collaboration"))
            {
                collaboration_help(&command)?
            } else if matches!(topic.as_slice(), [name] if name == "request-id") {
                RECEIPTS_HELP.to_owned()
            } else {
                let selected = topic
                    .iter()
                    .try_fold(&command, |selected, part| selected.find_subcommand(part));
                let mut help = selected
                    .unwrap_or(&command)
                    .clone()
                    .render_long_help()
                    .to_string();
                match topic.first().map(String::as_str) {
                    Some("automations") => {
                        help.push('\n');
                        help.push_str(&management::automation_help());
                    }
                    Some("receipts") => {
                        help.push('\n');
                        help.push_str(RECEIPTS_HELP);
                    }
                    _ => {}
                }
                help
            };
            Ok(Output::read(
                "help",
                json!({"product":"AmpleFile","protocolVersion":1,"topic":(!topic.is_empty()).then(||topic.join(" ")),"text":help}),
            ))
        }
        Action::Skill => Ok(Output::read(
            "skill",
            json!({"text":amplefile_host::outside_agent_skill()?}),
        )),
        Action::Version => Ok(Output::read(
            "version",
            json!({"name":"AmpleFile","version":env!("CARGO_PKG_VERSION"),"protocolVersion":1}),
        )),
        Action::Context(s) => read("context", &root, s),
        Action::Automations(action) => management::automations(&root, action),
        Action::RecentlyDeleted(action) => management::recently_deleted(&root, action),
        Action::Search {
            connected_folder,
            receipt,
            ranked,
            everywhere,
            query,
            path,
            cursor,
            limit,
            scope_kind,
        } => {
            if everywhere {
                let id = receipt.get();
                let data = client(&root)?.management(
                    id,
                    amplefile_host::ManagementAct::SearchEverywhere {
                        query,
                        scope: scope_kind,
                        limit,
                    },
                    Surface::Cli,
                )?;
                Ok(Output::act("search", id, data))
            } else {
                let scope = Scoped {
                    parent_task: None,
                    connected_folder: connected_folder
                        .ok_or_else(|| invalid("Provide --connected-folder."))?,
                    receipt,
                };
                perform(
                    &root,
                    scope,
                    FolderAct::Search {
                        scope: scope_kind,
                        ranked,
                        query,
                        path,
                        cursor,
                        limit,
                    },
                )
            }
        }
        Action::Files(files) => {
            let (scope, act) = match files {
                Files::Move { selected, to } => (
                    selected.scope,
                    FolderAct::Move {
                        path: selected.path,
                        to: to.filter(|path| !path.as_os_str().is_empty()).ok_or_else(|| {
                            invalid("Provide --to <folder-in-connected-folder>.\nRun 'amplefile-native help' for usage.")
                        })?,
                    },
                ),
                Files::Delete(selected) => (
                    selected.scope,
                    FolderAct::Delete {
                        path: selected.path,
                    },
                ),
                Files::Rename { selected, name } => (
                    selected.scope,
                    FolderAct::Rename {
                        path: selected.path,
                        name,
                    },
                ),
                Files::Create(f) => (
                    f.scope,
                    FolderAct::Create {
                        path: f.path,
                        directory: false,
                    },
                ),
                Files::Mkdir(f) => (
                    f.scope,
                    FolderAct::Create {
                        path: f.path,
                        directory: true,
                    },
                ),
                Files::Add { scope, sources, to } => (
                    scope,
                    FolderAct::Add {
                        sources: sources
                            .into_iter()
                            .map(std::path::absolute)
                            .collect::<io::Result<Vec<_>>>()?,
                        to: to.into(),
                    },
                ),
            };
            perform(&root, scope, act)
        }
        Action::History(history) => {
            use amplefile_host::HistoryAct;
            let (scope, act) = match history {
                History::Read {
                    selected,
                    checkpoint,
                    offset_bytes,
                    length_bytes,
                    expected_sha256,
                } => (
                    selected.scope,
                    HistoryAct::Read {
                        path: selected.path,
                        checkpoint,
                        offset: offset_bytes,
                        length: length_bytes,
                        expected_sha256,
                    },
                ),
                History::Diff {
                    selected,
                    from_checkpoint,
                    to_checkpoint,
                } => (
                    selected.scope,
                    HistoryAct::Diff {
                        path: selected.path,
                        from: from_checkpoint,
                        to: to_checkpoint,
                    },
                ),
                History::Restore { scope, checkpoint } => (scope, HistoryAct::Restore(checkpoint)),
                History::List { scope, page } => (scope, HistoryAct::List(page.into())),
                History::Save { scope, label } => (scope, HistoryAct::Save(label)),
                History::Versions { scope, path, page } => (
                    scope,
                    HistoryAct::Versions {
                        path,
                        page: page.into(),
                    },
                ),
                History::RestoreFile {
                    scope,
                    path,
                    version,
                } => (scope, HistoryAct::RestoreFile { path, version }),
            };
            perform(&root, scope, FolderAct::History(act))
        }
        Action::ConnectedFolders(ConnectedFolders::Rename { scope, name }) => {
            perform(&root, scope, FolderAct::RenameFolder(name))
        }
        Action::ConnectedFolders(ConnectedFolders::Delete(scope)) => {
            perform(&root, scope, FolderAct::DeleteFolder)
        }
        Action::ConnectedFolders(ConnectedFolders::Unregister(scope)) => {
            perform(&root, scope, FolderAct::UnregisterFolder)
        }
        Action::ConnectedFolders(ConnectedFolders::Create {
            name,
            receipt,
            parent_task,
        }) => {
            let id = receipt.get();
            let data = client(&root)?.with_parent(parent_task).management(
                id,
                amplefile_host::ManagementAct::CreateFolder { name },
                Surface::Cli,
            )?;
            Ok(Output::act("connected-folders.create", id, data))
        }
        Action::ConnectedFolders(ConnectedFolders::Appearance(action)) => {
            use amplefile_host::AppearanceAct;
            let (scope, act) = match action {
                Appearance::Apply {
                    scope,
                    proposal,
                    color,
                    icon,
                    banner_image,
                } => (
                    scope,
                    AppearanceAct::Apply {
                        proposal: proposal.map(std::path::absolute).transpose()?,
                        color,
                        icon,
                        banner_image: banner_image.map(std::path::absolute).transpose()?,
                    },
                ),
                Appearance::Reset(s) => (s, AppearanceAct::Reset),
                Appearance::Undo(s) => (s, AppearanceAct::Undo),
            };
            perform(&root, scope, FolderAct::Appearance(act))
        }
        Action::ConnectedFolders(ConnectedFolders::Role(role)) => {
            let (scope, act) = match role {
                Role::Show(s) => (s, FolderAct::RoleShow),
                Role::Clear(s) => (s, FolderAct::RoleClear),
                Role::Set {
                    scope,
                    purpose,
                    ask_for,
                    produces,
                    accepts,
                } => (
                    scope,
                    FolderAct::RoleSet(amplefile_core::RoleFields {
                        purpose,
                        ask_for,
                        produces,
                        accepts,
                    }),
                ),
            };
            perform(&root, scope, act)
        }
        Action::ConnectedFolders(ConnectedFolders::Worker(worker)) => {
            let (scope, act) = match worker {
                Worker::Instructions { scope, input } => {
                    let append = input.append.is_some();
                    let text = if let Some(path) = input.instructions_file {
                        read_prompt(path)?
                    } else {
                        input.append.or(input.instructions).unwrap_or_default()
                    };
                    (scope, FolderAct::WorkerInstructions { text, append })
                }
                Worker::Show(scope) => (scope, FolderAct::WorkerShow),
                Worker::Model {
                    scope,
                    provider,
                    model,
                } => (scope, FolderAct::WorkerModel { provider, model }),
            };
            perform(&root, scope, act)
        }
        Action::Tasks(Tasks::List(s)) => read("tasks.list", &root, s),
        Action::ConnectedFolders(ConnectedFolders::List(s)) => {
            read("connected-folders.list", &root, s)
        }
        Action::ConnectedFolders(ConnectedFolders::Register {
            path,
            receipt,
            parent_task,
        }) => {
            if !path.is_absolute() {
                return Err(invalid("Provide an absolute folder path."));
            }
            let id = receipt.get();
            let f = client(&root)?
                .with_parent(parent_task)
                .register(id, &path, Surface::Cli)?;
            Ok(Output::act(
                "connected-folders.register",
                id,
                json!({"connectedFolder":f}),
            ))
        }
        Action::Chats(Chats::List(s)) => perform(&root, s, FolderAct::Chats),
        Action::Chat(chat) => conversation::execute(&root, chat, false),
        Action::Agent(agent) => conversation::agent(&root, agent),
        Action::Requests(action) => {
            let (id, target, command) = match action {
                Requests::Checklist(args) => return engine_operations::checklist(&root, args),
                Requests::List(receipt) => (receipt.get(), None, "requests.list"),
                Requests::Show { request, receipt } => {
                    (receipt.get(), Some(request), "requests.show")
                }
            };
            Ok(Output::act(
                command,
                id,
                client(&root)?.request_read(id, &env::current_dir()?, target.as_deref())?,
            ))
        }
        Action::Receipts(Receipts::Show {
            id: target,
            receipt,
        }) => {
            if receipt
                .request_id
                .is_some_and(|id| id.to_string() == target)
            {
                return Err(invalid(
                    "--id must differ from --request-id.\nRun 'amplefile-native help' for usage.",
                ));
            }
            let id = receipt.get();
            Ok(Output::act(
                "receipts.show",
                id,
                client(&root)?.receipt(id, target)?,
            ))
        }
        Action::Harness(HarnessAction::Probe { harness }) => Ok(Output::read(
            "harness.probe",
            json!(client(&root)?.probe(harness)?),
        )),
    }
}
fn error_info(e: &io::Error) -> (&'static str, u8) {
    match e.kind() {
        io::ErrorKind::InvalidInput => ("usage", 2),
        io::ErrorKind::NotFound => ("notFound", 3),
        io::ErrorKind::PermissionDenied => ("permissionDenied", 4),
        io::ErrorKind::AlreadyExists | io::ErrorKind::WouldBlock => ("conflict", 5),
        io::ErrorKind::NotConnected | io::ErrorKind::ConnectionRefused => ("unavailable", 6),
        io::ErrorKind::TimedOut => ("timeout", 7),
        io::ErrorKind::InvalidData => ("protocolError", 8),
        _ => ("failure", 1),
    }
}
fn fail(e: io::Error, json_output: bool) -> ExitCode {
    let (code, n) = if e
        .get_ref()
        .is_some_and(|e| e.is::<amplefile_host::CliTransportTimeout>())
    {
        ("timeout", 124)
    } else {
        error_info(&e)
    };
    let receipt = e
        .get_ref()
        .and_then(|err| err.downcast_ref::<amplefile_host::ReceiptError>())
        .map(|e| e.receipt_id);
    let message = output::terminal_text(&e.to_string(), true);
    if json_output {
        let mut output = json!({"ok":false,"error":{"code":code,"message":message}});
        if let Some(receipt) = receipt {
            output["receiptId"] = json!(receipt);
        }
        eprintln!(
            "{}",
            serde_json::to_string_pretty(&output).unwrap_or_default()
        );
    } else {
        eprintln!("AmpleFile: {message}");
        if let Some(receipt) = receipt {
            eprintln!("Receipt: {receipt}");
        }
    }
    ExitCode::from(n)
}

fn launch_command(args: &[std::ffi::OsString]) -> io::Result<Action> {
    let positionals = args[1..]
        .iter()
        .filter(|arg| *arg != "--json")
        .collect::<Vec<_>>();
    if positionals.is_empty() {
        return Ok(Action::Help { topic: vec![] });
    }
    if matches!(
        positionals.first().and_then(|arg| arg.to_str()),
        Some("--version" | "-v")
    ) {
        return if positionals.len() == 1 {
            Ok(Action::Version)
        } else {
            Err(invalid(
                "--version cannot be combined with a command or --connected-folder.\nRun 'amplefile-native help' for usage.",
            ))
        };
    }
    match Cli::try_parse_from(args) {
        Ok(cli) => Ok(cli.command),
        Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
            let command = Cli::command();
            let mut selected = &command;
            let mut topic = Vec::new();
            for part in &positionals {
                let Some((name, child)) = part
                    .to_str()
                    .and_then(|part| selected.find_subcommand(part).map(|child| (part, child)))
                else {
                    break;
                };
                selected = child;
                topic.push(name.to_owned());
            }
            Ok(Action::Help { topic })
        }
        Err(error)
            if error.kind() == clap::error::ErrorKind::ValueValidation
                && error
                    .get(clap::error::ContextKind::InvalidArg)
                    .is_some_and(|arg| arg.to_string().starts_with("--timeout ")) =>
        {
            Err(invalid(wait::INVALID_SECONDS))
        }
        Err(error) => Err(invalid(&error.to_string())),
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().collect();
    let json_output = args.iter().any(|a| a == "--json");
    match launch_command(&args).and_then(execute) {
        Ok(out) => {
            let line = if json_output {
                serde_json::to_string_pretty(&out.json()).unwrap_or_default()
            } else {
                let mut text = output::human(out.command, &out.data);
                if let Some(receipt) = out.receipt {
                    text.push_str(&format!("\nReceipt: {receipt}"));
                }
                text
            };
            match writeln!(io::stdout().lock(), "{line}") {
                Ok(()) => out.exit_code,
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
                Err(e) => fail(e, false),
            }
        }
        Err(e) => fail(e, json_output),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_examples_use_current_cli_verbs_and_flags() {
        let mut command = Cli::command();
        command.build();
        for snippet in include_str!("outside-agent.md")
            .split('`')
            .skip(1)
            .step_by(2)
        {
            let Some(recipe) = snippet.strip_prefix("{{command}} ") else {
                continue;
            };
            let mut words = recipe.split_whitespace().peekable();
            if words.next_if_eq(&"help").is_some()
                && matches!(words.peek(), Some(&"<command>" | &"collaborate"))
            {
                continue;
            }
            let mut leaf = &command;
            while let Some(next) = words.peek().and_then(|word| leaf.find_subcommand(word)) {
                leaf = next;
                words.next();
            }
            assert!(
                leaf.get_name() != command.get_name(),
                "Unknown command in {recipe}"
            );
            for flag in words.filter_map(|word| word.strip_prefix("--")) {
                assert!(
                    leaf.get_arguments().any(|arg| arg.get_long() == Some(flag)),
                    "Unknown flag --{flag} in {recipe}"
                );
            }
        }
    }
}
