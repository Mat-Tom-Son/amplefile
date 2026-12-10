//! File-window dialogs share a focus stack, command buttons and motion policy.
use crate::semantics::{self, Description};
use crate::{
    controls::Button,
    motion::{DialogEntrance, DialogMotion, OutgoingOverlay, OverlayExit},
    tabs::FileTabs,
};
use accesskit::Role;
use amplefile_desktop::ui::{ButtonSize, DialogFrame, IconButton, IconButtonSize, tokens::*};
use gpui::{
    AnyElement, App, Context, Entity, EntityId, FocusHandle, Focusable, IntoElement, KeyBinding,
    MouseButton, PaintCapture, PaintSnapshot, Pixels, Render, SharedString, Window, actions, div,
    prelude::*,
};
use gpui_component::{
    Disableable, Root,
    button::ButtonVariant,
    input::{InputState, SelectAll},
    v_flex,
};
use std::rc::Rc;

actions!(
    file_dialog,
    [Dismiss, Back, Accept, NextControl, PreviousControl]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Dismiss, Some("FileDialog")),
        KeyBinding::new("alt-left", Back, Some("FileDialog")),
        KeyBinding::new("enter", Accept, Some("FileDialog")),
        KeyBinding::new("enter", Dismiss, Some("DialogCancel")),
        KeyBinding::new("tab", NextControl, Some("FileDialog")),
        KeyBinding::new("shift-tab", PreviousControl, Some("FileDialog")),
    ]);
}

type ConfirmEnabled = Rc<dyn Fn(&App) -> bool>;
type OnClose = Box<dyn FnOnce(&mut App)>;
type AcceptFn = Rc<dyn Fn(&mut Window, &mut App) -> bool>;
type DismissFn = Box<dyn Fn(&mut Window, &mut App) -> bool>;

pub struct FileDialog {
    title: SharedString,
    owner: Option<EntityId>,
    content: Box<dyn Fn() -> AnyElement>,
    input: Option<Entity<InputState>>,
    initial_focus: Option<FocusHandle>,
    close_with_tab_shortcut: bool,
    confirm: Option<(SharedString, ButtonVariant, AcceptFn)>,
    confirm_enabled: Option<ConfirmEnabled>,
    title_close: bool,
    on_close: Option<OnClose>,
    settings: Option<Entity<crate::settings::Settings>>,
    surface: Option<(Pixels, Option<Pixels>)>,
    blocked: Option<Rc<dyn Fn() -> bool>>,
    sheet_top: Option<Pixels>,
    motion: DialogMotion,
    on_dismiss: Option<DismissFn>,
    on_back: Option<DismissFn>,
    width: Pixels,
}

impl FileDialog {
    pub fn new<E: IntoElement>(
        title: impl Into<SharedString>,
        content: impl Fn() -> E + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            owner: None,
            content: Box::new(move || content().into_any_element()),
            input: None,
            initial_focus: None,
            close_with_tab_shortcut: false,
            confirm: None,
            confirm_enabled: None,
            title_close: false,
            on_close: None,
            settings: None,
            surface: None,
            blocked: None,
            sheet_top: None,
            motion: DialogMotion::Modal,
            on_dismiss: None,
            on_back: None,
            width: DIALOG_WIDTH,
        }
    }

    pub fn message(title: impl Into<SharedString>, message: impl Into<SharedString>) -> Self {
        let message = message.into();
        Self::new(title, move || {
            semantics::text(
                "message",
                message.to_string(),
                DialogFrame::paragraph(crate::appearance::ui(), message.clone()),
            )
        })
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = width;
        self
    }

    pub fn on_dismiss(mut self, dismiss: impl Fn(&mut Window, &mut App) -> bool + 'static) -> Self {
        self.on_dismiss = Some(Box::new(dismiss));
        self
    }

    pub fn on_back(mut self, back: impl Fn(&mut Window, &mut App) -> bool + 'static) -> Self {
        self.on_back = Some(Box::new(back));
        self
    }

    pub fn owned_by(mut self, owner: EntityId) -> Self {
        self.owner = Some(owner);
        self
    }

    pub fn select_input(mut self, input: Entity<InputState>) -> Self {
        self.input = Some(input);
        self.title_close = true;
        self
    }

    pub fn initial_focus(mut self, focus: FocusHandle) -> Self {
        self.initial_focus = Some(focus);
        self
    }

    pub fn close_with_tab_shortcut(mut self) -> Self {
        self.close_with_tab_shortcut = true;
        self
    }

    pub fn confirm_when(mut self, enabled: impl Fn(&App) -> bool + 'static) -> Self {
        self.confirm_enabled = Some(Rc::new(enabled));
        self
    }

    pub fn block_while(mut self, blocked: impl Fn() -> bool + 'static) -> Self {
        self.blocked = Some(Rc::new(blocked));
        self
    }

    pub fn surface(mut self, width: Pixels, height: Pixels) -> Self {
        self.surface = Some((width, Some(height)));
        self
    }

    pub fn custom_sheet(mut self, width: Pixels) -> Self {
        self.surface = Some((width, None));
        self
    }

    pub fn anchored_sheet(mut self, width: Pixels, top: Pixels) -> Self {
        self.surface = Some((width, None));
        self.sheet_top = Some(top);
        self.motion = DialogMotion::Sheet;
        self
    }

    pub fn review(mut self) -> Self {
        self.motion = DialogMotion::Review;
        self
    }

    pub fn settings(mut self, view: Entity<crate::settings::Settings>) -> Self {
        self.settings = Some(view);
        self
    }

    pub fn on_close(mut self, close: impl FnOnce(&mut App) + 'static) -> Self {
        self.on_close = Some(Box::new(close));
        self
    }

    pub fn confirm(
        mut self,
        label: impl Into<SharedString>,
        variant: ButtonVariant,
        accept: impl Fn(&mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.confirm = Some((label.into(), variant, Rc::new(accept)));
        self
    }

    fn can_confirm(&self, cx: &App) -> bool {
        !self.blocked.as_ref().is_some_and(|check| check())
            && self.confirm_enabled.as_ref().is_none_or(|check| check(cx))
    }

    pub fn show(self, w: &mut Window, cx: &mut App) {
        let Some(tabs) = tabs(w, cx) else { return };
        let layer = tabs.read(cx).dialogs.clone();
        // A menu restores focus after its click callback returns. Capture that
        // settled origin, so Escape takes the person back to the file window.
        w.defer(cx, move |w, cx| {
            layer.update(cx, |dialogs, cx| {
                dialogs.backdrop_exit = None;
                dialogs.card_exit = None;
                let previous = w.focused(cx);
                let origin = dialogs
                    .stack
                    .last()
                    .map(|entry| entry.focus.clone())
                    .or_else(|| tabs.read(cx).front_focus(cx));
                let focus = cx.focus_handle();
                focus.focus(w);
                let focus_cancel = self.input.is_none()
                    && self
                        .confirm
                        .as_ref()
                        .is_some_and(|(_, variant, _)| *variant == ButtonVariant::Danger);
                dialogs.stack.push(Entry {
                    dialog: self,
                    focus,
                    previous,
                    origin,
                    entrance: DialogEntrance::new(),
                    backdrop_opacity: 0.,
                    card_paint: PaintCapture::default(),
                    focus_cancel,
                });
                notify_file_view(w, cx);
                cx.notify();
            })
        });
    }
}

struct Entry {
    dialog: FileDialog,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    origin: Option<FocusHandle>,
    entrance: DialogEntrance,
    backdrop_opacity: f32,
    card_paint: PaintCapture,
    focus_cancel: bool,
}

#[derive(Default)]
pub struct DialogLayer {
    stack: Vec<Entry>,
    backdrop_exit: Option<(f32, DialogMotion)>,
    card_exit: Option<OutgoingOverlay>,
    popup_exit: Option<OutgoingOverlay>,
}

fn tabs(w: &Window, cx: &App) -> Option<Entity<FileTabs>> {
    w.root::<Root>()??
        .read(cx)
        .view()
        .clone()
        .downcast::<FileTabs>()
        .ok()
}

fn layer(w: &Window, cx: &App) -> Option<Entity<DialogLayer>> {
    Some(tabs(w, cx)?.read(cx).dialogs.clone())
}

pub(crate) fn exit_popup(capture: PaintSnapshot, w: &Window, cx: &mut App) {
    if !crate::appearance::reduce_motion()
        && let Some(layer) = layer(w, cx)
    {
        layer.update(cx, |layer, cx| {
            layer.popup_exit = Some(OutgoingOverlay::new(
                capture,
                OverlayExit::Menu {
                    origin: gpui::point(0., 0.),
                },
            ));
            cx.notify();
        });
    }
}

pub(crate) fn clear_popup_exit(w: &Window, cx: &mut App) {
    if let Some(layer) = layer(w, cx)
        && layer.read(cx).popup_exit.is_some()
    {
        layer.update(cx, |layer, cx| {
            layer.popup_exit = None;
            cx.notify();
        });
    }
}

fn notify_file_view(w: &Window, cx: &mut App) {
    if let Some(tabs) = tabs(w, cx)
        && let Some(view) = tabs.read(cx).front_view()
    {
        let id = view.entity_id();
        cx.notify(id);
    }
}

fn submit(layer: &Entity<DialogLayer>, scope: &FocusHandle, w: &mut Window, cx: &mut App) {
    let Some((_, _, accept)) = layer
        .read(cx)
        .stack
        .last()
        .filter(|entry| &entry.focus == scope && entry.dialog.can_confirm(cx))
        .and_then(|entry| entry.dialog.confirm.clone())
    else {
        return;
    };
    if accept(w, cx) && layer.read(cx).is_top(scope) {
        layer.update(cx, |dialogs, cx| dialogs.pop(w, cx));
    }
}

pub(crate) fn submit_owned(owner: EntityId, w: &mut Window, cx: &mut App) {
    let Some(layer) = layer(w, cx) else { return };
    let Some(scope) = layer
        .read(cx)
        .stack
        .last()
        .filter(|entry| entry.dialog.owner == Some(owner))
        .map(|entry| entry.focus.clone())
    else {
        return;
    };
    submit(&layer, &scope, w, cx);
}

pub fn active(w: &Window, cx: &App) -> bool {
    layer(w, cx).is_some_and(|layer| layer.read(cx).is_active())
}

pub fn settings(w: &Window, cx: &App) -> Option<Entity<crate::settings::Settings>> {
    layer(w, cx)?
        .read(cx)
        .stack
        .iter()
        .rev()
        .find_map(|entry| entry.dialog.settings.clone())
}

pub fn can_show(w: &Window, cx: &App) -> bool {
    layer(w, cx).is_some()
}

pub fn close(w: &mut Window, cx: &mut App) {
    if let Some(layer) = layer(w, cx) {
        layer.update(cx, |layer, cx| layer.pop(w, cx));
    }
}

pub fn refresh(w: &Window, cx: &mut App) {
    if let Some(layer) = layer(w, cx) {
        layer.update(cx, |_, cx| cx.notify());
    }
}

pub fn close_owned(owner: EntityId, w: &mut Window, cx: &mut App) {
    if let Some(layer) = layer(w, cx) {
        layer.update(cx, |layer, cx| {
            let Some(index) = layer
                .stack
                .iter()
                .position(|entry| entry.dialog.owner == Some(owner))
            else {
                return;
            };
            if index + 1 == layer.stack.len() {
                layer.pop(w, cx);
            } else {
                let entry = layer.stack.remove(index);
                let above = &mut layer.stack[index];
                above.previous = entry.previous;
                above.origin = entry.origin;
                if let Some(close) = entry.dialog.on_close {
                    cx.defer(close);
                }
                notify_file_view(w, cx);
                cx.notify();
            }
        });
    }
}

fn dismiss(w: &mut Window, cx: &mut App) {
    if let Some(layer) = layer(w, cx) {
        layer.update(cx, |dialogs, cx| dialogs.dismiss(w, cx));
    }
}

impl DialogLayer {
    pub(super) fn is_active(&self) -> bool {
        !self.stack.is_empty()
    }

    fn is_top(&self, scope: &FocusHandle) -> bool {
        self.stack.last().is_some_and(|entry| &entry.focus == scope)
    }

    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.stack.last().is_some_and(|entry| {
            !entry
                .dialog
                .blocked
                .as_ref()
                .is_some_and(|blocked| blocked())
                && entry
                    .dialog
                    .on_dismiss
                    .as_ref()
                    .is_none_or(|dismiss| dismiss(w, cx))
        }) {
            self.pop(w, cx);
        }
    }

    fn focus_control(&self, advance: fn(&mut Window), w: &mut Window, cx: &App) {
        let Some(entry) = self.stack.last() else {
            return;
        };
        advance(w);
        let first = w.focused(cx);
        while !entry.focus.contains_focused(w, cx) {
            advance(w);
            if w.focused(cx) == first {
                entry.focus.focus(w);
                break;
            }
        }
    }

    fn pop(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.stack.pop() {
            if !crate::appearance::reduce_motion()
                && let Some(paint) = entry.card_paint.snapshot(w)
            {
                self.backdrop_exit = None;
                let exit = if entry.dialog.sheet_top.is_some() {
                    OverlayExit::Menu {
                        origin: gpui::point(0.5, 0.5),
                    }
                } else {
                    if self.stack.is_empty() {
                        self.backdrop_exit = Some((entry.backdrop_opacity, entry.dialog.motion));
                    }
                    OverlayExit::Dialog
                };
                self.card_exit = Some(OutgoingOverlay::new(paint, exit));
            }
            // A context menu's focus handle might already have left the tree.
            // Restore a surviving child, or the owning tab / parent dialog.
            let restore = entry
                .previous
                .filter(|focus| {
                    entry
                        .origin
                        .as_ref()
                        .is_some_and(|origin| origin.contains(focus, w))
                })
                .or(entry.origin);
            if let Some(focus) = restore {
                focus.focus(w);
            }
            if let Some(close) = entry.dialog.on_close {
                cx.defer(close);
            }
            notify_file_view(w, cx);
            cx.notify();
        }
    }

    fn back(&self, w: &mut Window, cx: &mut App) -> bool {
        let Some(entry) = self.stack.last() else {
            return false;
        };
        if entry
            .dialog
            .on_back
            .as_ref()
            .is_some_and(|back| back(w, cx))
        {
            entry.focus.focus(w);
            return true;
        }
        false
    }
}

fn backdrop_paint(opacity: f32, motion: DialogMotion) -> gpui::Div {
    let review = motion == DialogMotion::Review;
    let shade = if review {
        crate::appearance::theme::review_backdrop(crate::appearance::is_light())
    } else {
        crate::appearance::modal_backdrop()
    };
    let radius = if review { SPACE_3 } else { SPACE_2 };
    div()
        .absolute()
        .inset_0()
        .opacity(opacity)
        .child(
            gpui::canvas(
                |_, _, _| (),
                move |bounds, (), w, _| {
                    w.paint_backdrop_blur(bounds, radius);
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(div().absolute().inset_0().bg(shade))
}

impl Render for DialogLayer {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut layer = div().absolute().inset_0();
        if let Some((shade, motion)) = self.backdrop_exit
            && let Some(card) = self.card_exit.as_mut()
        {
            let fade = crate::motion::dialog_exit_opacity(
                card.elapsed(w),
                crate::appearance::reduce_motion(),
            ) * shade;
            if fade > 0. {
                layer = layer.child(backdrop_paint(fade, motion));
            } else {
                self.backdrop_exit = None;
            }
        }
        let last = self.stack.len().saturating_sub(1);
        for (i, entry) in self.stack.iter_mut().enumerate() {
            let focused = entry.focus.clone();
            if i == last
                && let Some(initial) = entry.dialog.initial_focus.take()
            {
                let layer = cx.weak_entity();
                let scope = focused.clone();
                w.on_next_frame(move |w, cx| {
                    if scope.is_focused(w)
                        && layer
                            .upgrade()
                            .is_some_and(|layer| layer.read(cx).is_top(&scope))
                    {
                        initial.focus(w);
                    }
                });
            }
            if i == last
                && let Some(input) = entry.dialog.input.take()
            {
                // The input's action handlers exist after its first rendered frame.
                let layer = cx.weak_entity();
                let scope = focused.clone();
                w.on_next_frame(move |w, cx| {
                    if layer
                        .upgrade()
                        .is_some_and(|layer| layer.read(cx).is_top(&scope))
                    {
                        input.update(cx, |field, cx| field.focus(w, cx));
                        input
                            .read(cx)
                            .focus_handle(cx)
                            .dispatch_action(&SelectAll, w, cx);
                    }
                });
            }
            if i == last && std::mem::take(&mut entry.focus_cancel) {
                let layer = cx.weak_entity();
                let scope = focused.clone();
                w.on_next_frame(move |w, cx| {
                    if let Some(layer) = layer.upgrade()
                        && layer.read(cx).is_top(&scope)
                        && scope.is_focused(w)
                    {
                        layer.read(cx).focus_control(Window::focus_next, w, cx);
                    }
                });
            }
            let dialog = &entry.dialog;
            let (shade, fraction) = entry.entrance.sample(w, dialog.motion);
            entry.backdrop_opacity = shade;
            let dismissible = dialog.confirm.is_none();
            let backdrop = div()
                .id(("dialog-backdrop", i))
                .absolute()
                .inset_0()
                .occlude()
                .when(i == last && dialog.sheet_top.is_none(), |d| {
                    d.child(backdrop_paint(shade, dialog.motion))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        if dismissible && i + 1 == s.stack.len() {
                            s.dismiss(w, cx);
                        }
                    }),
                );
            let ui = crate::appearance::ui();
            let available = w.viewport_size();
            let width = (available.width - DIALOG_VIEWPORT_INSET)
                .min(dialog.surface.map_or(dialog.width, |(width, _)| width))
                .max(SPACE_1);
            let max_height = (available.height - DIALOG_VIEWPORT_INSET).max(SPACE_1);
            let mut card = ui
                .metrics
                .text(v_flex(), Text::Settings)
                .id(("dialog-card", i))
                .key_context("FileDialog")
                .track_focus(&entry.focus)
                .tab_group()
                .occlude()
                .paint_transform(crate::motion::dialog_card_transform(
                    fraction,
                    dialog.motion,
                ))
                .opacity(fraction)
                .when(!ui.reduce_motion, |card| {
                    card.capture_paint(entry.card_paint.clone())
                })
                .w(width)
                .max_h(max_height)
                .when_some(dialog.sheet_top, |card, top| card.mt(top))
                .when_some(
                    dialog.surface.and_then(|(_, height)| height),
                    |card, height| card.h(height.min(max_height)),
                )
                .when(dialog.surface.is_none(), |card| {
                    let close = (dialog.title_close || dialog.confirm.is_none()).then(|| {
                        let label = format!("Close {}", dialog.title);
                        let control = IconButton::new(ui, "close", label.clone(), "close")
                            .size(IconButtonSize::DialogClose)
                            .build();
                        Description::new("close", Role::Button, label)
                            .press(control, |_, w, cx| dismiss(w, cx))
                    });
                    let title =
                        Description::new("dialog-title", Role::Heading, dialog.title.to_string())
                            .wrap(div().child(dialog.title.clone()));
                    DialogFrame::chrome(ui, card).child(DialogFrame::header(
                        ui,
                        title,
                        close,
                        dialog.confirm.is_some() && !dialog.title_close,
                    ))
                })
                .map(DialogFrame::shell)
                .font_family(crate::appearance::interface_family())
                .on_action(cx.listener(|s, _: &NextControl, w, cx| {
                    s.focus_control(Window::focus_next, w, cx);
                    cx.stop_propagation();
                }))
                .on_action(cx.listener(|s, _: &PreviousControl, w, cx| {
                    s.focus_control(Window::focus_prev, w, cx);
                    cx.stop_propagation();
                }))
                .on_action(cx.listener(|s, _: &Dismiss, w, cx| {
                    if !s.back(w, cx) {
                        s.dismiss(w, cx);
                    }
                    cx.stop_propagation();
                }))
                .on_action(cx.listener(|s, _: &Back, w, cx| {
                    s.back(w, cx);
                    cx.stop_propagation();
                }));
            if dialog.close_with_tab_shortcut {
                card = card.on_action(cx.listener(|s, _: &crate::tabs::CloseTab, w, cx| {
                    s.dismiss(w, cx);
                    cx.stop_propagation();
                }));
            }
            card = if dialog.surface.is_some() {
                card.child((dialog.content)())
            } else {
                card.child(
                    v_flex()
                        .id(("dialog-body", i))
                        .min_h_0()
                        .overflow_y_scroll()
                        .child((dialog.content)()),
                )
            };
            if let Some((label, variant, _)) = &dialog.confirm {
                let blocked = dialog.blocked.as_ref().is_some_and(|check| check());
                let enabled = dialog.can_confirm(cx);
                let danger = *variant == ButtonVariant::Danger;
                let scope = focused.clone();
                let layer = cx.weak_entity();
                let submit = move |w: &mut Window, cx: &mut App| {
                    if let Some(layer) = layer.upgrade() {
                        submit(&layer, &focused, w, cx);
                    }
                };
                card = card
                    .on_action({
                        let submit = submit.clone();
                        move |_: &Accept, w, cx| {
                            if danger && scope.is_focused(w) {
                                dismiss(w, cx);
                            } else {
                                submit(w, cx);
                            }
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        DialogFrame::footer()
                            .child(
                                Button::new("cancel")
                                    .design(ButtonSize::Dialog)
                                    .accessible()
                                    .key_context("DialogCancel")
                                    .label("Cancel")
                                    .disabled(blocked)
                                    .on_click(|_, w, cx| dismiss(w, cx)),
                            )
                            .child(
                                Button::new("confirm")
                                    .design(ButtonSize::Dialog)
                                    .accessible()
                                    .label(label.clone())
                                    .disabled(!enabled)
                                    .command_variant(*variant)
                                    .when(danger && enabled, |button| {
                                        use crate::appearance::{is_light, theme};
                                        button
                                            .bg(gpui::rgb(if is_light() {
                                                theme::LIGHT_DIALOG_DANGER
                                            } else {
                                                theme::DARK_DIALOG_DANGER
                                            }))
                                            .text_color(gpui::rgb(theme::ON_ACCENT))
                                    })
                                    .on_click(move |_, w, cx| submit(w, cx)),
                            ),
                    );
            }
            let card = if i == last {
                Description::new(("modal", i), Role::Dialog, dialog.title.to_string())
                    .focused_with(entry.focus.clone())
                    .modal()
                    .wrap(card)
                    .into_any_element()
            } else {
                card.into_any_element()
            };
            layer = layer.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .justify_center()
                    .when(dialog.sheet_top.is_some(), |d| d.items_start())
                    .when(dialog.sheet_top.is_none(), |d| d.items_center())
                    .child(backdrop)
                    .child(card),
            );
        }
        for exit in [&mut self.card_exit, &mut self.popup_exit] {
            if let Some(effect) = exit {
                if let Some(paint) = effect.paint(w) {
                    layer = layer.child(paint);
                } else {
                    *exit = None;
                }
            }
        }
        layer
    }
}
