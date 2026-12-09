use super::{BASE, PAGE, Travel, appearance, ease_out, replay_in_slot, smooth};
use gpui::{Context, PaintCapture, PaintSnapshot, Task, Window, div, prelude::*};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const CARET_TIME: Duration = Duration::from_millis(220);
const STAGGER: Duration = Duration::from_millis(28);

struct VisibleRow {
    nested: bool,
    open: Option<bool>,
    paint: PaintCapture,
}

struct ClosingRow {
    id: String,
    before: Option<String>,
    started: Instant,
    paint: PaintSnapshot,
}

#[derive(Default)]
pub(crate) struct FolderSidebarMotion {
    initialized: bool,
    order: Vec<String>,
    rows: HashMap<String, VisibleRow>,
    arriving: HashMap<String, Instant>,
    carets: HashMap<String, Travel>,
    closing: Vec<ClosingRow>,
    wake: Option<(Instant, Task<()>)>,
}

impl FolderSidebarMotion {
    pub fn update<'a>(
        &mut self,
        rows: impl Iterator<Item = (&'a str, bool, Option<bool>)> + Clone,
        window: &Window,
        cx: &mut Context<crate::FileManager>,
    ) -> Instant {
        let now = Instant::now();
        let reduced = appearance::reduce_motion();
        let unchanged = rows.clone().count() == self.order.len()
            && rows
                .clone()
                .zip(&self.order)
                .all(|((id, nested, open), prior)| {
                    let row = &self.rows[prior];
                    id == prior && nested == row.nested && open == row.open
                });
        if !unchanged || !self.initialized {
            self.reconcile(rows, now, reduced, window);
        }
        if reduced {
            // The app preference shortens the animations but leaves CSS
            // delays. The system preference shortens the delays as well.
            if appearance::system_reduces_motion() {
                self.arriving.clear();
            } else {
                self.arriving.retain(|_, start| *start > now);
            }
            self.carets.clear();
            self.closing.clear();
        } else {
            self.arriving
                .retain(|_, start| now.saturating_duration_since(*start) < PAGE);
            self.carets
                .retain(|_, t| now.saturating_duration_since(t.start) < t.duration);
            self.closing
                .retain(|row| now.duration_since(row.started) < BASE);
        }
        let moving = !reduced
            && (self.arriving.values().any(|start| *start <= now)
                || !self.carets.is_empty()
                || !self.closing.is_empty());
        if moving {
            window.request_animation_frame();
        }
        let wake = (!moving)
            .then(|| self.arriving.values().copied().min())
            .flatten();
        if self.wake.as_ref().map(|(at, _)| *at) != wake {
            self.wake = wake.map(|at| {
                (
                    at,
                    cx.spawn(async move |view, cx| {
                        cx.background_executor()
                            .timer(at.saturating_duration_since(Instant::now()))
                            .await;
                        let _ = view.update(cx, |_, cx| cx.notify());
                    }),
                )
            });
        }
        now
    }

    fn reconcile<'a>(
        &mut self,
        rows: impl Iterator<Item = (&'a str, bool, Option<bool>)> + Clone,
        now: Instant,
        reduced: bool,
        window: &Window,
    ) {
        let mut animated_rows = 0;
        self.closing
            .retain(|exit| !rows.clone().any(|(id, _, _)| exit.id == id));
        let mut remaining = self
            .order
            .iter()
            .map(String::as_str)
            .collect::<HashSet<_>>();
        for (id, nested, open) in rows.clone() {
            remaining.remove(id);
            if let Some(row) = self.rows.get_mut(id) {
                if !reduced
                    && let (Some(previous), Some(next)) = (row.open, open)
                    && previous != next
                {
                    Self::turn_caret(&mut self.carets, id, next, now);
                }
                row.nested = nested;
                row.open = open;
            } else {
                if self.initialized && !appearance::system_reduces_motion() {
                    self.arriving
                        .insert(id.to_owned(), now + STAGGER * animated_rows);
                    animated_rows += 1;
                }
                self.rows.insert(
                    id.to_owned(),
                    VisibleRow {
                        nested,
                        open,
                        paint: PaintCapture::default(),
                    },
                );
            }
        }
        let mut before = None;
        for id in self.order.iter().rev() {
            if !remaining.contains(id.as_str()) {
                before = Some(id.clone());
                continue;
            }
            self.arriving.remove(id);
            self.carets.remove(id);
            for exit in &mut self.closing {
                if exit.before.as_ref() == Some(id) {
                    exit.before.clone_from(&before);
                }
            }
            if let Some(row) = self.rows.remove(id)
                && !reduced
                && row.nested
                && let Some(paint) = row.paint.snapshot(window)
            {
                let exit = ClosingRow {
                    id: id.clone(),
                    before: before.clone(),
                    started: now,
                    paint,
                };
                let position = self.closing.iter().position(|row| row.before == before);
                self.closing
                    .insert(position.unwrap_or(self.closing.len()), exit);
            }
        }
        self.order = rows.map(|(id, _, _)| id.to_owned()).collect();
        self.initialized = true;
    }

    fn turn_caret(carets: &mut HashMap<String, Travel>, id: &str, open: bool, now: Instant) {
        let to = u8::from(open) as f32;
        let from = carets
            .remove(id)
            .map_or(1. - to, |track| track.position(now));
        let duration = CARET_TIME.mul_f32((to - from).abs());
        if !duration.is_zero() {
            carets.insert(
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

    pub fn arrival(&self, id: &str, now: Instant) -> Option<(f32, f32)> {
        self.arriving.get(id).map(|start| {
            let elapsed = now.saturating_duration_since(*start).as_secs_f32();
            (
                smooth(elapsed / BASE.as_secs_f32()),
                -7. * (1. - smooth(elapsed / PAGE.as_secs_f32())),
            )
        })
    }

    pub fn capture(&self, id: &str) -> Option<PaintCapture> {
        self.rows
            .get(id)
            .filter(|row| row.nested)
            .map(|row| row.paint.clone())
    }

    pub fn exits(&self, before: Option<&str>, now: Instant) -> impl Iterator<Item = gpui::Div> {
        self.closing
            .iter()
            .filter(move |exit| exit.before.as_deref() == before)
            .map(move |exit| {
                let time = now.duration_since(exit.started).as_secs_f32() / BASE.as_secs_f32();
                div()
                    .flex_none()
                    .h(exit.paint.bounds().size.height * (1. - smooth(time)))
                    .overflow_hidden()
                    .child(replay_in_slot(exit.paint.clone(), 1. - ease_out(time)))
            })
    }

    pub fn caret(&self, id: &str, open: bool, now: Instant) -> f32 {
        self.carets
            .get(id)
            .map_or(u8::from(open) as f32, |t| t.position(now))
    }
}
