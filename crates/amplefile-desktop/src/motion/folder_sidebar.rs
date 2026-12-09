use super::{BASE, PAGE, Travel, appearance, smooth};
use gpui::Window;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct FolderSidebarMotion {
    arriving: HashMap<String, Instant>,
    carets: HashMap<String, Travel>,
}

impl FolderSidebarMotion {
    pub fn arrive(&mut self, folders: impl Iterator<Item = String>, now: Instant) {
        if appearance::reduce_motion() {
            return;
        }
        for (index, folder) in folders.enumerate() {
            self.arriving
                .insert(folder, now + Duration::from_millis(index as u64 * 28));
        }
    }

    pub fn disclosure(&mut self, id: &str, open: bool, now: Instant) {
        let old = self.carets.remove(id);
        if appearance::reduce_motion() {
            return;
        }
        let to = u8::from(open) as f32;
        let from = old.map_or(1. - to, |track| track.position(now));
        let duration = Duration::from_millis(220).mul_f32((to - from).abs());
        if !duration.is_zero() {
            self.carets.insert(
                id.to_owned(),
                Travel {
                    start: now,
                    duration,
                    from,
                    to,
                },
            );
        }
    }

    pub fn update(&mut self, window: &Window) -> Instant {
        let now = Instant::now();
        if appearance::reduce_motion() {
            self.arriving.clear();
            self.carets.clear();
        } else {
            self.arriving
                .retain(|_, start| now.saturating_duration_since(*start) < PAGE);
            self.carets
                .retain(|_, t| now.saturating_duration_since(t.start) < t.duration);
            if !self.arriving.is_empty() || !self.carets.is_empty() {
                window.request_animation_frame();
            }
        }
        now
    }

    pub fn arrival(&self, id: &str, now: Instant) -> Option<(f32, f32)> {
        self.arriving.get(id).map(|start| {
            let elapsed = now.saturating_duration_since(*start).as_secs_f32();
            (
                smooth(elapsed / BASE.as_secs_f32()),
                -7. * (1. - smooth(elapsed / PAGE.as_secs_f32())),
            )
        })
    }

    pub fn caret(&self, id: &str, open: bool, now: Instant) -> f32 {
        self.carets
            .get(id)
            .map_or(u8::from(open) as f32, |t| t.position(now))
    }
}
