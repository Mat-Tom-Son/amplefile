//! Window controls use the desktop's layout while the file window owns menus.
use crate::appearance::theme::Color;
use crate::{appearance, controls::ControlFeedback};
use amplefile_desktop::ui::tokens::{LINUX_TITLEBAR_HEIGHT, SMALL_ICON, SPACE_8, WINDOW_BUTTON_SIZE};
use amplefile_platform::WindowButton;
use gpui::{
    App, ClickEvent, Div, MouseButton, ParentElement, Styled, Window, div, prelude::*, svg,
};
use gpui_component::InteractiveElementExt;

pub(super) fn titlebar(
    window: &mut Window,
    cx: &mut App,
    badge: Div,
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
        .px(SPACE_8)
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
        .child(badge)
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
