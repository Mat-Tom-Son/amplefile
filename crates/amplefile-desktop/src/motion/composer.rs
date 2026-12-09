use super::{MENU_ENTRANCE, OutgoingOverlay, OverlayExit, appearance, menu_paint};
use gpui::{AnyElement, App, Div, PaintCapture, Window, deferred, div, point, prelude::*};
use gpui_component::StyledExt;
use std::{cell::RefCell, time::Instant};

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Model,
    Context,
}

#[derive(Default)]
pub(crate) struct ComposerMotion {
    pub model: PaintCapture,
    pub context: PaintCapture,
    state: RefCell<(Option<Menu>, Option<OutgoingOverlay>)>,
}

impl ComposerMotion {
    pub fn exit(&self, model: bool, context: bool, agent: bool, w: &Window) -> Option<AnyElement> {
        let next = if model {
            Some(Menu::Model)
        } else if context {
            Some(Menu::Context)
        } else {
            None
        };
        let (prior, outgoing) = &mut *self.state.borrow_mut();
        if appearance::reduce_motion() || next.is_some() {
            *outgoing = None;
        } else if let Some(previous) = *prior {
            let (capture, right) = match previous {
                Menu::Model => (self.model.clone(), agent),
                Menu::Context => (self.context.clone(), true),
            };
            let origin = point(if right { 1. } else { 0. }, 1.);
            *outgoing = Some(OutgoingOverlay::new(
                capture,
                OverlayExit::Menu { origin },
                Instant::now(),
            ));
        }
        *prior = next;
        let paint = outgoing.as_ref()?.paint(w);
        if paint.is_none() {
            *outgoing = None;
        }
        paint.map(|paint| deferred(paint).with_priority(1).into_any_element())
    }
}

pub(crate) fn composer_menu(
    surface: Div,
    capture: PaintCapture,
    right: bool,
    cx: &App,
) -> AnyElement {
    use gpui::AnimationExt;
    let surface = div().popover_style(cx).p_3().child(surface);
    if appearance::reduce_motion() {
        return surface.into_any_element();
    }
    surface
        .capture_paint(capture)
        .with_animation(
            "composer-menu-rise",
            gpui::Animation::new(MENU_ENTRANCE),
            move |surface, t| {
                let (mut transform, opacity) = menu_paint(t, true);
                if right {
                    transform.origin.x = 1.;
                }
                surface.paint_transform(transform).opacity(opacity)
            },
        )
        .into_any_element()
}
