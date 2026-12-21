use super::*;
use crate::controls::Button;
use amplefile_desktop::ui::{ChildChatRow, tokens::*};
use amplefile_engine::ChildChat;
use gpui::{Div, SharedString, div};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Attention {
    Question,
    Working,
}

#[derive(Default)]
pub struct Branches {
    pub rows: Vec<ChildChat>,
    pub expanded: HashSet<(String, String)>,
    pub show_all: bool,
    pub motion: crate::motion::BranchMotion,
    pub watcher: Option<gpui::Task<()>>,
}

impl Branches {
    pub fn find(&self, folder: &str, id: &str) -> Option<&ChildChat> {
        self.rows
            .iter()
            .find(|c| c.folder == folder && c.chat == id)
    }
    // A provider can nest native children under another delegated Chat.
    // Load the first Chat with a portable log and remember its top-level
    // ancestor for the next visit. A malformed cycle must not replace the
    // current conversation or trap the UI thread.
    pub fn lineage<'a>(&'a self, folder: &str, id: &'a str) -> Option<(&'a str, &'a str)> {
        let (mut log, mut root) = (id, id);
        let mut in_native = true;
        let mut seen = HashSet::new();
        while let Some(child) = self.find(folder, root) {
            if !seen.insert(root) {
                return None;
            }
            root = &child.parent;
            in_native &= child.native.is_some();
            if in_native {
                log = root;
            }
        }
        Some((log, root))
    }
    pub fn children<'a>(
        &'a self,
        folder: &'a str,
        parent: &'a str,
    ) -> impl Iterator<Item = &'a ChildChat> {
        self.rows
            .iter()
            .filter(move |c| c.folder == folder && c.parent == parent)
    }
    pub fn attention(&self, folder: &str, parent: &str) -> Option<Attention> {
        let mut work = vec![parent];
        let mut seen = HashSet::new();
        let mut working = false;
        while let Some(parent) = work.pop() {
            if !seen.insert(parent) {
                continue;
            }
            for row in self
                .rows
                .iter()
                .filter(|c| c.folder == folder && c.parent == parent)
            {
                if row.status == "Question" {
                    return Some(Attention::Question);
                }
                working |= matches!(row.status.as_str(), "Waiting" | "Starting" | "Working");
                work.push(&row.chat);
            }
        }
        working.then_some(Attention::Working)
    }

    fn status<'a>(&self, child: &'a ChildChat) -> &'a str {
        if child.status == "Question"
            || self.attention(&child.folder, &child.chat) == Some(Attention::Question)
        {
            "Question"
        } else {
            &child.status
        }
    }
    pub fn visible<'a>(
        &'a self,
        folder: &str,
        root: &str,
    ) -> impl Iterator<Item = (usize, &'a ChildChat)> {
        self.sidebar_rows(folder, root, None)
            .into_iter()
            .map(|r| (r.depth, r.child))
    }

    pub fn sidebar_rows<'a>(
        &'a self,
        folder: &str,
        root: &str,
        now: Option<std::time::Instant>,
    ) -> Vec<SidebarBranch<'a>> {
        let expansion = |parent: &str| {
            let key = (folder.to_owned(), parent.to_owned());
            let open = self.expanded.contains(&key);
            (
                open,
                now.map_or(u8::from(open) as f32, |time| {
                    self.motion.fraction(&key, open, time)
                }),
            )
        };
        let (open, fraction) = expansion(root);
        let mut rows = Vec::new();
        let mut stack = Vec::new();
        if fraction > 0. {
            stack.extend(
                self.rows
                    .iter()
                    .rev()
                    .filter(|c| c.folder == folder && c.parent == root)
                    .map(|c| SidebarBranch {
                        depth: 1,
                        child: c,
                        fraction,
                        interactive: open,
                    }),
            );
        }
        let mut emitted = HashSet::from([root]);
        while let Some(row) = stack.pop() {
            if !emitted.insert(row.child.chat.as_str()) {
                continue;
            }
            let (open, fraction) = expansion(&row.child.chat);
            if fraction > 0. {
                stack.extend(
                    self.rows
                        .iter()
                        .rev()
                        .filter(|c| c.folder == folder && c.parent == row.child.chat)
                        .map(|c| SidebarBranch {
                            depth: row.depth + 1,
                            child: c,
                            fraction: row.fraction * fraction,
                            interactive: row.interactive && open,
                        }),
                );
            }
            rows.push(row);
        }
        rows
    }
}

pub struct SidebarBranch<'a> {
    pub depth: usize,
    pub child: &'a ChildChat,
    pub fraction: f32,
    pub interactive: bool,
}

impl FileManager {
    pub fn sync_native_children(
        &mut self,
        turn: &amplefile_engine::TurnRecord,
        cx: &mut Context<Self>,
    ) {
        let folder = turn
            .connected_folder_id
            .as_deref()
            .unwrap_or(crate::agent::SCOPE);
        let mut changed = false;
        for node in &turn.native_children {
            let row = node.summary(turn, folder);
            if let Some(old) = self
                .chat
                .branches
                .rows
                .iter_mut()
                .find(|old| old.folder == folder && old.chat == row.chat)
            {
                if *old != row {
                    *old = row;
                    changed = true;
                }
            } else {
                self.chat.branches.rows.push(row);
                changed = true;
            }
        }
        if changed {
            self.invalidate_agent_history(cx);
        }
    }

    pub fn toggle_branch(&mut self, folder: &str, id: &str, cx: &mut Context<Self>) {
        let key = (folder.to_owned(), id.to_owned());
        let open = !self.chat.branches.expanded.remove(&key);
        self.chat.branches.motion.toggle(&key, open);
        if open {
            self.chat.branches.expanded.insert(key);
        }
        cx.notify();
    }
    pub fn branch_toggle(
        &self,
        folder: &str,
        id: &str,
        title: &str,
        now: std::time::Instant,
        cx: &Context<Self>,
    ) -> Option<Button> {
        let branches = &self.chat.branches;
        branches.children(folder, id).next()?;
        let key = (folder.to_owned(), id.to_owned());
        let open = branches.expanded.contains(&key);
        let fraction = branches.motion.fraction(&key, open, now);
        let label = format!(
            "{} child Chats of {title}",
            if open { "Hide" } else { "Show" }
        );
        Some(
            Button::new(SharedString::from(format!("branch-{}-{}", folder, id)))
                .accessible_as(accesskit::Role::Button, label.clone())
                .ghost()
                .compact()
                .w(SPACE_20)
                .child(crate::motion::disclosure_chevron(fraction))
                .tooltip(label)
                .on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    v.toggle_branch(&key.0, &key.1, cx)
                })),
        )
    }
    pub fn selected_child(&self) -> Option<&ChildChat> {
        self.chat
            .child
            .as_ref()
            .map(|c| self.chat.branches.find(&c.folder, &c.chat).unwrap_or(c))
    }
    pub fn parent_chat_title(&self, child: &ChildChat) -> String {
        self.chat
            .branches
            .find(&child.folder, &child.parent)
            .map(|c| c.title.clone())
            .or_else(|| {
                self.chat
                    .chats
                    .iter()
                    .find(|c| c.id == child.parent)
                    .map(|c| c.title.clone())
            })
            .unwrap_or_else(|| "Parent Chat".into())
    }
    pub fn chat_back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(child) = self.chat.child.clone() {
            self.open_chat(child.parent, w, cx)
        } else {
            self.show_folder_panel(self.chat.return_to_history, w, cx)
        }
    }
    pub(super) fn child_question(
        &self,
        turn: &amplefile_engine::TurnRecord,
        cx: &Context<Self>,
    ) -> Option<Button> {
        if turn.status.is_terminal() || turn.interaction.is_none() {
            return None;
        }
        let key = turn.native_question.as_deref()?;
        let folder = turn
            .connected_folder_id
            .as_deref()
            .unwrap_or(crate::agent::SCOPE);
        let child = self.chat.branches.rows.iter().find(|child| {
            child.folder == folder
                && child
                    .native
                    .as_ref()
                    .is_some_and(|(task, id)| *task == turn.request.id && id == key)
        })?;
        let id = child.chat.clone();
        Some(
            Button::new(SharedString::from(format!("view-question-{id}")))
                .compact()
                .primary()
                .label("View Question")
                .accessible()
                .tooltip(child.title.clone())
                .on_click(cx.listener(move |view, _, w, cx| view.open_chat(id.clone(), w, cx))),
        )
    }

    pub fn child_links(
        &self,
        turn: Option<Uuid>,
        cx: &Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let folder = if self.agent {
            crate::agent::SCOPE
        } else {
            &self.nav.folder.as_ref()?.id
        };
        let parent = self
            .chat
            .child
            .as_ref()
            .map_or(self.chat.id.as_str(), |c| c.chat.as_str());
        let ui = crate::appearance::ui();
        let mut list = div()
            .id("child-chat-links")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .max_h(CHILD_LINKS_HEIGHT)
            .overflow_y_scroll();
        let mut found = false;
        for child in self
            .chat
            .branches
            .children(folder, parent)
            .filter(|child| turn.is_none_or(|turn| child.parent_task == Some(turn)))
        {
            found = true;
            let id = child.chat.clone();
            let label = format!("{} · {}", child.title, self.child_meta(child));
            let control = SharedString::from(format!("child-link-{id}"));
            list = list.child(
                crate::semantics::Description::new(
                    control.clone(),
                    accesskit::Role::Button,
                    label.clone(),
                )
                .press(
                    ChildChatRow::render(
                        ui,
                        control,
                        child.title.clone(),
                        child.model.as_deref().map_or_else(
                            || child.harness.label().to_owned(),
                            |model| format!("{} · {model}", child.harness.label()),
                        ),
                        self.chat.branches.status(child).to_owned(),
                        child_elapsed(child).map(SharedString::from),
                    ),
                    cx.listener(move |v, _, w, cx| v.open_chat(id.clone(), w, cx)),
                ),
            );
        }
        found.then_some(list)
    }
    pub(super) fn child_breadcrumb(
        &self,
        parent: String,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        crate::semantics::Description::new(
            "back-from-child",
            accesskit::Role::Button,
            format!("Back to {parent}"),
        )
        .press(
            ChildChatRow::breadcrumb(crate::appearance::ui(), "back-from-child", parent),
            cx.listener(|v, _, w, cx| v.chat_back(w, cx)),
        )
    }

    pub(super) fn child_status(&self, child: &ChildChat) -> impl IntoElement + use<> {
        use gpui::AnimationExt;
        let label = self.child_meta(child);
        let state = self.chat.branches.status(child);
        let dot = (state == "Working").then(|| {
            let color = gpui::rgb(crate::appearance::theme::SIDEBAR_WORKING_DOT);
            let dot = div()
                .size(if self.agent { SPACE_7 } else { SPACE_6 })
                .flex_shrink_0()
                .rounded(RADIUS_CAPSULE)
                .bg(color);
            if crate::appearance::reduce_motion() {
                return dot
                    .opacity(if crate::appearance::system_reduce_motion() {
                        0.8
                    } else {
                        1.
                    })
                    .into_any_element();
            }
            dot.with_animation(
                SharedString::from(format!("child-activity-{}", child.chat)),
                gpui::Animation::new(std::time::Duration::from_millis(1600)).repeat(),
                move |dot, t| {
                    let amount = crate::motion::activity_pulse(t);
                    dot.opacity(0.38 + 0.62 * amount)
                        .shadow(vec![gpui::BoxShadow {
                            color: gpui::Rgba {
                                a: 0.2 * amount,
                                ..color
                            }
                            .into(),
                            offset: gpui::Point::default(),
                            blur_radius: gpui::Pixels::ZERO,
                            spread_radius: SPACE_3 * amount,
                        }])
                        .paint_transform(gpui::PaintTransform::new(
                            0.8 + 0.2 * amount,
                            gpui::Point::default(),
                            gpui::point(0.5, 0.5),
                        ))
                },
            )
            .into_any_element()
        });
        let ui = crate::appearance::ui();
        let detail = child.model.as_deref().map_or_else(
            || child.harness.label().to_owned(),
            |model| format!("{} · {model}", child.harness.label()),
        );
        crate::semantics::text(
            "child-chat-status",
            label,
            crate::views::row()
                .w_full()
                .min_w_0()
                .gap(SPACE_5)
                .children(dot)
                .child(
                    crate::views::caption(state.to_owned())
                        .flex_none()
                        .when(state == "Question", |label| {
                            label.text_color(ui.palette.link)
                        }),
                )
                .child(crate::views::caption("·").flex_none())
                .child(
                    ui.hinted_label("child-model", detail, Text::Compact)
                        .text_color(ui.palette.muted),
                )
                .children(
                    child_elapsed(child)
                        .map(|time| crate::views::caption(format!("· {time}")).flex_none()),
                ),
        )
    }

    pub fn child_meta(&self, child: &ChildChat) -> String {
        let elapsed = child_elapsed(child);
        [
            Some(self.chat.branches.status(child)),
            Some(child.harness.label()),
            child.model.as_deref(),
            elapsed.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

fn child_elapsed(child: &ChildChat) -> Option<String> {
    let end = child.ended.or_else(|| {
        matches!(
            child.status.as_str(),
            "Starting" | "Working" | "Waiting" | "Question"
        )
        .then(|| chrono::Utc::now().timestamp_millis().max(0) as u64)
    })?;
    let seconds = end.saturating_sub(child.started) / 1000;
    Some(if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}m {}s", seconds / 60, seconds % 60)
    })
}

use crate::menus::{PopupMenu, PopupMenuItem};
use std::rc::Rc;

pub fn chat_menu(
    mut menu: PopupMenu,
    v: gpui::WeakEntity<FileManager>,
    w: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(owner) = v.upgrade() else {
        return menu;
    };
    let manager = owner.read(cx);
    let Some((_, scope)) = manager.chat_context() else {
        return menu;
    };
    let branches = manager
        .chat
        .branches
        .rows
        .iter()
        .filter(|c| c.folder == scope)
        .cloned()
        .collect::<Vec<_>>();
    let roots = manager
        .chat
        .chats
        .iter()
        .filter(|c| !branches.iter().any(|child| child.chat == c.id))
        .map(|c| {
            let status = manager
                .sidebar
                .chats
                .iter()
                .find(|record| record.folder.id == scope && record.chat.id == c.id)
                .and_then(|record| manager.chat_status(record));
            let status = if c.archived_at.is_some() {
                Some(crate::sidebar_chats::Status::Archived)
            } else {
                status
            };
            let title = status.map_or_else(
                || c.title.clone(),
                |status| format!("{} · {}", c.title, status.label()),
            );
            (c.id.clone(), title)
        })
        .collect::<Vec<_>>();
    menu = menu.chat_list();
    let selected = manager
        .chat
        .child
        .as_ref()
        .map_or_else(|| manager.chat.id.clone(), |c| c.chat.clone());
    let chats = Rc::new(ChatMenu {
        view: v,
        branches,
        selected,
    });
    for root in roots {
        menu = chats.entry(menu, root, &[], w, cx);
    }
    menu
}
struct ChatMenu {
    view: gpui::WeakEntity<FileManager>,
    branches: Vec<ChildChat>,
    selected: String,
}

impl ChatMenu {
    fn entry(
        self: &Rc<Self>,
        menu: PopupMenu,
        (id, title): (String, String),
        parents: &[String],
        w: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let view = self.view.clone();
        let key = id.clone();
        let checked = self.selected == id;
        let item = move |label: String| {
            let owner = view.clone();
            let key = key.clone();
            PopupMenuItem::new(label)
                .radio(checked)
                .on_click(move |_, w, cx| {
                    let _ = owner.update(cx, |v, cx| v.open_chat(key.clone(), w, cx));
                })
        };
        let children = self
            .branches
            .iter()
            .filter(|c| c.parent == id && !parents.contains(&c.chat) && c.chat != id)
            .map(|c| (c.chat.clone(), c.title.clone()))
            .collect::<Vec<_>>();
        if children.is_empty() {
            return menu.entry(item(title));
        }
        let chats = self.clone();
        let mut path = parents.to_vec();
        path.push(id);
        menu.chat_branch(title, w, cx, move |mut menu, w, cx| {
            menu = menu.entry(item("Open This Chat".into()));
            for child in &children {
                menu = chats.entry(menu, child.clone(), &path, w, cx);
            }
            menu
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(parent: &str, id: &str, status: &str) -> ChildChat {
        ChildChat {
            folder: "festival".into(),
            parent: parent.into(),
            chat: id.into(),
            title: id.into(),
            harness: amplefile_engine::Harness::ClaudeCode,
            model: None,
            status: status.into(),
            started: 0,
            ended: None,
            native: Some((Uuid::nil(), id.into())),
            parent_task: None,
        }
    }

    #[test]
    fn nested_question_wins_over_busy_siblings_only_in_its_own_folder() {
        let mut branches = Branches::default();
        let mut elsewhere = child("root", "one", "Question");
        elsewhere.folder = "other".into();
        branches.rows = vec![
            elsewhere,
            child("root", "one", "Working"),
            child("one", "two", "Question"),
            child("root", "three", "Working"),
        ];
        assert_eq!(
            branches.attention("festival", "root"),
            Some(Attention::Question)
        );
        assert_eq!(branches.status(&branches.rows[1]), "Question");
        assert_eq!(branches.status(&branches.rows[3]), "Working");
        branches.rows[2].status = "Done".into();
        assert_eq!(
            branches.attention("festival", "root"),
            Some(Attention::Working)
        );
        assert_eq!(
            branches.attention("other", "root"),
            Some(Attention::Question)
        );
        assert_eq!(branches.attention("unknown", "root"), None);
    }

    #[test]
    fn native_children_open_the_nearest_log_and_remember_the_root() {
        let mut branches = Branches::default();
        let mut delegated = child("root", "delegated", "Done");
        delegated.native = None;
        branches.rows = vec![
            delegated,
            child("delegated", "first", "Done"),
            child("first", "nested", "Done"),
        ];
        assert_eq!(
            branches.lineage("festival", "nested"),
            Some(("delegated", "root"))
        );
        assert_eq!(
            branches.lineage("festival", "delegated"),
            Some(("delegated", "root"))
        );
        assert_eq!(
            branches.lineage("other", "nested"),
            Some(("nested", "nested"))
        );
        assert_eq!(branches.lineage("festival", "root"), Some(("root", "root")));
    }

    #[test]
    fn a_cycle_never_repeats_the_root_or_loads_the_wrong_conversation() {
        let mut branches = Branches {
            rows: vec![child("one", "two", "Done"), child("two", "one", "Done")],
            ..Default::default()
        };
        for id in ["one", "two"] {
            branches.expanded.insert(("festival".into(), id.into()));
        }
        assert_eq!(
            branches
                .visible("festival", "one")
                .map(|(d, c)| (d, c.chat.as_str()))
                .collect::<Vec<_>>(),
            vec![(1, "two")]
        );
        assert!(branches.lineage("festival", "one").is_none());
        assert_eq!(branches.attention("festival", "one"), None);
    }
}
