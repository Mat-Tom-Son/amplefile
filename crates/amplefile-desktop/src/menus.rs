//! Shared triggers and placement for accessible menus.
use crate::controls::Button;
use crate::semantics::{Click, Description};
use accesskit::Role;
use amplefile_desktop::ui::{ChatHeader, IconButton, IconButtonSize, icons, tokens};
use gpui::{
    AnyElement, App, Context, Corner, DismissEvent, ElementId, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point,
    RenderOnce, SharedString, StyleRefinement, Styled, Subscription, WeakEntity, Window, anchored,
    canvas, deferred, div, prelude::*, px,
};
use std::{cell::RefCell, rc::Rc};

mod popup;
pub(crate) use popup::{PopupMenu, PopupMenuItem, bind_keys};

pub(crate) type Builder = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;

#[derive(Default)]
struct OpenMenu {
    popup: Option<Entity<PopupMenu>>,
    dismissal: Option<Subscription>,
}

/// Coordinates dropdown dismissal within a window that has its own Escape action.
#[derive(Clone, Default)]
pub(crate) struct Dropdowns(Rc<RefCell<DropdownState>>);

#[derive(Default)]
struct DropdownState {
    active: Option<WeakEntity<OpenMenu>>,
    revision: u64,
}

impl Dropdowns {
    pub(crate) fn revision(&self) -> u64 {
        self.0.borrow().revision
    }

    fn changed(&self) {
        let mut state = self.0.borrow_mut();
        state.revision = state.revision.wrapping_add(1);
    }

    pub(crate) fn dismiss(&self, cx: &mut App) -> bool {
        let state = self
            .0
            .borrow_mut()
            .active
            .take()
            .and_then(|state| state.upgrade());
        let Some(popup) = state.and_then(|state| state.read(cx).popup.clone()) else {
            return false;
        };
        popup.update(cx, |_, cx| cx.emit(DismissEvent));
        true
    }
}

#[derive(gpui::IntoElement)]
pub(crate) struct MenuButton {
    id: ElementId,
    label: SharedString,
    role: Role,
    command_focus: Option<FocusHandle>,
    builder: Rc<Builder>,
    caption: Option<SharedString>,
    glyph: Option<(&'static str, IconButtonSize)>,
    dropdowns: Option<Dropdowns>,
    preserve_command_focus: bool,
    reveal: Option<(&'static str, FocusHandle)>,
}

impl MenuButton {
    pub(crate) fn action(
        focus: FocusHandle,
        builder: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        Self {
            id: "action-menu".into(),
            label: "Action".into(),
            role: Role::Button,
            command_focus: Some(focus),
            builder: Rc::new(builder),
            caption: None,
            glyph: Some(("more", IconButtonSize::Tool)),
            dropdowns: None,
            preserve_command_focus: false,
            reveal: None,
        }
    }

    pub(crate) fn popup(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        caption: impl Into<SharedString>,
        focus: FocusHandle,
        builder: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            role: Role::Button,
            command_focus: Some(focus),
            builder: Rc::new(builder),
            caption: Some(caption.into()),
            glyph: None,
            dropdowns: None,
            preserve_command_focus: false,
            reveal: None,
        }
    }

    pub(crate) fn select(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        selected: impl Into<SharedString>,
        focus: FocusHandle,
        builder: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        let selected = selected.into();
        Self {
            id: id.into(),
            label: name.into(),
            role: Role::ComboBox,
            command_focus: Some(focus),
            builder: Rc::new(builder),
            caption: Some(selected),
            glyph: None,
            dropdowns: None,
            preserve_command_focus: false,
            reveal: None,
        }
    }

    pub(crate) fn application(
        label: &'static str,
        focus: FocusHandle,
        builder: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        Self {
            id: label.into(),
            label: label.into(),
            role: Role::MenuItem,
            command_focus: Some(focus),
            builder: Rc::new(builder),
            caption: None,
            glyph: None,
            dropdowns: None,
            preserve_command_focus: false,
            reveal: None,
        }
    }

    pub(crate) fn in_dropdowns(mut self, dropdowns: &Dropdowns) -> Self {
        self.dropdowns = Some(dropdowns.clone());
        self
    }

    pub(crate) fn preserve_command_focus(mut self) -> Self {
        self.preserve_command_focus = true;
        self
    }

    pub(crate) fn icon(mut self, glyph: &'static str, size: IconButtonSize) -> Self {
        self.caption = None;
        self.glyph = Some((glyph, size));
        self
    }

    pub(crate) fn reveal_in(mut self, group: &'static str, row: FocusHandle) -> Self {
        self.reveal = Some((group, row));
        self
    }
}

impl RenderOnce for MenuButton {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = w.use_keyed_state(self.id.clone(), cx, |_, _| OpenMenu::default());
        let popup = state.read(cx).popup.clone();
        let open = popup.is_some();
        let focus = w
            .use_keyed_state(
                SharedString::from(format!("menu-trigger:{:?}", self.id)),
                cx,
                |_, cx| cx.focus_handle().tab_stop(true),
            )
            .read(cx)
            .clone();
        let trigger = focus.clone();
        let click = toggle(
            state,
            focus,
            self.command_focus,
            self.label.clone(),
            self.builder,
            self.dropdowns,
        );
        let desc = Description::new(self.id.clone(), self.role, self.label.to_string())
            .focused_with(trigger.clone())
            .properties(|node| {
                popup_properties(node, open);
                if self.role == Role::ComboBox
                    && let Some(caption) = &self.caption
                {
                    node.set_value(caption.to_string());
                }
            })
            .click(click.clone());
        let button = if let Some((glyph, size)) = self.glyph {
            IconButton::new(crate::appearance::ui(), self.id, self.label, glyph)
                .size(size)
                .selected(open)
                .build()
        } else {
            let text = self.caption.unwrap_or(self.label);
            div()
                .id(self.id)
                .flex()
                .items_center()
                .gap(tokens::SPACE_4)
                .px(tokens::SPACE_7)
                .py(tokens::SPACE_4)
                .rounded_md()
                .when(self.role == Role::ComboBox, |button| {
                    button.border_1().border_color(crate::appearance::rgb(
                        crate::appearance::theme::Color::Border,
                    ))
                })
                .child(text)
                .when(self.role == Role::ComboBox, |button| {
                    button.child(icons::glyph("chevron-down", tokens::SPACE_12))
                })
                .when(open, |button| {
                    button.bg(crate::appearance::rgb(
                        crate::appearance::theme::Color::ButtonHover,
                    ))
                })
                .hover(|style| {
                    style.bg(crate::appearance::rgb(
                        crate::appearance::theme::Color::ButtonHover,
                    ))
                })
        };
        let inset_focus = self.reveal.is_some();
        let button = button
            .relative()
            .track_focus(&trigger)
            .when_some(self.reveal, |button, (group, row)| {
                button
                    .when(!open && !row.is_focused(w), |button| button.opacity(0.))
                    .group_hover(group, |style| style.opacity(1.))
                    .in_focus(|style| style.opacity(1.))
            })
            .when(self.preserve_command_focus, |button| {
                button.capture_any_mouse_down(|event, w, _| {
                    if event.button == MouseButton::Left {
                        w.prevent_default();
                    }
                })
            })
            .focus(move |style| {
                let accent = crate::appearance::rgb(crate::appearance::theme::Color::AccentText);
                if inset_focus {
                    style.inset_outline(tokens::BORDER, accent)
                } else {
                    style.border_1().border_color(accent)
                }
            })
            .on_click(move |e, w, cx| click(e, w, cx))
            .children(popup.map(|menu| anchor_dropdown(menu, px(25.))));
        desc.wrap(button)
    }
}

fn popup_properties(node: &mut accesskit::Node, open: bool) {
    node.set_has_popup(accesskit::HasPopup::Menu);
    node.set_expanded(open);
}

fn toggle(
    state: Entity<OpenMenu>,
    focus: FocusHandle,
    commands: Option<FocusHandle>,
    label: SharedString,
    builder: Rc<Builder>,
    dropdowns: Option<Dropdowns>,
) -> Click {
    Rc::new(move |_, w, cx| {
        cx.stop_propagation();
        if let Some(popup) = state.read(cx).popup.clone() {
            popup.update(cx, |menu, cx| menu.dismiss(w, cx));
            focus.focus(w);
            return;
        }
        if let Some(dropdowns) = &dropdowns {
            dropdowns.dismiss(cx);
            dropdowns.0.borrow_mut().active = Some(state.downgrade());
            dropdowns.changed();
        }
        let menu = PopupMenu::build(w, cx, |menu, w, cx| {
            let menu = menu.named(label.to_string()).returning_to(focus.clone());
            builder(
                menu.when_some(commands.clone(), PopupMenu::action_context),
                w,
                cx,
            )
        });
        if menu.read(cx).is_empty() {
            return;
        }
        let dismiss = w.subscribe(&menu, cx, {
            let state = state.downgrade();
            let focus = focus.clone();
            let dropdowns = dropdowns.clone();
            move |menu, _: &DismissEvent, w, cx| {
                if menu.focus_handle(cx).contains_focused(w, cx) {
                    focus.focus(w);
                }
                let _ = state.update(cx, |state, cx| {
                    state.popup = None;
                    state.dismissal = None;
                    cx.notify();
                });
                if let Some(dropdowns) = &dropdowns {
                    dropdowns.changed();
                }
            }
        });
        menu.read(cx).focus_first(w);
        state.update(cx, |state, cx| {
            state.popup = Some(menu);
            state.dismissal = Some(dismiss);
            cx.notify();
        });
    })
}

fn anchor_dropdown(menu: Entity<PopupMenu>, offset: Pixels) -> impl IntoElement {
    deferred(
        anchored()
            .anchor(Corner::TopLeft)
            .snap_to_window_with_margin(px(8.))
            .offset(gpui::point(px(0.), offset))
            .child(menu),
    )
    .with_priority(1)
}

#[derive(IntoElement)]
pub(crate) struct Dropdown {
    button: Option<Button>,
    id: ElementId,
    label: SharedString,
    builder: Rc<Builder>,
}

impl Dropdown {
    pub(crate) fn new(
        button: Button,
        id: ElementId,
        label: impl Into<SharedString>,
        builder: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        Self {
            button: Some(button),
            id,
            label: label.into(),
            builder: Rc::new(builder),
        }
    }

    pub(crate) fn chat_title(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        builder: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        Self {
            button: None,
            id: id.into(),
            label: label.into(),
            builder: Rc::new(builder),
        }
    }
}

impl RenderOnce for Dropdown {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = w.use_keyed_state(
            SharedString::from(format!("dropdown:{:?}", self.id)),
            cx,
            |_, _| OpenMenu::default(),
        );
        let popup = state.read(cx).popup.clone();
        let open = popup.is_some();
        if let Some(button) = self.button {
            let focus = Button::dropdown_trigger(self.id, w, cx);
            let click = toggle(state, focus, None, self.label.clone(), self.builder, None);
            return button
                .relative()
                .accessible_as(Role::Button, self.label)
                .accessible_properties(move |node| popup_properties(node, open))
                .on_click(move |e, w, cx| click(e, w, cx))
                .children(popup.map(|menu| anchor_dropdown(menu, tokens::TOOL_WIDTH)))
                .into_any_element();
        }
        let focus = w
            .use_keyed_state("chat-title-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let click = toggle(
            state,
            focus.clone(),
            None,
            self.label.clone(),
            self.builder,
            None,
        );
        let title = ChatHeader::menu_button(
            crate::appearance::ui(),
            self.id.clone(),
            self.label.clone(),
            open,
        )
        .relative()
        .children(popup.map(|menu| anchor_dropdown(menu, tokens::TOOL_WIDTH)));
        Description::new(self.id, Role::Button, self.label)
            .properties(move |node| popup_properties(node, open))
            .focused_with(focus)
            .press(title, move |e, w, cx| click(e, w, cx))
            .into_any_element()
    }
}

pub(crate) trait ContextMenuExt:
    ParentElement + Styled + IntoElement + Sized + 'static
{
    fn context_menu(
        self,
        id: impl Into<ElementId>,
        builder: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> ContextMenu<Self> {
        ContextMenu {
            id: id.into(),
            element: self,
            builder: Rc::new(builder),
        }
    }
}

impl<E: ParentElement + Styled + IntoElement + 'static> ContextMenuExt for E {}

#[derive(IntoElement)]
pub(crate) struct ContextMenu<E: ParentElement + Styled + IntoElement + 'static> {
    id: ElementId,
    element: E,
    builder: Rc<Builder>,
}

impl<E: ParentElement + Styled + IntoElement + 'static> Styled for ContextMenu<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.element.style()
    }
}

impl<E: ParentElement + Styled + IntoElement + 'static> ParentElement for ContextMenu<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.element.extend(elements);
    }
}

#[derive(Default)]
struct ContextPopup {
    open: OpenMenu,
    position: Point<Pixels>,
}

impl<E: ParentElement + Styled + IntoElement + 'static> RenderOnce for ContextMenu<E> {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = w.use_keyed_state(self.id, cx, |_, _| ContextPopup::default());
        let current = state.read(cx);
        let popup = current.open.popup.clone().map(|menu| {
            deferred(
                anchored()
                    .position(current.position)
                    .anchor(Corner::TopLeft)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(1)
        });
        self.element.relative().children(popup).child(
            canvas(
                |bounds, _, _| bounds,
                move |_, bounds, w, _| {
                    let state = state.clone();
                    let builder = self.builder.clone();
                    let clip = w.content_mask().bounds;
                    w.on_mouse_event(move |event: &MouseDownEvent, phase, w, cx| {
                        if !phase.bubble()
                            || event.button != MouseButton::Right
                            || !bounds.contains(&event.position)
                            || !clip.contains(&event.position)
                        {
                            return;
                        }
                        cx.stop_propagation();
                        let focus = w.focused(cx);
                        let menu = PopupMenu::build(w, cx, |menu, w, cx| {
                            builder(menu.when_some(focus, PopupMenu::action_context), w, cx)
                        });
                        if menu.read(cx).is_empty() {
                            return;
                        }
                        let dismiss = w.subscribe(&menu, cx, {
                            let state = state.downgrade();
                            move |_, _: &DismissEvent, _, cx| {
                                let _ = state.update(cx, |state, cx| {
                                    state.open = OpenMenu::default();
                                    cx.notify();
                                });
                            }
                        });
                        menu.read(cx).focus_first(w);
                        state.update(cx, |state, cx| {
                            state.position = event.position;
                            state.open.popup = Some(menu);
                            state.open.dismissal = Some(dismiss);
                            cx.notify();
                        });
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
    }
}
