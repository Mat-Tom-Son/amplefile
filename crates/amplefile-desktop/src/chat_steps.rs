use super::*;
use crate::appearance::theme::Color;
use crate::{appearance::rgb, controls::Button, views::caption};
use amplefile_core::ChatMessage;
use amplefile_engine::TurnRecord;
use gpui::{Div, SharedString, div};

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
            "edit" | "filechange" | "apply_patch" | "multiedit" => Self::Edit,
            "bash" | "commandexecution" | "shell" | "executing" => Self::Command,
            "grep" | "find" | "search" | "websearch" | "glob" => Self::Search,
            _ => Self::Other,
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
    name: &'a str,
    detail: Option<&'a str>,
    status: &'a str,
    reasoning: bool,
}

impl Step<'_> {
    fn recorded_file(&self) -> Option<&str> {
        if !matches!(Action::from_tool(self.name), Action::Read | Action::Write) {
            return None;
        }
        let path = self.detail?.trim();
        path.rsplit(['/', '\\'])
            .next()
            .filter(|name| !name.is_empty() && !name.contains('\n'))
    }

    fn words(&self) -> String {
        if self.reasoning {
            return if self.status == "running" {
                "Thinking…"
            } else {
                "Thought"
            }
            .into();
        }
        let action = Action::from_tool(self.name);
        let running = matches!(self.status, "running" | "start" | "delta");
        let mut label = if let Some(file) = self.recorded_file() {
            let verb = match (action, running) {
                (Action::Read, true) => "Reading",
                (Action::Read, false) => "Read",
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
                    name: row["toolName"].as_str().unwrap_or(kind),
                    detail: row["detail"]
                        .as_str()
                        .or_else(|| (kind == "thinking").then(|| row["text"].as_str()).flatten()),
                    status: row["phase"].as_str().unwrap_or("complete"),
                    reasoning: kind == "thinking",
                })
            })
            .collect::<Vec<_>>();
        self.step_rows(&message.id, &steps, false, cx)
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
                name: &tool.name,
                detail: tool.detail.as_deref(),
                status: &tool.status,
                reasoning: tool.name == "Thinking",
            })
            .collect::<Vec<_>>();
        self.step_rows(
            &turn.assistant_message_id(),
            &steps,
            !turn.status.is_terminal() && turn.reply.is_empty(),
            cx,
        )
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
        let mut list = div().flex().flex_col().gap(px(3.));
        if grouped {
            let label = format!("{}  {}", if expanded { "⌄" } else { "›" }, summary(steps));
            list = list.child(
                Button::new(SharedString::from(key.clone()))
                    .compact()
                    .ghost()
                    .accessible_as(accesskit::Role::Button, summary(steps))
                    .accessible_properties(move |node| node.set_expanded(expanded))
                    .child(caption(label).truncate())
                    .on_click(cx.listener(move |v, _, _, cx| v.toggle_step(&key, cx))),
            );
        }
        if grouped && !expanded {
            return Some(list);
        }
        for (index, step) in steps.iter().enumerate() {
            let key = format!("{message}-step-{index}");
            let label = step.words();
            if let Some(detail) = step.detail.filter(|_| step.recorded_file().is_none()) {
                let open = self.chat.expanded_steps.contains(&key);
                list = list.child(
                    Button::new(SharedString::from(key.clone()))
                        .compact()
                        .ghost()
                        .accessible_as(accesskit::Role::Button, label.clone())
                        .accessible_properties(move |node| node.set_expanded(open))
                        .child(caption(label).truncate())
                        .on_click(cx.listener(move |v, _, _, cx| v.toggle_step(&key, cx))),
                );
                if open {
                    let heading = match Action::from_tool(step.name) {
                        Action::Command => Some("Recorded Command"),
                        Action::Edit => Some("Captured when this edit completed."),
                        _ => None,
                    };
                    list = list.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .p(px(6.))
                            .rounded(px(5.))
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
                                    .text_size(px(12.))
                                    .child(detail.to_owned()),
                            )),
                    );
                }
            } else {
                list = list.child(crate::semantics::text(
                    SharedString::from(key),
                    label.clone(),
                    caption(label),
                ));
            }
        }
        Some(list)
    }

    fn toggle_step(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.chat.expanded_steps.remove(key) {
            self.chat.expanded_steps.insert(key.into());
        }
        cx.notify();
    }
}
