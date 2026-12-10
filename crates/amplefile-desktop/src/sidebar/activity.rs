use super::*;
use crate::appearance::theme::{SIDEBAR_UNREAD_REPLY_DOT, SIDEBAR_WORKING_DOT};
use crate::views::row;
use amplefile_desktop::ui::tokens::{
    ACTIVITY_DOT, ACTIVITY_HALO_SPREAD, ACTIVITY_RING_BORDER, ACTIVITY_SLOT,
};
use gpui::{AnyElement, Pixels, rgb};
use std::{cell::RefCell, time::Instant};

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

    fn dot(self, folder: usize, frame: DotFrame) -> AnyElement {
        let color = match self {
            Self::NewReply => SIDEBAR_UNREAD_REPLY_DOT,
            Self::Working => SIDEBAR_WORKING_DOT,
        };
        row()
            .id(("folder-activity-tooltip", folder))
            .ml_auto()
            .flex_shrink_0()
            .relative()
            .size(ACTIVITY_SLOT)
            .justify_center()
            .tooltip(move |_, cx| crate::controls::tooltip(self.label(), cx))
            .children(
                frame
                    .halo
                    .map(|halo| paint_activity_ring(halo, SIDEBAR_WORKING_DOT)),
            )
            .child(
                div()
                    .size(ACTIVITY_DOT * frame.scale)
                    .rounded_full()
                    .bg(rgb(color))
                    .opacity(frame.opacity),
            )
            .children(
                frame
                    .ring
                    .map(|ring| paint_activity_ring(ring, SIDEBAR_UNREAD_REPLY_DOT)),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
struct DotFrame {
    scale: f32,
    opacity: f32,
    ring: Option<RingFrame>,
    halo: Option<RingFrame>,
}

fn paint_activity_ring(ring: RingFrame, ink: u32) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let radius = ring.diameter / 2.;
            let bounds =
                gpui::Bounds::centered_at(bounds.center(), gpui::size(radius * 2., radius * 2.));
            let mut color = rgb(ink);
            color.a *= ring.opacity;
            window.paint_quad(gpui::quad(
                bounds,
                radius,
                gpui::transparent_black(),
                ring.border,
                color,
                gpui::BorderStyle::Solid,
            ));
        },
    )
    .absolute()
    .inset_0()
}

#[derive(Clone, Copy)]
struct RingFrame {
    diameter: Pixels,
    border: Pixels,
    opacity: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DotEffect {
    Enter,
    Reply,
}

impl DotEffect {
    fn between(previous: Option<Activity>, next: Option<Activity>) -> Option<Self> {
        match (previous, next) {
            (Some(Activity::Working), Some(Activity::NewReply)) => Some(Self::Reply),
            (None, Some(_)) | (Some(Activity::NewReply), Some(Activity::Working)) => {
                Some(Self::Enter)
            }
            _ => None,
        }
    }

    fn frame(self, time: f32) -> DotFrame {
        use crate::motion::{activity_pop, reply_pop};
        match self {
            Self::Enter => {
                let scale = activity_pop(time);
                DotFrame {
                    scale,
                    opacity: scale.min(1.),
                    ring: None,
                    halo: None,
                }
            }
            Self::Reply => {
                let scale = reply_pop((time * (620. / 460.)).min(1.)).0;
                let (_, radius, opacity) = reply_pop(time);
                let ring_scale = scale * radius;
                DotFrame {
                    scale,
                    opacity: 1.,
                    ring: (time < 1.).then_some(RingFrame {
                        diameter: ACTIVITY_DOT * ring_scale,
                        border: ACTIVITY_RING_BORDER * ring_scale,
                        opacity,
                    }),
                    halo: None,
                }
            }
        }
    }
}

#[derive(Default)]
struct DotMotion {
    previous: Option<Activity>,
    running: Option<(DotEffect, Instant)>,
    pulse_started: Option<Instant>,
}

impl DotMotion {
    fn sample(&mut self, next: Option<Activity>, window: &Window) -> DotFrame {
        if next != self.previous {
            self.running =
                DotEffect::between(self.previous, next).map(|effect| (effect, Instant::now()));
            self.previous = next;
            self.pulse_started = None;
        }
        if let Some((effect, started)) = self.running {
            let duration = match effect {
                DotEffect::Enter => 220,
                DotEffect::Reply => 620,
            };
            let time = crate::motion::fraction(started, duration, window);
            if time < 1. {
                return effect.frame(time);
            }
            self.running = None;
        }
        DotFrame {
            scale: 1.,
            opacity: 1.,
            ring: None,
            halo: None,
        }
    }

    fn pulse(&mut self, frame: &mut DotFrame, window: &Window) {
        if crate::appearance::reduce_motion() {
            self.pulse_started = None;
            if crate::appearance::system_reduce_motion() {
                frame.opacity = 0.8;
            }
            return;
        }
        let start = self.pulse_started.get_or_insert_with(Instant::now);
        let phase = (start.elapsed().as_secs_f64() / 1.6).fract() as f32;
        let level = crate::motion::activity_pulse(phase);
        frame.scale *= 0.8 + 0.2 * level;
        frame.opacity *= 0.38 + 0.62 * level;
        if level > 0. {
            let spread = ACTIVITY_HALO_SPREAD * level * frame.scale;
            frame.halo = Some(RingFrame {
                diameter: ACTIVITY_DOT * frame.scale + spread * 2.,
                border: spread,
                opacity: 0.2 * level * frame.opacity,
            });
        }
        window.request_animation_frame();
    }
}

#[derive(Default)]
pub(crate) struct FolderActivity {
    folders: HashMap<String, Activity>,
    motion: RefCell<HashMap<PathBuf, DotMotion>>,
}

impl FolderActivity {
    pub(super) fn get(&self, folder: &str) -> Option<Activity> {
        self.folders.get(folder).copied()
    }

    pub(super) fn dot(
        &self,
        path: &Path,
        id: usize,
        status: Option<Activity>,
        window: &Window,
    ) -> Option<AnyElement> {
        let mut states = self.motion.borrow_mut();
        let Some(activity) = status else {
            states.remove(path);
            return None;
        };
        let motion = states.entry(path.to_owned()).or_default();
        let mut frame = motion.sample(status, window);
        if activity == Activity::Working {
            motion.pulse(&mut frame, window);
        }
        Some(activity.dot(id, frame))
    }
}

impl FileManager {
    pub(crate) fn refresh_folder_activity(&mut self) {
        let mut folders = HashMap::new();
        for record in &self.sidebar.chats {
            if let Some(status) = Activity::from_chat(
                record.working,
                record.chat.archived_at.is_some(),
                self.sidebar.chats_list.is_unread(record),
            ) {
                folders
                    .entry(record.folder.id.clone())
                    .and_modify(|current: &mut Activity| *current = (*current).max(status))
                    .or_insert(status);
            }
        }
        for child in &self.chat.branches.rows {
            if child.status == "Working" {
                folders.insert(child.folder.clone(), Activity::Working);
            }
        }
        self.sidebar.activity.motion.get_mut().retain(|path, _| {
            self.sidebar
                .folders
                .iter()
                .any(|folder| folder.root == *path)
        });
        self.sidebar.activity.folders = folders;
    }

    pub(super) fn running_folder_for_dot(&self) -> Option<&str> {
        self.nav
            .folder
            .as_ref()
            .filter(|_| self.chat.running().is_some())
            .map(|folder| folder.id.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newly_visible_unread_folder_pops_without_a_reply_ring() {
        let effect = DotEffect::between(None, Some(Activity::NewReply)).unwrap();
        let entrance = effect.frame(0.);
        assert_eq!((entrance.scale, entrance.opacity), (0., 0.));
        assert!(entrance.ring.is_none());
        assert!(effect.frame(1.).ring.is_none());
    }

    #[test]
    fn reply_ring_keeps_the_css_border_to_diameter_ratio_as_it_grows() {
        let effect = DotEffect::between(Some(Activity::Working), Some(Activity::NewReply)).unwrap();
        let start = effect.frame(0.).ring.unwrap();
        assert_eq!(
            (
                f32::from(start.diameter),
                f32::from(start.border),
                start.opacity
            ),
            (6., 1.5, 0.8)
        );
        let mid = effect.frame(0.5).ring.unwrap();
        assert!(f32::from(mid.border) > 4.0);
        assert!((mid.diameter / mid.border - 4.).abs() < f32::EPSILON);
        assert!(effect.frame(1.).ring.is_none());
    }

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
