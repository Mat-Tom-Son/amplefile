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
    Picture,
    ChatReport,
    Checklist,
    Delegate,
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
            "generate_image" => Self::Picture,
            "agent" | "task" => Self::Delegate,
            "chat_report" | "mcp__amplefile__chat_report" => Self::ChatReport,
            "checklist" | "mcp__amplefile__checklist" => Self::Checklist,
            _ => Self::Other,
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Self::Read => "book-open",
            Self::Write | Self::Edit => "documents",
            Self::Command => "terminal",
            Self::Search => "search",
            Self::Delegate => "chat",
            Self::Picture | Self::ChatReport | Self::Checklist | Self::Other => "wrench",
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
            (Self::Picture, true, _) => "Using Generate Image".into(),
            (Self::Picture, false, _) => "Used Generate Image".into(),
            (Self::ChatReport, true, _) => "Using Chat Report".into(),
            (Self::ChatReport, false, _) => "Used Chat Report".into(),
            (Self::Checklist, true, _) => "Using Checklist".into(),
            (Self::Checklist, false, _) => "Used Checklist".into(),
            (Self::Delegate, true, _) => "Starting a child Chat".into(),
            (Self::Delegate, false, 1) => "Started a child Chat".into(),
            (Self::Delegate, false, n) => format!("Started {n} child Chats"),
            (Self::Other, true, _) => "Using a tool".into(),
            (Self::Other, false, 1) => "Used a tool".into(),
            (Self::Other, false, n) => format!("Used {n} tools"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepKind {
    Tool,
    Thought,
    Progress,
}

#[derive(Clone, Copy)]
enum Trail {
    Current { working: bool },
    Saved { has_reply: bool },
}

#[derive(Default)]
pub(super) struct SavedReply<'a> {
    pub text: &'a str,
    progress: Vec<(u64, &'a str)>,
}

pub(super) fn saved_reply(message: &ChatMessage) -> SavedReply<'_> {
    let text = crate::chat_interruptions::saved_reply_text(message);
    if message.role == "assistant"
        && let Some(presentation) = message.details.get("assistantPresentation")
        && let Some(parts) = split_reply(text, presentation)
    {
        return parts;
    }
    SavedReply {
        text,
        progress: Vec::new(),
    }
}

// Portable offsets are UTF-16 code units. Only fold progress when every
// non-whitespace character is accounted for and the final answer is intact.
fn split_reply<'a>(text: &'a str, presentation: &serde_json::Value) -> Option<SavedReply<'a>> {
    if presentation["version"] != 1 || presentation["truncated"] != false {
        return None;
    }
    let segments = presentation["segments"].as_array()?;
    if !(2..=256).contains(&segments.len()) {
        return None;
    }
    let mut parts = SavedReply::default();
    let mut chars = text.chars();
    let mut offset = 0;
    let mut take_to = |target: u64| {
        let rest = chars.as_str();
        while offset < target {
            offset += chars.next()?.len_utf16() as u64;
        }
        (offset == target).then(|| &rest[..rest.len() - chars.as_str().len()])
    };
    for (index, segment) in segments.iter().enumerate() {
        if !take_to(segment["start"].as_u64()?)?.trim().is_empty() {
            return None;
        }
        let body = take_to(segment["end"].as_u64()?)?;
        if body.trim().is_empty() {
            return None;
        }
        match (segment["kind"].as_str()?, index + 1 == segments.len()) {
            ("progress", false) => parts
                .progress
                .push((segment["order"].as_u64().unwrap_or(index as u64), body)),
            ("final", true) => parts.text = body,
            _ => return None,
        }
    }
    chars.as_str().trim().is_empty().then_some(parts)
}

#[cfg(test)]
#[test]
fn saved_progress_requires_a_complete_utf16_presentation() {
    let mut message = ChatMessage::turn("test".into(), "assistant", "📚\n\nDone.".into(), 0);
    let presentation = serde_json::json!({"version":1,"truncated":false,"segments":[
        {"start":0,"end":2,"kind":"progress","order":0},
        {"start":4,"end":9,"kind":"final","order":2}
    ]});
    assert_eq!(saved_reply(&message).text, message.content);
    message
        .details
        .insert("assistantPresentation".into(), presentation.clone());
    let reply = saved_reply(&message);
    assert_eq!(reply.text, "Done.");
    assert_eq!(reply.progress, vec![(0, "📚")]);
    for (key, value) in [
        ("/segments/0/end", serde_json::json!(1)),
        ("/segments/1/start", serde_json::json!(5)),
        ("/segments/1/end", serde_json::json!(8)),
        ("/segments/1/kind", serde_json::json!("progress")),
        ("/truncated", serde_json::json!(true)),
    ] {
        let mut invalid = presentation.clone();
        *invalid.pointer_mut(key).unwrap() = value;
        assert!(split_reply(&message.content, &invalid).is_none());
    }
    assert_eq!(
        Action::from_tool("chat_report").words(false, 1),
        "Used Chat Report"
    );
}

struct Step<'a> {
    id: Option<&'a str>,
    name: &'a str,
    detail: Option<&'a str>,
    status: &'a str,
    kind: StepKind,
    recorded_title: Option<&'a str>,
    duration_ms: Option<u64>,
    paths: Vec<&'a str>,
}

impl Step<'_> {
    fn running(&self) -> bool {
        matches!(self.status, "running" | "start" | "delta")
    }

    fn failed(&self) -> bool {
        matches!(self.status, "error" | "failed")
    }

    fn title(&self) -> String {
        if self.failed()
            && self.recorded_title.is_none()
            && Action::from_tool(self.name) == Action::Command
        {
            return self
                .detail
                .and_then(|s| s.lines().next())
                .filter(|s| !s.is_empty())
                .map_or_else(
                    || "Command failed".into(),
                    |line| format!("Failed to run {line}"),
                );
        }
        let label = self
            .recorded_title
            .map_or_else(|| self.words(), str::to_owned);
        // Put the outcome before long arguments so it stays visible.
        match self.status {
            "error" | "failed" => format!("Failed · {label}"),
            "interrupted" => format!("Stopped · {label}"),
            _ => label,
        }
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
        if self.kind == StepKind::Thought {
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
        if let Some(file) = self.recorded_file() {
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
        }
    }
}

fn summary(steps: &[Step<'_>]) -> String {
    let mut counts: Vec<(Action, usize)> = Vec::new();
    let mut failed = 0;
    let mut stopped = 0;
    for step in steps.iter().filter(|step| step.kind == StepKind::Tool) {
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

fn saved_summary(steps: &[Step<'_>]) -> String {
    let mut tools = steps.iter().filter(|step| step.kind == StepKind::Tool);
    if let Some(first) = tools.next() {
        if tools.next().is_none() {
            return first.title();
        }
        if steps
            .iter()
            .filter(|step| step.kind == StepKind::Tool)
            .all(|step| step.recorded_title.is_some() && !step.failed())
        {
            return format!("{} Steps", steps.len());
        }
        return summary(steps);
    }
    if steps.iter().any(|step| step.kind == StepKind::Progress) {
        return "Progress Updates".into();
    }
    if steps.iter().any(|step| step.detail.is_some()) {
        return "Thought it through".into();
    }
    let duration = steps
        .iter()
        .filter_map(|step| step.duration_ms)
        .fold(0u64, u64::saturating_add);
    format!("Thought for {}s", duration.div_ceil(1000))
}

fn thought_preview(text: &str) -> String {
    let plain = text.replace(['*', '_', '`', '#', '>'], "");
    let text = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let sentence = text
        .split_inclusive(['.', '!', '?'])
        .scan(0, |offset, part| {
            *offset += part.len();
            Some((*offset, part))
        })
        .find(|(end, part)| {
            part.ends_with(['.', '!', '?'])
                && text
                    .get(*end..)
                    .is_some_and(|tail| tail.is_empty() || tail.starts_with(' '))
        })
        .map_or(text.as_str(), |(end, _)| &text[..end]);
    if let Some((end, _)) = sentence.char_indices().nth(110) {
        let end = sentence[..end]
            .char_indices()
            .nth(107)
            .map_or(end, |(i, _)| i);
        format!("{}…", sentence[..end].trim_end())
    } else {
        sentence.to_owned()
    }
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
                        kind: if row.title == "Thinking" {
                            StepKind::Thought
                        } else {
                            StepKind::Tool
                        },
                        recorded_title: None,
                        duration_ms: None,
                        paths: Vec::new(),
                    };
                    trail = trail.children(self.step_rows(
                        &key,
                        &[step],
                        Trail::Current { working: false },
                        cx,
                    ));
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

    pub(super) fn saved_steps(
        &self,
        message: &ChatMessage,
        reply: SavedReply<'_>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let rows = message
            .details
            .get("workTrail")
            .and_then(|v| v.as_array())
            .map_or(&[][..], Vec::as_slice);
        let mut ordered = rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let kind = match row["kind"].as_str()? {
                    "tool" => StepKind::Tool,
                    "thinking" => StepKind::Thought,
                    "progress" | "command" => StepKind::Progress,
                    _ => return None,
                };
                let text = row["text"]
                    .as_str()
                    .map(str::trim)
                    .filter(|text| !text.is_empty());
                let phase = row["phase"].as_str().unwrap_or("complete");
                let duration_ms = row["durationMs"].as_u64();
                let detail = match kind {
                    StepKind::Thought => row["detail"]
                        .as_str()
                        .map(str::trim)
                        .filter(|detail| !detail.is_empty())
                        .or(text),
                    StepKind::Progress => Some(text?),
                    StepKind::Tool => row["detail"].as_str(),
                };
                if kind == StepKind::Thought
                    && detail.is_none()
                    && duration_ms.unwrap_or_default() == 0
                    && !matches!(phase, "queued" | "running" | "streaming")
                {
                    return None;
                }
                Some((
                    row["order"].as_u64().unwrap_or(index as u64),
                    Step {
                        id: row["id"].as_str(),
                        name: row["toolName"].as_str().unwrap_or(""),
                        detail,
                        status: phase,
                        kind,
                        recorded_title: row["recordedTitle"].as_str(),
                        duration_ms,
                        paths: row["paths"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|v| v.as_str())
                            .collect(),
                    },
                ))
            })
            .collect::<Vec<_>>();
        if !reply.progress.is_empty() {
            ordered.extend(reply.progress.into_iter().map(|(order, text)| {
                (
                    order,
                    Step {
                        id: None,
                        name: "",
                        detail: Some(text),
                        status: "complete",
                        kind: StepKind::Progress,
                        recorded_title: None,
                        duration_ms: None,
                        paths: Vec::new(),
                    },
                )
            }));
            ordered.sort_by_key(|(order, _)| *order);
        }
        let steps = ordered
            .into_iter()
            .map(|(_, step)| step)
            .collect::<Vec<_>>();
        self.step_rows(
            &message.id,
            &steps,
            Trail::Saved {
                has_reply: !message.content.trim().is_empty(),
            },
            cx,
        )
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
            .map(|tool| Step {
                id: Some(&tool.id),
                name: &tool.name,
                detail: tool.detail.as_deref(),
                status: &tool.status,
                kind: if tool.name == "Thinking" {
                    StepKind::Thought
                } else {
                    StepKind::Tool
                },
                recorded_title: (turn.interaction.is_some()
                    && turn.native_question.is_some()
                    && matches!(tool.status.as_str(), "running" | "start" | "delta")
                    && matches!(tool.name.as_str(), "Agent" | "Task"))
                .then_some("Waiting for an answer"),
                duration_ms: tool.duration_ms,
                paths: tool.paths.iter().map(String::as_str).collect(),
            })
            .collect::<Vec<_>>();
        let message = turn.assistant_message_id();
        let busy = !turn.status.is_terminal();
        self.step_rows(
            &message,
            &steps,
            Trail::Current {
                working: busy && turn.reply.is_empty() && turn.interaction.is_none(),
            },
            cx,
        )
        .map(|rows| turn_steps(&message, rows, busy))
    }

    fn step_rows(
        &self,
        message: &str,
        steps: &[Step<'_>],
        trail: Trail,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if steps.is_empty() {
            return None;
        }
        let key = format!("{message}-steps");
        let running = matches!(trail, Trail::Current { working: true });
        let tool_steps = steps
            .iter()
            .filter(|step| step.kind == StepKind::Tool)
            .count();
        let show_progress = matches!(trail, Trail::Saved { has_reply: false })
            && steps.iter().any(|step| step.kind == StepKind::Progress);
        let group_label = match trail {
            Trail::Saved { .. } if steps.len() > 1 && (!show_progress || tool_steps > 1) => {
                Some(saved_summary(steps))
            }
            Trail::Current { working: false } if tool_steps > 1 => Some(summary(steps)),
            _ => None,
        };
        let open =
            group_label.is_none() || (self.chat.expanded_steps.contains(&key) ^ show_progress);
        let ui = crate::appearance::ui();
        let mut list = div().flex().flex_col().gap(SPACE_6).pb(SPACE_10);
        if let Some(label) = group_label {
            let chevron = crate::motion::chat::StepChevron {
                id: SharedString::from(format!("{key}-chevron")).into(),
                open,
                duration: 200,
            };
            list = list.child(
                crate::views::row().child(
                    crate::semantics::Description::new(
                        SharedString::from(key.clone()),
                        accesskit::Role::Button,
                        label.clone(),
                    )
                    .properties(move |node| node.set_expanded(open))
                    .press(
                        WorkSteps::summary(
                            ui,
                            SharedString::from(key.clone()),
                            label,
                            steps
                                .iter()
                                .find(|step| step.kind == StepKind::Tool)
                                .map_or("sparkle", |step| Action::from_tool(step.name).icon()),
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
        let mut fold = div().flex().flex_col().gap(SPACE_3);
        for (index, step) in steps.iter().enumerate().filter(|_| open) {
            let key = step.id.map_or_else(
                || format!("{message}-step-{index}"),
                |id| format!("{message}-step-{id}"),
            );
            if step.kind == StepKind::Progress
                && let Some(text) = step.detail
            {
                fold = fold.child(crate::semantics::text(
                    SharedString::from(key),
                    text,
                    caption(text.to_owned()),
                ));
                continue;
            }
            let step_label = |text: String| -> gpui::AnyElement {
                if running && step.running() {
                    crate::motion::chat::Shimmer {
                        id: SharedString::from(format!("{key}-shimmer")).into(),
                        label: text.into(),
                    }
                    .into_any_element()
                } else {
                    WorkSteps::label(ui, text)
                        .when(step.failed(), |line| line.text_color(ui.palette.danger))
                        .when(step.kind == StepKind::Thought, |line| {
                            line.text_color(ui.palette.muted)
                        })
                        .into_any_element()
                }
            };
            let mut item = div().flex().items_center().flex_wrap().gap(SPACE_6);
            let mut expanded_detail = None;
            let label = step.title();
            let detail = step
                .detail
                .filter(|detail| !detail.is_empty() && step.recorded_path() != Some(*detail));
            let read_file = Action::from_tool(step.name) == Action::Read
                && step.recorded_path().is_some()
                && !step.failed()
                && step.status != "interrupted";
            let folder = self.nav.folder.as_ref();
            let files = step
                .paths
                .iter()
                .copied()
                .chain(step.recorded_path().filter(|_| step.paths.is_empty()))
                .filter_map(|path| rooted_work_file(folder?, path));
            let mut file_links = div().flex().flex_wrap().min_w_0().max_w_full().gap(SPACE_4);
            let mut has_links = false;
            for (index, file) in files.enumerate() {
                has_links = true;
                let path = Path::new(&file.path);
                let title = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&file.path);
                let title = if !read_file
                    && !step.failed()
                    && step.status != "interrupted"
                    && detail.is_none()
                    && step.recorded_path().is_some()
                {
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
            let saved = matches!(trail, Trail::Saved { .. });
            let file_links = has_links.then_some(file_links);
            if let Some(detail) = detail {
                let open = self.chat.expanded_steps.contains(&key);
                let label = if saved && step.kind == StepKind::Thought {
                    if open {
                        "Thought".into()
                    } else {
                        format!("Thought · {}", thought_preview(detail))
                    }
                } else {
                    label
                };
                let id = SharedString::from(key.clone());
                let disclosure = crate::motion::chat::StepChevron {
                    id: SharedString::from(format!("{key}-chevron")).into(),
                    open,
                    duration: 180,
                };
                let toggle = key.clone();
                item = item.child(
                    crate::semantics::Description::new(
                        id.clone(),
                        accesskit::Role::Button,
                        label.clone(),
                    )
                    .properties(move |node| node.set_expanded(open))
                    .press(
                        WorkSteps::disclosure(ui, id, step_label(label), disclosure),
                        cx.listener(move |v, _, _, cx| v.toggle_step(&toggle, cx)),
                    )
                    .inset_focus(),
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
                            .mt(SPACE_4)
                            .gap(SPACE_4)
                            .p(SPACE_8)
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
                let verb = crate::semantics::text(
                    SharedString::from(key.clone()),
                    verb,
                    step_label(verb.into()),
                );
                item = item.child(verb);
            } else if !has_links
                || step.recorded_path().is_none()
                || step.failed()
                || step.status == "interrupted"
            {
                item = item.child(crate::semantics::text(
                    SharedString::from(key.to_owned()),
                    label.clone(),
                    step_label(label),
                ));
            }
            let item = WorkSteps::line(
                ui,
                if step.kind == StepKind::Thought {
                    "sparkle"
                } else {
                    Action::from_tool(step.name).icon()
                },
                crate::views::column()
                    .child(item.children(file_links))
                    .children(expanded_detail),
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
    pub(super) fn reply_files(
        &mut self,
        index: usize,
        available: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let folder = self.nav.folder.as_ref()?;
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
            .mt(SPACE_10)
            .w_full()
            .min_w_0()
            .gap(SPACE_6)
            .when(files.len() > 1, |list| {
                list.child(caption("Files from this reply"))
            })
            .children(
                files
                    .iter()
                    .take(if all { files.len() } else { 5 })
                    .enumerate()
                    .map(|(i, entry)| {
                        let action = if entry.action == Action::Write {
                            "Saved"
                        } else {
                            "Edited"
                        };
                        self.work_file_button(
                            (SharedString::from(key.clone()), i),
                            entry.file.clone(),
                            Some((action, available)),
                            cx,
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
