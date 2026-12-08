use super::*;
use crate::controls::Button;
use amplefile_engine::ChildChat;
use gpui::{Div, SharedString, div};
use std::collections::HashSet;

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
    pub fn children<'a>(
        &'a self,
        folder: &'a str,
        parent: &'a str,
    ) -> impl Iterator<Item = &'a ChildChat> {
        self.rows
            .iter()
            .filter(move |c| c.folder == folder && c.parent == parent)
    }
    pub fn attention(&self, folder: &str, parent: &str) -> Option<&'static str> {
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
                    return Some("Question · ");
                }
                working |= matches!(row.status.as_str(), "Waiting" | "Starting" | "Working");
                work.push(&row.chat);
            }
        }
        working.then_some("Working · ")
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
        let mut emitted = HashSet::new();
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
    pub fn sync_native_children(&mut self, turn: &amplefile_engine::TurnRecord) {
        let folder = turn
            .connected_folder_id
            .as_deref()
            .unwrap_or(crate::agent::SCOPE);
        let mut changed = false;
        for node in &turn.native_children {
            let row = node.summary(turn, folder);
            if let Some(old) = self
                .extras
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
                self.extras.branches.rows.push(row);
                changed = true;
            }
        }
        if changed {
            self.invalidate_agent_history();
        }
    }

    pub fn toggle_branch(&mut self, folder: &str, id: &str, cx: &mut Context<Self>) {
        let key = (folder.to_owned(), id.to_owned());
        let open = !self.extras.branches.expanded.remove(&key);
        self.extras.branches.motion.toggle(&key, open);
        if open {
            self.extras.branches.expanded.insert(key);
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
        let branches = &self.extras.branches;
        if branches.children(folder, id).next().is_none() {
            return None;
        }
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
                .w(px(20.))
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
            .map(|c| self.extras.branches.find(&c.folder, &c.chat).unwrap_or(c))
    }
    pub fn parent_chat_title(&self, child: &ChildChat) -> String {
        self.extras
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
    pub fn child_links(
        &self,
        turn: Option<Uuid>,
        cx: &Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let folder = if self.agent {
            crate::agent::SCOPE
        } else {
            &self.folder.as_ref()?.id
        };
        let parent = self
            .chat
            .child
            .as_ref()
            .map_or(self.chat.id.as_str(), |c| c.chat.as_str());
        let mut list = div()
            .id("child-chat-links")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .max_h(px(130.))
            .overflow_y_scroll()
            .px(px(8.));
        let mut found = false;
        for child in self
            .extras
            .branches
            .children(folder, parent)
            .filter(|child| turn.is_none_or(|turn| child.parent_task == Some(turn)))
        {
            found = true;
            let id = child.chat.clone();
            let label = format!("{} · {}", child.title, self.child_meta(child));
            list = list.child(
                Button::new(SharedString::from(format!("child-link-{id}")))
                    .ghost()
                    .compact()
                    .w_full()
                    .justify_start()
                    .accessible_as(accesskit::Role::Button, label.clone())
                    .child(div().truncate().child(label))
                    .on_click(cx.listener(move |v, _, w, cx| v.open_chat(id.clone(), w, cx))),
            );
        }
        found.then_some(list)
    }
    pub fn child_meta(&self, child: &ChildChat) -> String {
        let end = child
            .ended
            .unwrap_or_else(|| chrono::Utc::now().timestamp_millis().max(0) as u64);
        let seconds = end.saturating_sub(child.started) / 1000;
        let elapsed = if seconds < 60 {
            format!("{seconds}s")
        } else {
            format!("{}m {}s", seconds / 60, seconds % 60)
        };
        [
            Some(child.status.as_str()),
            Some(child.harness.label()),
            child.model.as_deref(),
            Some(&elapsed),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }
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
    let branches = Rc::new(
        manager
            .extras
            .branches
            .rows
            .iter()
            .filter(|c| c.folder == scope)
            .cloned()
            .collect::<Vec<_>>(),
    );
    let roots = manager
        .chat
        .chats
        .iter()
        .filter(|c| !branches.iter().any(|child| child.chat == c.id))
        .map(|c| {
            let status = manager
                .extras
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
    let selected = manager
        .chat
        .child
        .as_ref()
        .map_or_else(|| manager.chat.id.clone(), |c| c.chat.clone());
    if !roots.is_empty() {
        menu = menu.separator();
    }
    for (id, title) in roots {
        menu = menu_entry(menu, &v, branches.clone(), id, title, &selected, &[], w, cx);
    }
    menu
}
fn menu_entry(
    menu: PopupMenu,
    v: &gpui::WeakEntity<FileManager>,
    rows: Rc<Vec<ChildChat>>,
    id: String,
    title: String,
    selected: &str,
    parents: &[String],
    w: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let view = v.clone();
    let key = id.clone();
    let label = title.clone();
    let checked = selected == id;
    let item = move || {
        let owner = view.clone();
        let key = key.clone();
        PopupMenuItem::new(label.clone())
            .radio(checked)
            .on_click(move |_, w, cx| {
                let _ = owner.update(cx, |v, cx| v.open_chat(key.clone(), w, cx));
            })
    };
    let children = rows
        .iter()
        .filter(|c| c.parent == id && !parents.contains(&c.chat) && c.chat != id)
        .map(|c| (c.chat.clone(), c.title.clone()))
        .collect::<Vec<_>>();
    if children.is_empty() {
        return menu.entry(item());
    }
    let v = v.clone();
    let selected = selected.to_owned();
    let mut path = parents.to_vec();
    path.push(id);
    menu.submenu(title, w, cx, move |mut menu, w, cx| {
        menu = menu.entry(item()).separator();
        for (chat, title) in &children {
            menu = menu_entry(
                menu,
                &v,
                rows.clone(),
                chat.clone(),
                title.clone(),
                &selected,
                &path,
                w,
                cx,
            );
        }
        menu
    })
}
