//! File-window divider preferences. A drag previews locally until release.
use super::*;
use crate::appearance::theme::Color;
use crate::semantics::Description;
use accesskit::{Action, ActionData, ActionRequest, Orientation, Role};
use amplefile_desktop::ui::tokens;
use gpui::{KeyDownEvent, MouseButton, div};
use serde::{Deserialize, Serialize};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Pane {
    Sidebar,
    Inspector,
}

impl Pane {
    pub fn limits(self) -> (f32, f32, f32) {
        let [min, default, max]: [gpui::Pixels; 3] = match self {
            Self::Sidebar => [
                tokens::SIDEBAR_MIN_WIDTH,
                tokens::SIDEBAR_WIDTH,
                tokens::SIDEBAR_MAX_WIDTH,
            ],
            Self::Inspector => [
                tokens::INSPECTOR_MIN_WIDTH,
                tokens::INSPECTOR_WIDTH,
                tokens::INSPECTOR_MAX_WIDTH,
            ],
        };
        (min.into(), default.into(), max.into())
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
            v.chrome.panes.widths = *cx.global::<Widths>();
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

// Constrain the rendered panes without overwriting either saved preference.
// At minimum window width the center gets the remaining 302 points.
fn sidebar_width(window: f32, preferred: f32, inspector: bool) -> f32 {
    let reserved = if inspector {
        Pane::Inspector.limits().0
    } else {
        0.
    };
    let room = window - reserved - f32::from(tokens::FILE_PANE_MIN_WIDTH);
    preferred.min(room).max(Pane::Sidebar.limits().0)
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    #[test]
    fn narrowing_a_window_keeps_room_for_the_file_toolbar() {
        for width in [740., 780., 810., 880., 920., 1200., 1600.] {
            for saved in [168., 228., 320., 360.] {
                let sidebar = sidebar_width(width, saved, true);
                let panel = 600_f32.min(width - sidebar - 360.).max(270.);
                assert!((168.0..=saved).contains(&sidebar));
                assert!(width - sidebar - panel >= (width - 438.).min(360.));
                assert_eq!(sidebar_width(width, saved, false), saved);
                if width >= 990. {
                    assert_eq!(sidebar, saved);
                }
            }
        }
    }
}

impl FileManager {
    pub(super) fn side_width(&self, window: &Window) -> f32 {
        sidebar_width(
            window.viewport_size().width.into(),
            self.chrome.panes.preferred(Pane::Sidebar),
            self.inspector.visible,
        )
    }

    pub(super) fn panel_width(&self, window: &Window) -> f32 {
        let room = f32::from(window.viewport_size().width)
            - self.side_width(window)
            - f32::from(tokens::FILE_PANE_MIN_WIDTH);
        self.chrome
            .panes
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
            Pane::Sidebar if self.inspector.visible => self.panel_width(w),
            Pane::Sidebar => 0.,
            Pane::Inspector => self.side_width(w),
        };
        let (min, _, max) = pane.limits();
        width
            .round()
            .min(
                f32::from(w.viewport_size().width) - other - f32::from(tokens::FILE_PANE_MIN_WIDTH),
            )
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
            self.chrome.error = Some(err.to_string());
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
            tokens::DIVIDER_KEY_LARGE_STEP
        } else {
            tokens::DIVIDER_KEY_STEP
        };
        let step = f32::from(step);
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
        let current = self.pane_width(pane, w);
        let width = gpui::Pixels::from(current) - tokens::SPACE_5;
        let group = gpui::SharedString::from(format!("pane-divider-{}", pane as usize));
        let showing = self.chrome.panes.focus(pane).is_focused(w)
            || self.chrome.panes.drag.is_some_and(|drag| drag.pane == pane);
        let mut line = div()
            .id(("pane-divider-line", pane as usize))
            .absolute()
            .top(tokens::SPACE_6)
            .bottom(tokens::SPACE_6)
            .left(tokens::SPACE_4)
            .w(tokens::SPACE_2)
            .rounded_full()
            .bg(crate::appearance::rgb(Color::AccentText))
            .opacity(if showing { 0.72 } else { 0. })
            .group_hover(group.clone(), |s| s.opacity(0.65));
        let mut transition = crate::controls::transition(120, None);
        transition.easing = crate::motion::ease;
        line.interactivity().set_style_transition(transition);
        let divider = div()
            .id(pane.label())
            .group(group)
            .child(line)
            .absolute()
            .top_0()
            .bottom_0()
            .w(tokens::SPACE_10)
            .map(|d| match pane {
                Pane::Sidebar => d.left(width),
                Pane::Inspector => d.right(width),
            })
            .occlude()
            .cursor_col_resize()
            .tab_index(0)
            .track_focus(self.chrome.panes.focus(pane))
            .on_key_down(cx.listener(move |v, e, w, cx| v.divider_key(pane, e, w, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, event: &gpui::MouseDownEvent, w, cx| {
                    v.chrome.panes.focus(pane).focus(w);
                    if event.click_count == 2 {
                        v.save_pane_width(pane, pane.limits().1, cx);
                    } else {
                        let width = v.pane_width(pane, w);
                        v.chrome.panes.drag = Some(Drag {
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
            );
        Description::new(pane.label(), Role::Splitter, pane.label())
            .focused_with(self.chrome.panes.focus(pane).clone())
            .properties(|node| {
                let (min, _, max) = pane.limits();
                node.set_orientation(Orientation::Vertical);
                node.set_min_numeric_value(min.into());
                node.set_max_numeric_value(max.into());
                node.set_numeric_value(current.into());
                node.set_numeric_value_step(f64::from(f32::from(tokens::DIVIDER_KEY_STEP)));
            })
            .actions(
                &[Action::Increment, Action::Decrement, Action::SetValue],
                Rc::new(cx.listener(move |view, request: &ActionRequest, w, cx| {
                    let current = view.pane_width(pane, w);
                    match (request.action, &request.data) {
                        (Action::Increment, _) => view.adjust_pane(
                            pane,
                            current + f32::from(tokens::DIVIDER_KEY_STEP),
                            w,
                            cx,
                        ),
                        (Action::Decrement, _) => view.adjust_pane(
                            pane,
                            current - f32::from(tokens::DIVIDER_KEY_STEP),
                            w,
                            cx,
                        ),
                        (Action::SetValue, Some(ActionData::NumericValue(value)))
                            if value.is_finite() =>
                        {
                            view.adjust_pane(pane, *value as f32, w, cx);
                        }
                        _ => {}
                    }
                })),
            )
            .wrap(divider)
    }

    pub(super) fn drag_surface(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let drag = self.chrome.panes.drag?;
        Some(
            div()
                .id("drag-pane")
                .absolute()
                .inset_0()
                .occlude()
                .cursor_col_resize()
                .on_mouse_move(cx.listener(move |v, event: &gpui::MouseMoveEvent, w, cx| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        v.chrome.panes.drag = None;
                        cx.notify();
                        return;
                    }
                    let width = v.drag_width(drag, event.position.x.into(), w);
                    v.chrome.panes.drag = Some(Drag { width, ..drag });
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
        if let Some(drag) = self.chrome.panes.drag.take() {
            let width = self.drag_width(drag, e.position.x.into(), w);
            if width != drag.start_width {
                self.save_pane_width(drag.pane, width, cx);
            }
            cx.notify();
        }
    }
}
