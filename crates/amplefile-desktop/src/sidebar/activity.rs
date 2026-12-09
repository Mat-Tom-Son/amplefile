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
            .children(frame.ring.map(|(scale, opacity)| {
                let size = px(6. * scale);
                let inset = px(6.) - size / 2.;
                div()
                    .absolute()
                    .top(inset)
                    .left(inset)
                    .size(size)
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(SIDEBAR_UNREAD_REPLY_DOT))
                    .opacity(opacity)
            }))
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
struct DotFrame {
    scale: f32,
    opacity: f32,
    ring: Option<(f32, f32)>,
}

#[derive(Default)]
struct DotMotion {
    previous: Option<Activity>,
    started: Option<Instant>,
}

impl DotMotion {
    fn sample(&mut self, next: Option<Activity>, window: &Window) -> DotFrame {
        use crate::motion::{activity_pop, fraction, reply_pop};
        if next != self.previous {
            self.started = match (self.previous, next) {
                (_, Some(Activity::Working))
                | (Some(Activity::Working), Some(Activity::NewReply)) => Some(Instant::now()),
                _ => None,
            };
            self.previous = next;
        }
        let mut frame = DotFrame {
            scale: 1.,
            opacity: 1.,
            ring: None,
        };
        if let Some(started) = self.started {
            match next {
                Some(Activity::Working) => {
                    let time = fraction(started, 220, window);
                    frame.scale = activity_pop(time);
                    frame.opacity = frame.scale.min(1.);
                    if time == 1. {
                        self.started = None;
                    }
                }
                Some(Activity::NewReply) => {
                    let time = fraction(started, 620, window);
                    let pop_time = (time * (620. / 460.)).min(1.);
                    frame.scale = reply_pop(pop_time).0;
                    let (_, radius, opacity) = reply_pop(time);
                    if time < 1. {
                        frame.ring = Some((radius, opacity));
                    } else {
                        self.started = None;
                    }
                }
                None => {}
            }
        }
        frame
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
