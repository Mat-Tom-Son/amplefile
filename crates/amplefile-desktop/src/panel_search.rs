//! One phase description serves the Info tile and Customize status.
use crate::appearance::theme::Color;
use amplefile_core::{IndexPhase, SmartSearchStatus};

#[derive(Clone, Copy)]
pub(super) enum Phase {
    Off,
    Waiting,
    Running(IndexPhase),
    Pending,
    Attention,
    Paused,
    Unavailable,
    Ready,
}

impl Phase {
    pub(super) fn for_status(status: Option<&SmartSearchStatus>, error: bool) -> Self {
        if error {
            return Self::Unavailable;
        }
        match status {
            Some(s) if !s.enabled => Self::Off,
            Some(s) if s.mode == "paused" => Self::Paused,
            Some(s)
                if s.progress
                    .as_ref()
                    .is_some_and(|p| p.phase == IndexPhase::Failed) =>
            {
                Self::Unavailable
            }
            Some(s) if s.indexing_now => Self::Running(
                s.progress
                    .as_ref()
                    .map_or(IndexPhase::Checking, |p| p.phase),
            ),
            Some(s) if s.files.is_none() => Self::Waiting,
            Some(s) if s.unread_files > 0 => Self::Pending,
            Some(s) if s.attention > 0 => Self::Attention,
            Some(_) => Self::Ready,
            None => Self::Waiting,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Off => "Smart Search Is Off for This Folder",
            Self::Waiting => "Waiting to Start",
            Self::Running(phase) => phase_label(phase),
            Self::Pending => "Some Files Are Waiting",
            Self::Attention => "Some Files Need Attention",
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

    pub(super) fn mark(self) -> gpui::Div {
        use gpui::{ParentElement, Styled, div, px};
        let (text, color) = match self {
            Self::Off => ("⊖", Color::TextSubtle),
            Self::Waiting | Self::Pending => ("◷", Color::IndexBusy),
            Self::Running(_) => ("◌", Color::IndexBusy),
            Self::Paused => {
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
            Self::Unavailable => ("⊗", Color::IndexProblem),
            Self::Attention => ("⚠", Color::IndexProblem),
            Self::Ready => ("✓", Color::IndexReady),
        };
        div()
            .text_color(crate::appearance::rgb(color))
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
        status.indexing_now = false;
        assert_eq!(
            Phase::for_status(Some(&status), false).label(),
            "Some Files Are Waiting"
        );
        status.unread_files = 0;
        status.attention = 4;
        assert_eq!(
            Phase::for_status(Some(&status), false).label(),
            "Some Files Need Attention"
        );
        status.attention = 0;
        assert_eq!(
            Phase::for_status(Some(&status), false).label(),
            "Search Is Up to Date"
        );
    }
}
