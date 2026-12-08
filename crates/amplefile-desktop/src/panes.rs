//! File-window divider preferences. A drag previews locally until release.
use crate::appearance::theme::Color;
use super::*;
use gpui::{KeyDownEvent, MouseButton, div};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Pane {
    Sidebar,
    Inspector,
}

impl Pane {
    pub fn limits(self) -> (f32, f32, f32) {
        match self {
            Self::Sidebar => (168., 228., 360.),
            Self::Inspector => (270., 320., 600.),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sidebar => "Resize the sidebar",
            Self::Inspector => "Resize the panel",
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Widths {
    sidebar: f32,
    inspector: f32,
}

impl Default for Widths {
    fn default() -> Self {
        Self {
            sidebar: Pane::Sidebar.limits().1,
            inspector: Pane::Inspector.limits().1,
        }
    }
}
impl gpui::Global for Widths {}

#[derive(Clone, Copy)]
struct Drag {
    pane: Pane,
    start_x: f32,
    start_width: f32,
    width: f32,
}

pub(super) struct Panes {
    widths: Widths,
    drag: Option<Drag>,
    sidebar_focus: FocusHandle,
    panel_focus: FocusHandle,
}

impl Panes {
    pub fn new(state: &Path, cx: &mut Context<FileManager>) -> Self {
        if !cx.has_global::<Widths>() {
            let widths = preferences::read(&state.join("native-window/pane-widths.json"))
                .ok()
                .flatten()
                .unwrap_or_default();
            cx.set_global::<Widths>(widths);
        }
        cx.observe_global::<Widths>(|v, cx| {
            v.panes.widths = *cx.global::<Widths>();
            cx.notify();
        })
        .detach();
        Self {
            widths: *cx.global::<Widths>(),
            drag: None,
            sidebar_focus: cx.focus_handle(),
            panel_focus: cx.focus_handle(),
        }
    }

    pub fn focus(&self, pane: Pane) -> &FocusHandle {
        match pane {
            Pane::Sidebar => &self.sidebar_focus,
            Pane::Inspector => &self.panel_focus,
        }
    }

    fn preferred(&self, pane: Pane) -> f32 {
        if let Some(drag) = self.drag.filter(|d| d.pane == pane) {
            return drag.width;
        }
        let widths = self.widths;
        let (min, _, max) = pane.limits();
        match pane {
            Pane::Sidebar => widths.sidebar,
            Pane::Inspector => widths.inspector,
        }
        .clamp(min, max)
    }
}

impl FileManager {
    pub(super) fn side_width(&self, _: &Window) -> f32 {
        self.panes.preferred(Pane::Sidebar)
    }

    pub(super) fn panel_width(&self, window: &Window) -> f32 {
        let room = f32::from(window.viewport_size().width) - self.side_width(window) - 360.;
        self.panes
            .preferred(Pane::Inspector)
            .min(room)
            .max(Pane::Inspector.limits().0)
    }

    pub fn pane_width(&self, pane: Pane, w: &Window) -> f32 {
        match pane {
            Pane::Sidebar => self.side_width(w),
            Pane::Inspector => self.panel_width(w),
        }
    }

    fn constrained_width(&self, pane: Pane, width: f32, w: &Window) -> f32 {
        let other = match pane {
            Pane::Sidebar if self.panel => self.panel_width(w),
            Pane::Sidebar => 0.,
            Pane::Inspector => self.side_width(w),
        };
        let (min, _, max) = pane.limits();
        width
            .round()
            .min(f32::from(w.viewport_size().width) - other - 360.)
            .clamp(min, max)
    }

    pub fn save_pane_width(&mut self, pane: Pane, width: f32, cx: &mut Context<Self>) {
        let mut widths = *cx.global::<Widths>();
        match pane {
            Pane::Sidebar => widths.sidebar = width,
            Pane::Inspector => widths.inspector = width,
        }
        if let Err(err) =
            preferences::write(&self.state.join("native-window/pane-widths.json"), &widths)
        {
            self.error = Some(err.to_string());
        }
        cx.set_global(widths);
        cx.notify();
    }

    pub fn adjust_pane(&mut self, pane: Pane, width: f32, w: &Window, cx: &mut Context<Self>) {
        let width = self.constrained_width(pane, width, w);
        self.save_pane_width(pane, width, cx);
    }

    fn divider_key(
        &mut self,
        pane: Pane,
        event: &KeyDownEvent,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let (min, default, max) = pane.limits();
        let step = if event.keystroke.modifiers.shift {
            32.
        } else {
            8.
        };
        let right = if pane == Pane::Sidebar { step } else { -step };
        let current = self.pane_width(pane, w);
        let next = match event.keystroke.key.as_str() {
            "left" => current - right,
            "right" => current + right,
            "home" => min,
            "end" => max,
            "enter" => default,
            _ => return,
        };
        self.adjust_pane(pane, next, w, cx);
        cx.stop_propagation();
    }

    pub(super) fn divider(&self, pane: Pane, w: &Window, cx: &Context<Self>) -> impl IntoElement {
        let width = px(self.pane_width(pane, w) - 4.);
        div()
            .id(pane.label())
            .group("pane-divider")
            .flex().justify_center()
            .child(div().w(px(2.)).h_full().group_hover("pane-divider", |s| s.bg(crate::appearance::rgb(Color::TextMuted))))
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(8.))
            .map(|d| match pane {
                Pane::Sidebar => d.left(width),
                Pane::Inspector => d.right(width),
            })
            .occlude()
            .cursor_col_resize()
            .tab_index(0)
            .track_focus(self.panes.focus(pane))
            .focus(|s| s.border_1().border_color(crate::appearance::rgb(Color::AccentText)))
            .on_key_down(cx.listener(move |v, e, w, cx| v.divider_key(pane, e, w, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, event: &gpui::MouseDownEvent, w, cx| {
                    v.panes.focus(pane).focus(w);
                    if event.click_count == 2 {
                        v.save_pane_width(pane, pane.limits().1, cx);
                    } else {
                        let width = v.pane_width(pane, w);
                        v.panes.drag = Some(Drag {
                            pane,
                            start_width: width,
                            width,
                            start_x: event.position.x.into(),
                        });
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, e, w, cx| v.finish_resize(e, w, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, e, w, cx| v.finish_resize(e, w, cx)),
            )
    }

    pub(super) fn drag_surface(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let drag = self.panes.drag?;
        Some(
            div()
                .id("drag-pane")
                .absolute()
                .inset_0()
                .occlude()
                .cursor_col_resize()
                .on_mouse_move(cx.listener(move |v, event: &gpui::MouseMoveEvent, w, cx| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        v.panes.drag = None;
                        cx.notify();
                        return;
                    }
                    let width = v.drag_width(drag, event.position.x.into(), w);
                    v.panes.drag = Some(Drag { width, ..drag });
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|v, e, w, cx| v.finish_resize(e, w, cx)),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|v, e, w, cx| v.finish_resize(e, w, cx)),
                ),
        )
    }

    fn drag_width(&self, drag: Drag, x: f32, w: &Window) -> f32 {
        let delta = x - drag.start_x;
        let width = drag.start_width
            + if drag.pane == Pane::Sidebar {
                delta
            } else {
                -delta
            };
        self.constrained_width(drag.pane, width, w)
    }

    fn finish_resize(&mut self, e: &gpui::MouseUpEvent, w: &Window, cx: &mut Context<Self>) {
        if let Some(drag) = self.panes.drag.take() {
            let width = self.drag_width(drag, e.position.x.into(), w);
            if width != drag.start_width {
                self.save_pane_width(drag.pane, width, cx);
            }
            cx.notify();
        }
    }
}
