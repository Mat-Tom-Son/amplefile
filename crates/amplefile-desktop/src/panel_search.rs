//! One phase description serves the Info tile and Customize status.
use crate::appearance::theme::Color;
use amplefile_core::{IndexActivity, IndexPhase, IndexWork, SmartSearchStatus};

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub(super) enum Phase {
    Off,
    Waiting,
    Queued,
    Reserved,
    Battery,
    Running(IndexPhase),
    Pending,
    ReaderUnavailable,
    WatchUnavailable,
    Paused,
    Unavailable,
    Ready,
}

impl Phase {
    pub(super) fn for_status(status: Option<&SmartSearchStatus>, error: bool) -> Self {
        Self::with_activity(status, error, &IndexActivity::default())
    }

    pub(super) fn with_activity(
        status: Option<&SmartSearchStatus>,
        error: bool,
        activity: &IndexActivity,
    ) -> Self {
        if error {
            return Self::Unavailable;
        }
        let Some(s) = status else {
            return Self::Waiting;
        };
        if !s.enabled {
            return Self::Off;
        }
        if s.mode == "paused" {
            return Self::Paused;
        }
        if activity.work == Some(IndexWork::Battery) {
            return Self::Battery;
        }
        if s.indexing_now {
            return Self::Running(
                s.progress
                    .as_ref()
                    .map_or(IndexPhase::Checking, |p| p.phase),
            );
        }
        match activity.work {
            Some(IndexWork::Reserved) => return Self::Reserved,
            Some(IndexWork::Queued) => return Self::Queued,
            _ => {}
        }
        if s.progress
            .as_ref()
            .is_some_and(|p| p.phase == IndexPhase::Failed)
        {
            Self::Unavailable
        } else if activity.work == Some(IndexWork::Scheduled) || s.files.is_none() {
            Self::Waiting
        } else if s.unread_files > 0 {
            if s.reader_unavailable {
                Self::ReaderUnavailable
            } else {
                Self::Pending
            }
        } else if activity.watch_unavailable {
            Self::WatchUnavailable
        } else {
            Self::Ready
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Off => "Smart Search Is Off for This Folder",
            Self::Waiting => "Waiting to Start",
            Self::Queued => "Waiting for Another Folder to Finish",
            Self::Reserved => "Waiting for This Folder to Finish Another Task",
            Self::Battery => "Paused to Save Battery",
            Self::Running(phase) => phase_label(phase),
            Self::Pending => "Some Files Are Waiting",
            Self::ReaderUnavailable => "Reopen AmpleFile to Read the Remaining Files",
            Self::WatchUnavailable => "Folder Changes Couldn’t Be Watched",
            Self::Paused => "Paused",
            Self::Unavailable => "Search Couldn’t Open",
            Self::Ready => "Search Is Up to Date",
        }
    }

    pub(super) fn tile(self) -> &'static str {
        match self {
            Self::Off => "Turn On Smart Search",
            _ => self.label(),
        }
    }

    pub(super) fn color(self) -> Color {
        match self {
            Self::Off => Color::TextSubtle,
            Self::Ready => Color::IndexReady,
            Self::Unavailable => Color::IndexProblem,
            _ => Color::IndexBusy,
        }
    }

    pub(super) fn mark(self) -> gpui::Div {
        use gpui::{ParentElement, Styled, div, px};
        let text = match self {
            Self::Off => "⊖",
            Self::Waiting | Self::Queued | Self::Reserved | Self::Pending => "◷",
            Self::Running(_) => "◌",
            Self::Paused | Self::Battery => {
                return div()
                    .size(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .children((0..2).map(|_| {
                        div()
                            .w(px(2.))
                            .h(px(8.))
                            .rounded(px(1.))
                            .bg(crate::appearance::rgb(Color::IndexBusy))
                    }));
            }
            Self::Unavailable => "⊗",
            Self::ReaderUnavailable | Self::WatchUnavailable => "⚠",
            Self::Ready => "✓",
        };
        div()
            .text_color(crate::appearance::rgb(self.color()))
            .text_size(px(16.))
            .child(text)
    }
}

pub(super) fn phase_label(phase: IndexPhase) -> &'static str {
    match phase {
        IndexPhase::Checking => "Checking for Changes",
        IndexPhase::ReadingFiles => "Reading Files",
        IndexPhase::ReadingChats => "Reading Chats",
        IndexPhase::Meaning => "Getting Ready for Smart Search",
        IndexPhase::Failed => "Search Couldn’t Open",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_and_failure_take_priority_over_a_stale_running_lease() {
        let mut status = SmartSearchStatus {
            enabled: true,
            master_enabled: true,
            mode: "paused".into(),
            pictures: false,
            indexing_now: true,
            progress: Some(amplefile_core::IndexProgress {
                phase: IndexPhase::ReadingFiles,
                done: 12,
                total: Some(16),
                seconds_left: None,
            }),
            files: Some(12),
            pending: Some(4),
            ranking: "words".into(),
            chunks: None,
            chat_messages: None,
            last_sync_at: None,
            attention: 0,
            unread_files: 4,
            reader_unavailable: false,
        };
        assert_eq!(Phase::for_status(Some(&status), false).label(), "Paused");
        assert_eq!(
            Phase::for_status(Some(&status), true).label(),
            "Search Couldn’t Open"
        );
        status.mode = "on".into();
        assert_eq!(
            Phase::for_status(Some(&status), false).label(),
            "Reading Files"
        );
        for (work, expected) in [
            (IndexWork::Battery, "Paused to Save Battery"),
            (IndexWork::Queued, "Waiting for Another Folder to Finish"),
            (
                IndexWork::Reserved,
                "Waiting for This Folder to Finish Another Task",
            ),
            (IndexWork::Scheduled, "Waiting to Start"),
        ] {
            let activity = IndexActivity {
                work: Some(work),
                watch_unavailable: false,
            };
            status.indexing_now = false;
            assert_eq!(
                Phase::with_activity(Some(&status), false, &activity).label(),
                expected
            );
        }
        status.indexing_now = false;
        assert_eq!(
            Phase::for_status(Some(&status), false).label(),
            "Some Files Are Waiting"
        );
        status.reader_unavailable = true;
        assert_eq!(
            Phase::for_status(Some(&status), false).label(),
            "Reopen AmpleFile to Read the Remaining Files"
        );
        status.unread_files = 0;
        assert_eq!(
            Phase::with_activity(
                Some(&status),
                false,
                &IndexActivity {
                    work: None,
                    watch_unavailable: true
                },
            )
            .label(),
            "Folder Changes Couldn’t Be Watched"
        );
        status.attention = 0;
        assert_eq!(
            Phase::for_status(Some(&status), false).label(),
            "Search Is Up to Date"
        );
    }
}
