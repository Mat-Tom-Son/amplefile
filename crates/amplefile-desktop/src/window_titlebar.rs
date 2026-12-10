//! Window controls use the desktop's layout while the file window owns menus.
use crate::appearance::theme::Color;
use crate::{appearance, controls::ControlFeedback};
use amplefile_desktop::ui::{
    WindowBrand,
    tokens::{
        LINUX_TITLEBAR_HEIGHT, SMALL_ICON, SPACE_4, SPACE_6, SPACE_8, SPACE_10, WINDOW_BUTTON_SIZE,
    },
};
use amplefile_platform::WindowButton;
use gpui::{
    App, ClickEvent, MouseButton, ParentElement, ResizeEdge, Styled, Window, div, prelude::*, svg,
};
use gpui_component::InteractiveElementExt;

pub(super) fn titlebar(
    window: &mut Window,
    cx: &mut App,
    menus: impl IntoElement,
) -> impl IntoElement {
    let buttons = appearance::window_buttons();
    let maximized = window.is_maximized();
    let drag = window.use_keyed_state("titlebar-drag", cx, |_, _| false);
    div()
        .id("title-bar")
        .flex()
        .items_center()
        .h(LINUX_TITLEBAR_HEIGHT)
        .pl(if buttons.left.iter().any(Option::is_some) {
            SPACE_4
        } else {
            SPACE_10
        })
        .pr(SPACE_4)
        .gap(SPACE_8)
        .flex_shrink_0()
        .bg(crate::appearance::rgb(Color::Chrome))
        .text_color(crate::appearance::rgb(Color::ChromeText))
        .border_b_1()
        .border_color(crate::appearance::rgb(Color::ChromeBorder))
        .children(
            buttons
                .left
                .into_iter()
                .flatten()
                .map(|button| control(button, maximized)),
        )
        .child(crate::semantics::text(
            "window-brand",
            "AmpleFile",
            WindowBrand::render(appearance::ui(), appearance::rgb(Color::ChromeText))
                .font_family(appearance::interface_semibold_family()),
        ))
        .child(menus)
        .child(
            div()
                .id("titlebar-drag-region")
                .flex_1()
                .h_full()
                .on_double_click(|_: &ClickEvent, w, _| w.zoom_window())
                .on_mouse_down(MouseButton::Right, |event, w, _| {
                    w.show_window_menu(event.position)
                })
                .on_mouse_down(MouseButton::Left, {
                    let drag = drag.clone();
                    move |_, _, cx| drag.update(cx, |pending, _| *pending = true)
                })
                .on_mouse_up(MouseButton::Left, {
                    let drag = drag.clone();
                    move |_, _, cx| drag.update(cx, |pending, _| *pending = false)
                })
                .on_mouse_move(move |event, w, cx| {
                    let pending = drag.update(cx, |pending, _| std::mem::take(pending));
                    if pending && event.pressed_button == Some(MouseButton::Left) {
                        w.start_window_move();
                    }
                }),
        )
        .children(
            buttons
                .right
                .into_iter()
                .flatten()
                .map(|button| control(button, maximized)),
        )
}

fn control(button: WindowButton, maximized: bool) -> impl IntoElement {
    let (name, icon) = match (button, maximized) {
        (WindowButton::Minimize, _) => ("Minimize", "icons/window-minimize.svg"),
        (WindowButton::Maximize, true) => ("Restore", "icons/window-restore.svg"),
        (WindowButton::Maximize, false) => ("Maximize", "icons/window-maximize.svg"),
        (WindowButton::Close, _) => ("Close", "icons/window-close.svg"),
    };
    let control = div()
        .id(name)
        .size(WINDOW_BUTTON_SIZE)
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .filled_feedback(crate::appearance::rgb(Color::Button))
        .child(
            svg()
                .path(icon)
                .size(SMALL_ICON)
                .text_color(appearance::rgb(Color::ChromeText)),
        )
        .tooltip(move |_, cx| crate::controls::tooltip(name, cx));
    crate::semantics::Description::new(name, accesskit::Role::Button, name).press(
        control,
        move |_, w, cx| {
            cx.stop_propagation();
            match button {
                WindowButton::Minimize => w.minimize_window(),
                WindowButton::Maximize => w.zoom_window(),
                WindowButton::Close => w.remove_window(),
            }
        },
    )
}

/// Invisible client-side resize handles around the window perimeter when unmaximized.
pub(super) fn resize_handles(window: &Window) -> Option<Vec<gpui::AnyElement>> {
    if window.is_maximized() {
        return None;
    }
    let handle = |id: &'static str, edge: ResizeEdge, strip: gpui::Div| {
        strip
            .id(id)
            .absolute()
            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                w.start_window_resize(edge);
                cx.stop_propagation();
            })
            .into_any_element()
    };
    Some(vec![
        handle(
            "resize-left",
            ResizeEdge::Left,
            div()
                .top(SPACE_10)
                .bottom(SPACE_10)
                .left_0()
                .w(SPACE_6)
                .cursor_ew_resize(),
        ),
        handle(
            "resize-right",
            ResizeEdge::Right,
            div()
                .top(SPACE_10)
                .bottom(SPACE_10)
                .right_0()
                .w(SPACE_6)
                .cursor_ew_resize(),
        ),
        handle(
            "resize-bottom",
            ResizeEdge::Bottom,
            div()
                .left(SPACE_10)
                .right(SPACE_10)
                .bottom_0()
                .h(SPACE_6)
                .cursor_ns_resize(),
        ),
        handle(
            "resize-top",
            ResizeEdge::Top,
            div()
                .left(SPACE_10)
                .right(SPACE_10)
                .top_0()
                .h(SPACE_4)
                .cursor_ns_resize(),
        ),
        handle(
            "resize-top-left",
            ResizeEdge::TopLeft,
            div().top_0().left_0().size(SPACE_10).cursor_nwse_resize(),
        ),
        handle(
            "resize-top-right",
            ResizeEdge::TopRight,
            div().top_0().right_0().size(SPACE_10).cursor_nesw_resize(),
        ),
        handle(
            "resize-bottom-left",
            ResizeEdge::BottomLeft,
            div()
                .bottom_0()
                .left_0()
                .size(SPACE_10)
                .cursor_nesw_resize(),
        ),
        handle(
            "resize-bottom-right",
            ResizeEdge::BottomRight,
            div()
                .bottom_0()
                .right_0()
                .size(SPACE_10)
                .cursor_nwse_resize(),
        ),
    ])
}
