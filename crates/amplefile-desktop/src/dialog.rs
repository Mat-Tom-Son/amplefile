//! File-window dialogs share a focus stack, command buttons and motion policy.
use crate::version_history::HistoryDialog;
use crate::{controls::Button, motion::DialogEntrance, tabs::FileTabs};
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, IntoElement, KeyBinding, MouseButton,
    Render, SharedString, Window, actions, div, prelude::*, px, relative,
};
use gpui_component::{
    ActiveTheme, IconName, Root, Sizable, StyledExt,
    button::{Button as IconButton, ButtonVariant, ButtonVariants},
    h_flex,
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

type AcceptFn = Rc<dyn Fn(&mut Window, &mut App) -> bool>;
type DismissFn = Box<dyn Fn(&mut Window, &mut App) -> bool>;

pub struct FileDialog {
    title: SharedString,
    content: Box<dyn Fn() -> AnyElement>,
    input: Option<Entity<InputState>>,
    confirm: Option<(SharedString, ButtonVariant, AcceptFn)>,
    on_close: Option<Box<dyn FnOnce(&mut App)>>,
    on_dismiss: Option<DismissFn>,
    on_back: Option<DismissFn>,
    history: Option<HistoryDialog>,
    width: f32,
}

impl FileDialog {
    pub fn new<E: IntoElement>(
        title: impl Into<SharedString>,
        content: impl Fn() -> E + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            content: Box::new(move || content().into_any_element()),
            input: None,
            confirm: None,
            on_close: None,
            on_dismiss: None,
            on_back: None,
            history: None,
            width: 480.,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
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

    pub(super) fn history(mut self, history: HistoryDialog) -> Self {
        self.history = Some(history);
        self
    }

    pub fn select_input(mut self, input: Entity<InputState>) -> Self {
        self.input = Some(input);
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

    pub fn show(self, w: &mut Window, cx: &mut App) {
        let Some(tabs) = tabs(w, cx) else { return };
        let layer = tabs.read(cx).dialogs.clone();
        // A menu restores focus after its click callback returns. Capture that
        // settled origin, so Escape takes the person back to the file window.
        w.defer(cx, move |w, cx| {
            layer.update(cx, |dialogs, cx| {
                let previous = w.focused(cx);
                let origin = dialogs
                    .stack
                    .last()
                    .map(|entry| entry.focus.clone())
                    .or_else(|| tabs.read(cx).front_focus(cx));
                let focus = cx.focus_handle();
                focus.focus(w);
                dialogs.stack.push(Entry {
                    dialog: self,
                    focus,
                    previous,
                    origin,
                    entrance: DialogEntrance::new(),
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
}

#[derive(Default)]
pub struct DialogLayer {
    stack: Vec<Entry>,
}

fn tabs(w: &Window, cx: &App) -> Option<Entity<FileTabs>> {
    Root::read(w, cx).view().clone().downcast::<FileTabs>().ok()
}

fn layer(w: &Window, cx: &App) -> Option<Entity<DialogLayer>> {
    Some(tabs(w, cx)?.read(cx).dialogs.clone())
}

fn notify_file_view(w: &Window, cx: &mut App) {
    if let Some(tabs) = tabs(w, cx)
        && let Some(view) = tabs.read(cx).front_view()
    {
        let id = view.entity_id();
        cx.notify(id);
    }
}

pub(super) fn current_history(w: &Window, cx: &App) -> Option<(HistoryDialog, SharedString)> {
    let layer = layer(w, cx)?;
    let entry = layer.read(cx).stack.last()?;
    Some((entry.dialog.history.clone()?, entry.dialog.title.clone()))
}

pub(super) fn accept_history(w: &mut Window, cx: &mut App) {
    let Some(layer) = layer(w, cx) else { return };
    let scope = layer
        .read(cx)
        .stack
        .last()
        .filter(|entry| matches!(entry.dialog.history, Some(HistoryDialog::Restore)))
        .map(|entry| entry.focus.clone());
    if let Some(scope) = scope {
        submit(&layer, &scope, w, cx);
    }
}

fn submit(layer: &Entity<DialogLayer>, scope: &FocusHandle, w: &mut Window, cx: &mut App) {
    let Some((_, _, accept)) = layer
        .read(cx)
        .stack
        .last()
        .filter(|entry| &entry.focus == scope)
        .and_then(|entry| entry.dialog.confirm.clone())
    else {
        return;
    };
    if accept(w, cx) && layer.read(cx).is_top(scope) {
        layer.update(cx, |dialogs, cx| dialogs.pop(w, cx));
    }
}

pub fn active(w: &Window, cx: &App) -> bool {
    layer(w, cx).is_some_and(|layer| !layer.read(cx).stack.is_empty())
}

pub fn close(w: &mut Window, cx: &mut App) {
    if let Some(layer) = layer(w, cx) {
        layer.update(cx, |layer, cx| layer.pop(w, cx));
    }
}

impl DialogLayer {
    fn is_top(&self, scope: &FocusHandle) -> bool {
        self.stack.last().is_some_and(|entry| &entry.focus == scope)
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

    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.stack.last().is_some_and(|entry| {
            entry
                .dialog
                .on_dismiss
                .as_ref()
                .is_none_or(|dismiss| dismiss(w, cx))
        }) {
            self.pop(w, cx);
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

impl Render for DialogLayer {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut layer = div().absolute().inset_0();
        let last = self.stack.len().saturating_sub(1);
        for (i, entry) in self.stack.iter_mut().enumerate() {
            let focused = entry.focus.clone();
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
            let dialog = &entry.dialog;
            let fraction = entry.entrance.sample(w);
            let dismissible = dialog.confirm.is_none();
            let backdrop = div()
                .id(("dialog-backdrop", i))
                .absolute()
                .inset_0()
                .occlude()
                .when(i == last, |d| d.bg(cx.theme().overlay))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        if dismissible && i + 1 == s.stack.len() {
                            s.dismiss(w, cx);
                        }
                    }),
                );
            let width = (w.viewport_size().width - px(32.))
                .min(px(dialog.width))
                .max(px(1.));
            let top = w.viewport_size().height / 10. + px(30. * fraction + i as f32 * 16.);
            let mut card = v_flex()
                .id(("dialog-card", i))
                .key_context("FileDialog")
                .track_focus(&entry.focus)
                .tab_group()
                .occlude()
                .w(width)
                .max_h(w.viewport_size().height - top - px(16.))
                .min_h(px(96.))
                .mt(top)
                .p(px(24.))
                .gap(px(16.))
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .rounded(cx.theme().radius_lg)
                .shadow_xl()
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
                }))
                .child(
                    div()
                        .font_semibold()
                        .line_height(relative(1.))
                        .child(dialog.title.clone()),
                )
                .child(
                    v_flex()
                        .id(("dialog-body", i))
                        .min_h_0()
                        .overflow_y_scroll()
                        .child((dialog.content)()),
                );
            if let Some((label, variant, _)) = &dialog.confirm {
                let owner = cx.weak_entity();
                let submit = move |w: &mut Window, cx: &mut App| {
                    if let Some(owner) = owner.upgrade() {
                        submit(&owner, &focused, w, cx);
                    }
                };
                card = card
                    .on_action({
                        let submit = submit.clone();
                        move |_: &Accept, w, cx| {
                            submit(w, cx);
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("cancel")
                                    .key_context("DialogCancel")
                                    .label("Cancel")
                                    .on_click(|_, w, cx| close(w, cx)),
                            )
                            .child(
                                Button::new("confirm")
                                    .label(label.clone())
                                    .command_variant(*variant)
                                    .on_click(move |_, w, cx| submit(w, cx)),
                            ),
                    );
            } else {
                let layer = cx.weak_entity();
                card = card.child(
                    IconButton::new("close")
                        .absolute()
                        .top(px(14.))
                        .right(px(14.))
                        .small()
                        .ghost()
                        .icon(IconName::Close)
                        .on_click(move |_, w, cx| {
                            let _ = layer.update(cx, |layer, cx| layer.dismiss(w, cx));
                        }),
                );
            }
            layer = layer.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .justify_center()
                    .items_start()
                    .opacity(fraction)
                    .child(backdrop)
                    .child(card),
            );
        }
        layer
    }
}
