//! One phase description serves the Info tile and Customize status.
use crate::appearance::theme::Color;
use amplefile_core::{
    ConnectedFolder, IndexActivity, IndexPhase, IndexWork, SmartSearchStatus, smart_search_status,
};
use amplefile_host::HostClient;
use std::{io, path::Path, time::Duration};

pub(super) fn read_folder(
    state: &Path,
    folder: &ConnectedFolder,
) -> io::Result<(SmartSearchStatus, IndexActivity)> {
    let status = smart_search_status(state, folder)?;
    let activity = if status.enabled {
        HostClient::connect(state)
            .and_then(|host| host.smart_search_activity(vec![folder.id.clone()]))
            .ok()
            .and_then(|mut activity| activity.remove(&folder.id))
            .unwrap_or_default()
    } else {
        IndexActivity::default()
    };
    Ok((status, activity))
}

pub(super) fn poll_interval(
    status: &SmartSearchStatus,
    activity: &IndexActivity,
) -> Option<Duration> {
    status.enabled.then(|| {
        let active = status.indexing_now || activity.work.is_some() || status.files.is_none();
        Duration::from_millis(if active { 750 } else { 5_000 })
    })
}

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
    #[cfg(test)]
    fn for_status(status: Option<&SmartSearchStatus>, error: bool) -> Self {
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
        if activity.work == Some(IndexWork::Battery) {
            return Self::Battery;
        }
        if s.mode == "paused" {
            return Self::Paused;
        }
        if activity.work == Some(IndexWork::Queued) {
            return Self::Queued;
        }
        if s.indexing_now {
            return Self::Running(
                s.progress
                    .as_ref()
                    .map_or(IndexPhase::Checking, |p| p.phase),
            );
        }
        if activity.work == Some(IndexWork::Reserved) {
            return Self::Reserved;
        }
        if activity.work == Some(IndexWork::Scheduled) {
            Self::Waiting
        } else if s
            .progress
            .as_ref()
            .is_some_and(|p| p.phase == IndexPhase::Failed)
        {
            Self::Unavailable
        } else if s.files.is_none() {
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

    pub(super) fn mark(self, id: impl Into<gpui::ElementId>) -> gpui::Div {
        use gpui::{Animation, AnimationExt, ParentElement, Styled, div, px};
        let text = match self {
            Self::Off => "⊖",
            Self::Waiting | Self::Queued | Self::Reserved | Self::Pending => "◷",
            Self::Running(_) => {
                let ring = div().size(px(16.)).flex().items_center().justify_center();
                // 0.4.1 stops the ring and draws it solid under Reduce Motion
                // (`file-manager-index.css`, `.fm-index-ring`).
                if crate::appearance::reduce_motion() {
                    return ring.child(ring_canvas(0., true));
                }
                return ring.child(ring_canvas(0., false).with_animation(
                    id,
                    Animation::new(RING_PERIOD).repeat(),
                    |_, t| ring_canvas(t, false),
                ));
            }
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

const RING_PERIOD: Duration = Duration::from_millis(900);

fn ring_angles(progress: f32) -> (f32, f32) {
    let start = std::f32::consts::TAU * (progress - 0.375);
    (start, start + std::f32::consts::FRAC_PI_2)
}

fn ring_canvas(progress: f32, still: bool) -> gpui::Canvas<()> {
    use gpui::{PathBuilder, Styled, canvas, point, px};

    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let center = bounds.center();
            let radius = px(6.);
            let mut color = crate::appearance::rgb(Color::IndexBusy);
            let solid = color;
            if !still {
                color.a *= 0.28;
            }

            let (start, end) = ring_angles(progress);
            let xy = |angle: f32| {
                point(
                    center.x + radius * angle.cos(),
                    center.y + radius * angle.sin(),
                )
            };
            let radii = point(radius, radius);
            for (from, to, large, color) in [(end, start, true, color), (start, end, false, solid)]
            {
                let mut arc = PathBuilder::stroke(px(2.));
                arc.move_to(xy(from));
                arc.arc_to(radii, px(0.), large, true, xy(to));
                if let Ok(path) = arc.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size(px(14.))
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
    fn running_ring_advances_a_quarter_turn_each_225_milliseconds() {
        assert_eq!(RING_PERIOD.as_millis(), 900);
        for (elapsed_ms, expected) in [
            (0., -135.),
            (225., -45.),
            (450., 45.),
            (675., 135.),
            (900., 225.),
        ] {
            let (start, end) = ring_angles(elapsed_ms / 900.);
            assert!((start.to_degrees() - expected).abs() < 0.001);
            assert!(((end - start).to_degrees() - 90.).abs() < 0.001);
        }
    }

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
        assert_eq!(
            Phase::with_activity(
                Some(&status),
                false,
                &IndexActivity {
                    work: Some(IndexWork::Battery),
                    watch_unavailable: false
                }
            )
            .label(),
            "Paused to Save Battery"
        );
        status.mode = "on".into();
        assert_eq!(
            Phase::for_status(Some(&status), false).label(),
            "Reading Files"
        );
        let queued = IndexActivity {
            work: Some(IndexWork::Queued),
            watch_unavailable: false,
        };
        assert_eq!(
            Phase::with_activity(Some(&status), false, &queued).label(),
            "Waiting for Another Folder to Finish"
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
        status.progress.as_mut().unwrap().phase = IndexPhase::Failed;
        let retrying = IndexActivity {
            work: Some(IndexWork::Scheduled),
            watch_unavailable: false,
        };
        assert_eq!(
            Phase::with_activity(Some(&status), false, &retrying).label(),
            "Waiting to Start"
        );
        assert_eq!(
            Phase::for_status(Some(&status), false).label(),
            "Search Couldn’t Open"
        );
        status.progress = None;
        status.attention = 0;
        assert_eq!(
            Phase::for_status(Some(&status), false).label(),
            "Search Is Up to Date"
        );
    }
}
