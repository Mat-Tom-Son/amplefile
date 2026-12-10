use super::*;
use crate::appearance::theme::Color;
use crate::{appearance::rgb, controls::Button, views::caption};
use amplefile_core::ChatMessage;
use amplefile_desktop::ui::{WorkSteps, tokens::*};
use amplefile_engine::{TurnRecord, WorkFile};
use gpui::{Div, SharedString, div};

pub(super) fn turn_steps(message: &str, rows: Div, busy: bool) -> Div {
    div().child(
        crate::semantics::Description::new(
            SharedString::from(format!("turn-steps-{message}")),
            accesskit::Role::Group,
            "Turn Steps",
        )
        .properties(|node| {
            if busy {
                node.set_busy();
            }
        })
        .wrap(rows),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Read,
    Write,
    Edit,
    Command,
    Search,
    Other,
}

impl Action {
    fn from_tool(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "read" | "read_file" => Self::Read,
            "write" | "write_file" => Self::Write,
            "edit" | "filechange" | "file change" | "apply_patch" | "multiedit" => Self::Edit,
            "bash" | "command" | "commandexecution" | "shell" | "executing" => Self::Command,
            "grep" | "find" | "search" | "websearch" | "glob" => Self::Search,
            _ => Self::Other,
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Self::Read => "book-open",
            Self::Write | Self::Edit => "documents",
            Self::Command => "terminal",
            Self::Search => "search",
            Self::Other => "options",
        }
    }

    fn words(self, running: bool, count: usize) -> String {
        match (self, running, count) {
            (Self::Read, true, _) => "Reading a file".into(),
            (Self::Read, false, 1) => "Read a file".into(),
            (Self::Read, false, n) => format!("Read {n} files"),
            (Self::Write, true, _) => "Writing a file".into(),
            (Self::Write, false, 1) => "Wrote a file".into(),
            (Self::Write, false, n) => format!("Wrote {n} files"),
            (Self::Edit, true, _) => "Editing a file".into(),
            (Self::Edit, false, 1) => "Edited a file".into(),
            (Self::Edit, false, n) => format!("Edited {n} files"),
            (Self::Command, true, _) => "Running a command".into(),
            (Self::Command, false, 1) => "Ran a command".into(),
            (Self::Command, false, n) => format!("Ran {n} commands"),
            (Self::Search, true, _) => "Searching".into(),
            (Self::Search, false, _) => "Searched".into(),
            (Self::Other, true, _) => "Using a tool".into(),
            (Self::Other, false, 1) => "Used a tool".into(),
            (Self::Other, false, n) => format!("Used {n} tools"),
        }
    }
}

struct Step<'a> {
    id: Option<&'a str>,
    name: &'a str,
    detail: Option<&'a str>,
    status: &'a str,
    reasoning: bool,
    duration_ms: Option<u64>,
    paths: Vec<&'a str>,
}

impl Step<'_> {
    fn running(&self) -> bool {
        matches!(self.status, "running" | "start" | "delta")
    }

    fn recorded_path(&self) -> Option<&str> {
        if self.paths.len() == 1 {
            return self.paths.first().copied();
        }
        if !self.paths.is_empty()
            || !matches!(Action::from_tool(self.name), Action::Read | Action::Write)
        {
            return None;
        }
        self.detail
            .filter(|path| !path.is_empty() && !path.contains('\n'))
    }

    fn recorded_file(&self) -> Option<&str> {
        Path::new(self.recorded_path()?).file_name()?.to_str()
    }

    fn words(&self) -> String {
        if self.reasoning {
            return if self.status == "running" {
                "Thinking…".into()
            } else if let Some(ms) = self.duration_ms {
                format!("Thought for {}s", ms.div_ceil(1000).max(1))
            } else {
                "Thought".into()
            };
        }
        let action = Action::from_tool(self.name);
        let running = self.running();
        let mut label = if let Some(file) = self.recorded_file() {
            let verb = match (action, running) {
                (Action::Read, true) => "Reading",
                (Action::Read, false) => "Read",
                (Action::Edit, true) => "Editing",
                (Action::Edit, false) => "Edited",
                (_, true) => "Writing",
                (_, false) => "Wrote",
            };
            format!("{verb} {file}")
        } else if action == Action::Command && self.detail.is_some() {
            let verb = if running { "Running" } else { "Ran" };
            format!(
                "{verb} {}",
                self.detail
                    .unwrap_or_default()
                    .lines()
                    .next()
                    .unwrap_or_default()
            )
        } else {
            action.words(running, 1)
        };
        match self.status {
            "error" | "failed" => label.push_str(" · Failed"),
            "interrupted" => label.push_str(" · Stopped"),
            _ => {}
        }
        label
    }
}

fn summary(steps: &[Step<'_>]) -> String {
    let mut counts: Vec<(Action, usize)> = Vec::new();
    let mut failed = 0;
    let mut stopped = 0;
    for step in steps.iter().filter(|step| !step.reasoning) {
        match step.status {
            "error" | "failed" => failed += 1,
            "interrupted" => stopped += 1,
            _ => {
                let action = Action::from_tool(step.name);
                if let Some((_, n)) = counts.iter_mut().find(|(a, _)| *a == action) {
                    *n += 1;
                } else {
                    counts.push((action, 1));
                }
            }
        }
    }
    let mut words = counts
        .into_iter()
        .map(|(action, count)| action.words(false, count))
        .collect::<Vec<_>>();
    if failed > 0 {
        words.push(format!("{failed} failed"));
    }
    if stopped > 0 {
        words.push(format!("{stopped} stopped"));
    }
    if words.is_empty() {
        return "Thought".into();
    }
    for word in words.iter_mut().skip(1) {
        word[..1].make_ascii_lowercase();
    }
    words.join(", ")
}

impl FileManager {
    pub(super) fn native_steps(
        &self,
        chat: &str,
        activity: &[amplefile_engine::ChildStep],
        cx: &Context<Self>,
    ) -> Option<Div> {
        if activity.is_empty() {
            return None;
        }
        let mut trail = crate::views::column().gap(SPACE_5);
        for row in activity {
            let key = format!("{chat}-{}", row.id);
            match row.title.as_str() {
                "Command" | "File Change" | "Read" | "Thinking" | "Tool" => {
                    let step = Step {
                        id: Some(&row.id),
                        name: &row.title,
                        detail: Some(&row.text),
                        status: "complete",
                        reasoning: row.title == "Thinking",
                        duration_ms: None,
                        paths: Vec::new(),
                    };
                    trail = trail.children(self.step_rows(&key, &[step], false, cx));
                }
                _ => {
                    trail = trail.child(crate::semantics::text(
                        SharedString::from(key),
                        row.text.clone(),
                        div().child(row.text.clone()),
                    ));
                }
            }
        }
        Some(trail)
    }

    pub(super) fn saved_steps(&self, message: &ChatMessage, cx: &Context<Self>) -> Option<Div> {
        let rows = message.details.get("workTrail")?.as_array()?;
        let steps = rows
            .iter()
            .filter_map(|row| {
                if row.get("image").is_some() {
                    return None;
                }
                let kind = row["kind"].as_str()?;
                if !matches!(kind, "tool" | "thinking" | "command") {
                    return None;
                }
                Some(Step {
                    id: row["id"].as_str(),
                    name: row["toolName"].as_str().unwrap_or(kind),
                    detail: row["detail"]
                        .as_str()
                        .or_else(|| (kind == "thinking").then(|| row["text"].as_str()).flatten()),
                    status: row["phase"].as_str().unwrap_or("complete"),
                    reasoning: kind == "thinking",
                    duration_ms: row["durationMs"].as_u64(),
                    paths: row["paths"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str())
                        .collect(),
                })
            })
            .collect::<Vec<_>>();
        self.step_rows(&message.id, &steps, false, cx)
            .map(|rows| turn_steps(&message.id, rows, false))
    }

    pub(super) fn live_steps(&self, turn: &TurnRecord, cx: &Context<Self>) -> Option<Div> {
        let count = if !turn.status.is_terminal() && crate::appearance::current_step_only() {
            1
        } else {
            128
        };
        let start = turn.tools.len().saturating_sub(count);
        let steps = turn.tools[start..]
            .iter()
            .filter(|tool| tool.image.is_none())
            .map(|tool| Step {
                id: Some(&tool.id),
                name: &tool.name,
                detail: tool.detail.as_deref(),
                status: &tool.status,
                reasoning: tool.name == "Thinking",
                duration_ms: tool.duration_ms,
                paths: tool.paths.iter().map(String::as_str).collect(),
            })
            .collect::<Vec<_>>();
        let message = turn.assistant_message_id();
        let busy = !turn.status.is_terminal();
        self.step_rows(&message, &steps, busy && turn.reply.is_empty(), cx)
            .map(|rows| turn_steps(&message, rows, busy))
    }

    fn step_rows(
        &self,
        message: &str,
        steps: &[Step<'_>],
        running: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if steps.is_empty() {
            return None;
        }
        let key = format!("{message}-steps");
        let expanded = self.chat.expanded_steps.contains(&key);
        let grouped = !running && steps.len() > 1;
        let ui = crate::appearance::ui();
        let mut list = div().flex().flex_col().gap(SPACE_6).pb(SPACE_10);
        if grouped {
            let mut tools = steps.iter().filter(|step| !step.reasoning);
            let first = tools.next();
            let action = first.map(|step| Action::from_tool(step.name));
            let single_read = action == Some(Action::Read)
                && tools.next().is_none()
                && first.is_some_and(|step| step.status == "complete");
            let label = if single_read {
                "Read".into()
            } else {
                summary(steps)
            };
            let chevron = crate::motion::chat::StepChevron {
                id: SharedString::from(format!("{key}-chevron")).into(),
                open: expanded,
                duration: 200,
            };
            list = list.child(
                crate::views::row().child(
                    crate::semantics::Description::new(
                        SharedString::from(key.clone()),
                        accesskit::Role::Button,
                        label.clone(),
                    )
                    .properties(move |node| node.set_expanded(expanded))
                    .press(
                        WorkSteps::summary(
                            ui,
                            SharedString::from(key.clone()),
                            label,
                            action.map_or("sparkle", Action::icon),
                            chevron,
                        ),
                        cx.listener({
                            let key = key.clone();
                            move |v, _, _, cx| v.toggle_step(&key, cx)
                        }),
                    ),
                ),
            );
        }
        let open = !grouped || expanded;
        let mut fold = div().flex().flex_col().gap(SPACE_3);
        for (index, step) in steps.iter().enumerate().filter(|_| open) {
            let key = step.id.map_or_else(
                || format!("{message}-step-{index}"),
                |id| format!("{message}-step-{id}"),
            );
            let step_label = |text: String| -> gpui::AnyElement {
                if running && step.running() {
                    crate::motion::chat::Shimmer {
                        id: SharedString::from(format!("{key}-shimmer")).into(),
                        label: text.into(),
                    }
                    .into_any_element()
                } else {
                    WorkSteps::label(ui, text).into_any_element()
                }
            };
            let mut item = div().flex().items_center().flex_wrap().gap(SPACE_6);
            let mut expanded_detail = None;
            let label = step.words();
            let detail = step
                .detail
                .filter(|detail| !detail.is_empty() && step.recorded_path() != Some(*detail));
            let read_file =
                Action::from_tool(step.name) == Action::Read && step.recorded_path().is_some();
            let folder = self.folder.as_ref();
            let files = step
                .paths
                .iter()
                .copied()
                .chain(step.recorded_path().filter(|_| step.paths.is_empty()))
                .filter_map(|path| rooted_work_file(folder?, path));
            let mut file_links = div().flex().flex_wrap().gap(SPACE_4);
            let mut has_links = false;
            for (index, file) in files.enumerate() {
                has_links = true;
                let path = Path::new(&file.path);
                let title = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&file.path);
                let title = if !read_file && detail.is_none() && step.recorded_path().is_some() {
                    label.clone()
                } else {
                    title.to_owned()
                };
                file_links = file_links.child(
                    crate::semantics::Description::new(
                        (SharedString::from(key.clone()), index),
                        accesskit::Role::Button,
                        title.clone(),
                    )
                    .press(
                        WorkSteps::file_link(ui, (SharedString::from(key.clone()), index), title)
                            .tooltip({
                                let path = folder.map_or_else(
                                    || file.path.clone(),
                                    |folder| folder.root.join(path).display().to_string(),
                                );
                                move |w, cx| {
                                    gpui_component::tooltip::Tooltip::new(path.clone()).build(w, cx)
                                }
                            }),
                        cx.listener(move |v, _, _, cx| v.open_work_file(file.clone(), cx)),
                    ),
                );
            }
            if let Some(detail) = detail {
                let open = self.chat.expanded_steps.contains(&key);
                item = item.child(
                    Button::new(SharedString::from(key.clone()))
                        .compact()
                        .ghost()
                        .accessible_as(accesskit::Role::Button, label.clone())
                        .accessible_properties(move |node| node.set_expanded(open))
                        .child(step_label(label))
                        .on_click(cx.listener({
                            let key = key.clone();
                            move |v, _, _, cx| v.toggle_step(&key, cx)
                        })),
                );
                if open {
                    let heading = match Action::from_tool(step.name) {
                        Action::Command => Some("Recorded Command"),
                        Action::Edit => Some("Captured when this edit completed."),
                        _ => None,
                    };
                    expanded_detail = Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap(SPACE_4)
                            .p(SPACE_6)
                            .rounded(RADIUS_SMALL)
                            .bg(rgb(Color::Button))
                            .children(heading.map(|heading| {
                                crate::semantics::text(
                                    SharedString::from(format!("{message}-detail-heading-{index}")),
                                    heading,
                                    caption(heading),
                                )
                            }))
                            .child(crate::semantics::text(
                                SharedString::from(format!("{message}-detail-{index}")),
                                detail,
                                div()
                                    .font_family(crate::appearance::code_family())
                                    .text_size(crate::appearance::ui().metrics.font(Text::Compact))
                                    .child(detail.to_owned()),
                            )),
                    );
                }
            } else if read_file && has_links {
                let verb = if step.running() { "Reading" } else { "Read" };
                item = item.child(crate::semantics::text(
                    SharedString::from(key.clone()),
                    verb,
                    step_label(verb.into()),
                ));
            } else if !has_links || step.recorded_path().is_none() {
                item = item.child(crate::semantics::text(
                    SharedString::from(key.clone()),
                    label.clone(),
                    step_label(label),
                ));
            }
            if has_links {
                item = item.child(file_links);
            }
            let item = WorkSteps::line(
                ui,
                if step.reasoning {
                    "sparkle"
                } else {
                    Action::from_tool(step.name).icon()
                },
                crate::views::column().child(item).children(expanded_detail),
            );
            let row = {
                let mut mounted = self.chat.mounted_steps.borrow_mut();
                let start = mounted
                    .entry(key.clone())
                    .or_insert_with(std::time::Instant::now);
                if start.elapsed() < std::time::Duration::from_millis(180) {
                    crate::motion::work_step_entry(item, key)
                } else {
                    item.into_any_element()
                }
            };
            fold = fold.child(row);
        }
        Some(list.child(crate::motion::chat::BlockFold {
            id: SharedString::from(key).into(),
            rows: open.then(|| fold.into_any_element()),
            kind: crate::motion::chat::FoldKind::WorkSteps,
        }))
    }

    fn toggle_step(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.chat.expanded_steps.remove(key) {
            self.chat.expanded_steps.insert(key.into());
        }
        cx.notify();
    }
}

fn rooted_work_file(folder: &ConnectedFolder, path: &str) -> Option<WorkFile> {
    use std::path::Component;
    let path = Path::new(path);
    let path = if path.is_absolute() {
        path.strip_prefix(&folder.root).ok()?
    } else {
        path
    };
    let mut relative = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => relative.push(name),
            Component::CurDir => (),
            _ => return None,
        }
    }
    (!relative.as_os_str().is_empty()).then(|| WorkFile {
        connected_folder_id: folder.id.clone(),
        connected_folder_name: folder.name.clone(),
        path: relative.to_string_lossy().into_owned(),
    })
}

pub(super) struct ReplyFile {
    file: WorkFile,
    action: Action,
}

impl FileManager {
    pub(super) fn reply_files(&mut self, index: usize, cx: &mut Context<Self>) -> Option<Div> {
        let folder = self.folder.as_ref()?;
        let message = self.chat.messages.get(index)?;
        let trail = message.details.get("workTrail")?.as_array()?;
        let id = message.id.clone();
        if !self.chat.reply_files.contains_key(&id) {
            let mut files: Vec<ReplyFile> = Vec::new();
            for row in trail {
                if row["phase"] != "complete" {
                    continue;
                }
                let action = Action::from_tool(row["toolName"].as_str().unwrap_or_default());
                if !matches!(action, Action::Write | Action::Edit) {
                    continue;
                }
                let paths = row["paths"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|value| value.as_str())
                    .chain(
                        row["detail"]
                            .as_str()
                            .filter(|_| action == Action::Write && row["paths"].is_null()),
                    );
                for file in paths.filter_map(|path| rooted_work_file(folder, path)) {
                    if let Some(previous) = files
                        .iter_mut()
                        .find(|previous| previous.file.path == file.path)
                    {
                        if action == Action::Write {
                            previous.action = action;
                        }
                        continue;
                    }
                    if files.len() < 128 {
                        files.push(ReplyFile { file, action });
                    }
                }
            }
            self.chat.reply_files.insert(id.clone(), Vec::new());
            if !files.is_empty() {
                let folder = folder.clone();
                let state = self.state.clone();
                let generation = self.chat.generation;
                let work = cx.background_executor().spawn(async move {
                    let paths = files
                        .iter()
                        .map(|entry| entry.file.path.clone())
                        .collect::<Vec<_>>();
                    let available = amplefile_core::exact_chat_files(&state, &folder, &paths)
                        .unwrap_or_default();
                    files.retain(|entry| available.contains(&entry.file.path));
                    files
                });
                cx.spawn(async move |v, cx| {
                    let files = work.await;
                    let _ = v.update(cx, |v, cx| {
                        if v.chat.generation == generation {
                            v.chat.reply_files.insert(id, files);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            return None;
        }
        let files = self.chat.reply_files.get(&id)?;
        if files.is_empty() {
            return None;
        }
        let key = format!("{id}-reply-files");
        let all = self.chat.expanded_steps.contains(&key);
        let label = if all { "Show Less" } else { "Show All" };
        let list = crate::views::column()
            .gap(SPACE_4)
            .child(caption("Files from this reply"))
            .children(
                files
                    .iter()
                    .take(if all { files.len() } else { 5 })
                    .enumerate()
                    .map(|(i, entry)| {
                        let file = entry.file.clone();
                        let path = Path::new(&file.path);
                        let name = path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or(&file.path);
                        let action = if entry.action == Action::Write {
                            "Saved"
                        } else {
                            "Edited"
                        };
                        Button::new((SharedString::from(key.clone()), i))
                            .feedback_timing(110, crate::motion::ease)
                            .ghost()
                            .compact()
                            .accessible_as(
                                accesskit::Role::Button,
                                format!("{action} {name}, {}", file.connected_folder_name),
                            )
                            .tooltip(folder.root.join(path).display().to_string())
                            .child(
                                caption(format!(
                                    "{action} {name} · {}",
                                    file.connected_folder_name
                                ))
                                .truncate(),
                            )
                            .on_click(
                                cx.listener(move |v, _, _, cx| v.open_work_file(file.clone(), cx)),
                            )
                    }),
            )
            .when(files.len() > 5, |list| {
                list.child(
                    Button::new(SharedString::from(key.clone()))
                        .feedback_timing(110, crate::motion::ease)
                        .compact()
                        .ghost()
                        .label(label)
                        .accessible()
                        .accessible_properties(move |node| node.set_expanded(all))
                        .on_click(cx.listener(move |v, _, _, cx| v.toggle_step(&key, cx))),
                )
            });
        Some(
            div().child(
                crate::semantics::Description::new(
                    SharedString::from(format!("{id}-reply-file-list")),
                    accesskit::Role::List,
                    "Files from this reply",
                )
                .wrap(list),
            ),
        )
    }
}
