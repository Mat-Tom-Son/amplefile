use super::*;
use crate::appearance::theme::{SIDEBAR_UNREAD_REPLY_DOT, SIDEBAR_WORKING_DOT};
use gpui::{AnyElement, Task, rgb};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Activity {
    NewReply,
    Working,
}

impl Activity {
    fn from_chat(working: bool, archived: bool, unread: bool) -> Option<Self> {
        if working {
            Some(Self::Working)
        } else if !archived && unread {
            Some(Self::NewReply)
        } else {
            None
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::NewReply => "New Reply",
            Self::Working => "Working",
        }
    }

    pub(super) fn dot(self, folder: usize, working_opacity: f32) -> AnyElement {
        let (color, opacity) = match self {
            Self::NewReply => (SIDEBAR_UNREAD_REPLY_DOT, 1.),
            Self::Working => (SIDEBAR_WORKING_DOT, working_opacity),
        };
        row()
            .id(("folder-activity-tooltip", folder))
            .ml_auto()
            .flex_shrink_0()
            .size(px(12.))
            .justify_center()
            .tooltip(move |w, cx| Tooltip::new(self.label()).build(w, cx))
            .child(
                div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(rgb(color))
                    .opacity(opacity),
            )
            .into_any_element()
    }
}

#[derive(Default)]
pub(crate) struct FolderActivity {
    folders: HashMap<String, Activity>,
    working: bool,
    phase: usize,
    pulse: Option<Task<()>>,
}

impl FolderActivity {
    pub(super) fn get(&self, folder: &str) -> Option<Activity> {
        self.folders.get(folder).copied()
    }

    pub(super) fn opacity(&self) -> f32 {
        [1., 0.68, 0.38, 0.68][self.phase]
    }
}

impl FileManager {
    pub(crate) fn refresh_folder_activity(&mut self) {
        let mut folders = HashMap::new();
        for record in &self.extras.chats {
            if let Some(status) = Activity::from_chat(
                record.working,
                record.chat.archived_at.is_some(),
                self.extras.sidebar_chats.is_unread(record),
            ) {
                folders
                    .entry(record.folder.id.clone())
                    .and_modify(|current: &mut Activity| *current = (*current).max(status))
                    .or_insert(status);
            }
        }
        for child in &self.extras.branches.rows {
            if child.status == "Working" {
                folders.insert(child.folder.clone(), Activity::Working);
            }
        }
        self.sidebar_activity.working = folders.values().any(|status| *status == Activity::Working);
        self.sidebar_activity.folders = folders;
    }

    pub(super) fn running_folder_for_dot(&self) -> Option<&str> {
        self.folder
            .as_ref()
            .filter(|_| self.chat.running().is_some())
            .map(|folder| folder.id.as_str())
    }

    fn animate_folder_activity(&self) -> bool {
        self.front_tab
            && !crate::appearance::reduce_motion()
            && (self.sidebar_activity.working || self.running_folder_for_dot().is_some())
    }

    pub(super) fn update_folder_activity_pulse(&mut self, cx: &mut Context<Self>) {
        if !self.animate_folder_activity() {
            self.sidebar_activity.pulse = None;
            self.sidebar_activity.phase = 0;
        } else if self.sidebar_activity.pulse.is_none() {
            self.sidebar_activity.pulse = Some(cx.spawn(async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(400))
                        .await;
                    let keep = view.update(cx, |view, cx| {
                        if !view.animate_folder_activity() {
                            view.sidebar_activity.pulse = None;
                            view.sidebar_activity.phase = 0;
                            return false;
                        }
                        view.sidebar_activity.phase = (view.sidebar_activity.phase + 1) % 4;
                        cx.notify();
                        true
                    });
                    if !matches!(keep, Ok(true)) {
                        break;
                    }
                }
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_activity_keeps_running_turns_and_only_marks_reachable_unread_replies() {
        for (working, archived, unread, expected) in [
            (false, false, false, None),
            (false, false, true, Some(Activity::NewReply)),
            (false, true, true, None),
            (false, true, false, None),
            (true, false, false, Some(Activity::Working)),
            (true, false, true, Some(Activity::Working)),
            (true, true, false, Some(Activity::Working)),
            (true, true, true, Some(Activity::Working)),
        ] {
            assert_eq!(Activity::from_chat(working, archived, unread), expected);
        }
    }
}
