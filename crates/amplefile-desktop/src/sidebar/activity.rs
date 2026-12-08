use super::*;
use crate::appearance::theme::{SIDEBAR_UNREAD_REPLY_DOT, SIDEBAR_WORKING_DOT};
use gpui::{Animation, AnimationExt, AnyElement, rgb};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Activity {
    NewReply,
    Working,
}

impl Activity {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::NewReply => "New Reply",
            Self::Working => "Working",
        }
    }

    pub(super) fn dot(self, folder: usize) -> AnyElement {
        let color = match self {
            Self::NewReply => SIDEBAR_UNREAD_REPLY_DOT,
            Self::Working => SIDEBAR_WORKING_DOT,
        };
        let dot = div().size(px(6.)).rounded_full().bg(rgb(color));
        let indicator = row()
            .id(("folder-activity-tooltip", folder))
            .ml_auto()
            .flex_shrink_0()
            .size(px(12.))
            .justify_center()
            .tooltip(move |w, cx| Tooltip::new(self.label()).build(w, cx));
        if self == Self::Working && !crate::appearance::reduce_motion() {
            indicator.child(dot.with_animation(
                ("folder-activity", folder),
                Animation::new(Duration::from_millis(1600)).repeat(),
                |dot, time| {
                    let pulse = (1. - (2. * time - 1.).abs()).powi(2);
                    dot.opacity(0.38 + 0.62 * pulse)
                },
            ))
        } else {
            indicator.child(dot)
        }
        .into_any_element()
    }
}

pub(super) fn folders(view: &FileManager) -> HashMap<&str, Activity> {
    let mut activity = HashMap::new();
    for record in &view.extras.chats {
        let status = if record.working {
            Some(Activity::Working)
        } else if record.chat.archived_at.is_none()
            && view.chat_status(record) == Some(crate::sidebar_chats::Status::NewReply)
        {
            Some(Activity::NewReply)
        } else {
            None
        };
        if let Some(status) = status {
            activity
                .entry(record.folder.id.as_str())
                .and_modify(|current: &mut Activity| *current = (*current).max(status))
                .or_insert(status);
        }
    }
    for child in &view.extras.branches.rows {
        if child.status == "Working" {
            activity.insert(child.folder.as_str(), Activity::Working);
        }
    }
    if let Some(folder) = &view.folder
        && view.chat.running().is_some()
    {
        activity.insert(&folder.id, Activity::Working);
    }
    activity
}
