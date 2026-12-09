use super::*;
use crate::appearance::theme::{SIDEBAR_UNREAD_REPLY_DOT, SIDEBAR_WORKING_DOT};
use gpui::{AnyElement, Task, rgb};
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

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
            .size(px(12.))
            .justify_center()
            .tooltip(move |w, cx| Tooltip::new(self.label()).build(w, cx))
            .child(
                div()
                    .size(px(6. * frame.scale))
                    .rounded_full()
                    .bg(rgb(color))
                    .opacity(frame.opacity),
            )
            .children(frame.ring.map(|ring| {
                gpui::canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let radius = px(ring.diameter / 2.);
                        let bounds = gpui::Bounds::centered_at(
                            bounds.center(),
                            gpui::size(radius * 2., radius * 2.),
                        );
                        let mut color = rgb(SIDEBAR_UNREAD_REPLY_DOT);
                        color.a *= ring.opacity;
                        window.paint_quad(gpui::quad(
                            bounds,
                            radius,
                            gpui::transparent_black(),
                            px(ring.border),
                            color,
                            gpui::BorderStyle::Solid,
                        ));
                    },
                )
                .absolute()
                .inset_0()
            }))
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
struct DotFrame {
    scale: f32,
    opacity: f32,
    ring: Option<RingFrame>,
}

#[derive(Clone, Copy)]
struct RingFrame {
    diameter: f32,
    border: f32,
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
                        diameter: 6. * ring_scale,
                        border: 1.5 * ring_scale,
                        opacity,
                    }),
                }
            }
        }
    }
}

#[derive(Default)]
struct DotMotion {
    previous: Option<Activity>,
    running: Option<(DotEffect, Instant)>,
}

impl DotMotion {
    fn sample(&mut self, next: Option<Activity>, window: &Window) -> DotFrame {
        if next != self.previous {
            self.running =
                DotEffect::between(self.previous, next).map(|effect| (effect, Instant::now()));
            self.previous = next;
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
        }
    }
}

#[derive(Default)]
pub(crate) struct FolderActivity {
    folders: HashMap<String, Activity>,
    motion: RefCell<HashMap<PathBuf, DotMotion>>,
    working: bool,
    phase: usize,
    pulse: Option<Task<()>>,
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
        let mut frame = states
            .entry(path.to_owned())
            .or_default()
            .sample(status, window);
        if activity == Activity::Working {
            frame.opacity *= [1., 0.68, 0.38, 0.68][self.phase];
        }
        Some(activity.dot(id, frame))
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
        self.sidebar_activity
            .motion
            .get_mut()
            .retain(|path, _| self.folders.iter().any(|folder| folder.root == *path));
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
            (start.diameter, start.border, start.opacity),
            (6., 1.5, 0.8)
        );
        let mid = effect.frame(0.5).ring.unwrap();
        assert!(mid.border > 4.0);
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
