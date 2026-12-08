//! The toolkit owns popup placement and pointer/keyboard dismissal. Menu
//! descriptions are made from the same items and callbacks it renders.
use crate::semantics::{Click, Description, MenuGroup};
use accesskit::Role;
use gpui::{
    Action, App, Context, Corner, DismissEvent, ElementId, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, OwnedMenuItem, ParentElement, RenderOnce, SharedString,
    Styled, Subscription, WeakEntity, Window, anchored, deferred, div, prelude::*, px,
};
use gpui_component::{
    kbd::Kbd,
    menu::{ContextMenu, PopupMenu, PopupMenuItem},
};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone)]
struct Build {
    group: MenuGroup,
    view: WeakEntity<PopupMenu>,
    return_focus: Option<FocusHandle>,
    action_focus: Option<FocusHandle>,
    next: usize,
    has_first: bool,
}

thread_local! {
    static BUILD: RefCell<Option<Build>> = const { RefCell::new(None) };
}

pub(crate) fn describe(
    menu: PopupMenu,
    label: impl Into<String>,
    return_focus: Option<FocusHandle>,
    action_focus: Option<FocusHandle>,
    w: &mut Window,
    cx: &mut Context<PopupMenu>,
    builder: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
) -> PopupMenu {
    let view = cx.weak_entity();
    let group = MenuGroup {
        id: crate::accessibility::id(("popup-menu", cx.entity_id())),
        label: label.into(),
        focused: Rc::new({
            let view = view.clone();
            move |w, cx| {
                view.upgrade()
                    .is_some_and(|v| v.focus_handle(cx).is_focused(w))
            }
        }),
    };
    let old = BUILD.with(|build| {
        build.replace(Some(Build {
            group,
            view,
            return_focus,
            action_focus,
            next: 0,
            has_first: false,
        }))
    });
    let menu = builder(menu, w, cx);
    BUILD.with(|build| build.replace(old));
    menu
}

pub(crate) trait MenuItems {
    fn entry(self, item: PopupMenuItem) -> Self;
    fn entry_with_prefix(
        self,
        item: PopupMenuItem,
        prefix: Option<impl IntoElement + Clone + 'static>,
    ) -> Self;
    fn command(self, label: impl Into<SharedString>, action: Box<dyn Action>) -> Self;
}

impl MenuItems for PopupMenu {
    fn entry(self, item: PopupMenuItem) -> Self {
        self.entry_with_prefix(item, Option::<SharedString>::None)
    }

    fn entry_with_prefix(
        self,
        item: PopupMenuItem,
        prefix: Option<impl IntoElement + Clone + 'static>,
    ) -> Self {
        let PopupMenuItem::Item {
            icon,
            label,
            disabled,
            checked,
            is_link,
            action,
            handler,
        } = item
        else {
            return self.item(item);
        };
        let context = BUILD.with(|build| {
            let mut build = build.borrow_mut();
            let state = build.as_mut()?;
            let result = state.clone();
            state.next += 1;
            state.has_first |= !disabled;
            Some(result)
        });
        let Some(context) = context else {
            if let Some(prefix) = prefix {
                return self.item(PopupMenuItem::ElementItem {
                    icon,
                    disabled,
                    checked,
                    action,
                    handler,
                    render: Box::new(move |_, _| {
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(prefix.clone())
                            .child(label.clone())
                            .into_any_element()
                    }),
                });
            }
            return self.item(PopupMenuItem::Item {
                icon,
                label,
                disabled,
                checked,
                is_link,
                action,
                handler,
            });
        };
        let keyboard_action: Option<Rc<dyn Action>> =
            action.as_ref().map(|action| Rc::from(action.boxed_clone()));
        let keyboard_handler = handler.clone();
        self.item(PopupMenuItem::ElementItem {
            icon,
            disabled,
            checked,
            action,
            handler,
            render: Box::new(move |w, _| {
                let action = keyboard_action.clone();
                let handler = keyboard_handler.clone();
                let context = context.clone();
                let shortcut = action
                    .as_deref()
                    .and_then(|action| {
                        context
                            .action_focus
                            .as_ref()
                            .and_then(|focus| Kbd::binding_for_action_in(action, focus, w))
                            .or_else(|| Kbd::binding_for_action(action, None, w))
                    })
                    .map(|key| key.p_0().border_0().bg(gpui::transparent_black()));
                let group = context.group.clone();
                let index = context.next;
                let first = !disabled && !context.has_first;
                let activate: Click = Rc::new(move |event, w, cx| {
                    if let Some(focus) = context
                        .action_focus
                        .as_ref()
                        .or(context.return_focus.as_ref())
                    {
                        focus.focus(w);
                    }
                    let _ = context.view.update(cx, |_, cx| cx.emit(DismissEvent));
                    if let Some(handler) = &handler {
                        handler(event, w, cx);
                    } else if let Some(action) = &action {
                        w.dispatch_action(action.boxed_clone(), cx);
                    }
                });
                Description::new(
                    ("menu-item", index),
                    if checked {
                        Role::MenuItemCheckBox
                    } else {
                        Role::MenuItem
                    },
                    label.to_string(),
                )
                .properties(|node| {
                    if disabled {
                        node.set_disabled();
                    }
                    if checked {
                        node.set_toggled(true.into());
                    }
                })
                .in_menu(group, first)
                .click(activate)
                .wrap(
                    div()
                        .flex()
                        .w_full()
                        .min_h(px(24.))
                        .gap_3()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .children(prefix.clone())
                                .child(label.clone()),
                        )
                        .children(shortcut),
                )
                .into_any_element()
            }),
        })
    }

    fn command(self, label: impl Into<SharedString>, action: Box<dyn Action>) -> Self {
        self.entry(PopupMenuItem::new(label).action(action))
    }
}

pub(crate) trait ContextMenuExt: ParentElement + Styled + Sized {
    fn context_menu(
        self,
        builder: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> ContextMenu<Self> {
        gpui_component::menu::ContextMenuExt::context_menu(self, move |menu, w, cx| {
            let focus = w.focused(cx);
            let menu = menu.when_some(focus.clone(), |menu, focus| menu.action_context(focus));
            describe(menu, "Context Menu", focus.clone(), focus, w, cx, &builder)
        })
    }
}

impl<E: ParentElement + Styled> ContextMenuExt for E {}

type Builder = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;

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
    command_focus: FocusHandle,
    builder: Rc<Builder>,
    caption: Option<SharedString>,
    dropdowns: Option<Dropdowns>,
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
            command_focus: focus,
            builder: Rc::new(builder),
            caption: Some("⋯".into()),
            dropdowns: None,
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
            command_focus: focus,
            builder: Rc::new(builder),
            caption: Some(caption.into()),
            dropdowns: None,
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
            command_focus: focus,
            builder: Rc::new(builder),
            caption: Some(format!("{selected}  ⌄").into()),
            dropdowns: None,
        }
    }

    fn application(menu: gpui::OwnedMenu, focus: FocusHandle) -> Self {
        Self {
            id: menu.name.clone().into(),
            label: menu.name,
            role: Role::MenuItem,
            command_focus: focus,
            builder: Rc::new(move |popup, _, _| populate(popup, &menu.items)),
            caption: None,
            dropdowns: None,
        }
    }

    pub(crate) fn in_dropdowns(mut self, dropdowns: &Dropdowns) -> Self {
        self.dropdowns = Some(dropdowns.clone());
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
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let trigger = focus.clone();
        let label = self.label.clone();
        let click: Click = Rc::new(move |_, w, cx| {
            cx.stop_propagation();
            if state.read(cx).popup.is_some() {
                state.update(cx, |state, cx| {
                    state.popup = None;
                    state.dismissal = None;
                    cx.notify();
                });
                if let Some(dropdowns) = &self.dropdowns {
                    dropdowns.changed();
                }
                focus.focus(w);
                return;
            }
            if let Some(dropdowns) = &self.dropdowns {
                dropdowns.dismiss(cx);
                dropdowns.0.borrow_mut().active = Some(state.downgrade());
                dropdowns.changed();
            }
            let previous = focus.clone();
            let commands = self.command_focus.clone();
            let menu = PopupMenu::build(w, cx, |menu, w, cx| {
                let menu = menu.action_context(commands.clone());
                describe(
                    menu,
                    label.to_string(),
                    Some(previous.clone()),
                    Some(commands),
                    w,
                    cx,
                    &*self.builder,
                )
            });
            let dismiss = w.subscribe(&menu, cx, {
                let state = state.downgrade();
                let focus = focus.clone();
                let commands = self.command_focus.clone();
                let dropdowns = self.dropdowns.clone();
                move |menu, _: &DismissEvent, w, cx| {
                    if menu.focus_handle(cx).is_focused(w) || commands.is_focused(w) {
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
            menu.focus_handle(cx).focus(w);
            state.update(cx, |state, cx| {
                state.popup = Some(menu);
                state.dismissal = Some(dismiss);
                cx.notify();
            });
        });
        let desc = Description::new(self.id.clone(), self.role, self.label.to_string())
            .focused_with(trigger.clone())
            .properties(|node| {
                node.set_has_popup(accesskit::HasPopup::Menu);
                if self.role == Role::Button {
                    node.set_description("Opens a menu");
                }
                node.set_expanded(open);
                if self.role == Role::ComboBox
                    && let Some(caption) = &self.caption
                {
                    node.set_value(caption.trim_end_matches("  ⌄").to_owned());
                }
            })
            .click(click.clone());
        let text = self.caption.unwrap_or(self.label);
        let button = div()
            .id(self.id)
            .relative()
            .px(px(7.))
            .py(px(4.))
            .rounded_md()
            .when(self.role == Role::ComboBox, |button| {
                button.border_1().border_color(crate::appearance::rgb(
                    crate::appearance::theme::Color::Border,
                ))
            })
            .track_focus(&trigger)
            .tab_stop(true)
            .when(open, |d| {
                d.bg(crate::appearance::rgb(
                    crate::appearance::theme::Color::ButtonHover,
                ))
            })
            .hover(|style| {
                style.bg(crate::appearance::rgb(
                    crate::appearance::theme::Color::ButtonHover,
                ))
            })
            .focus(|style| {
                style.border_1().border_color(crate::appearance::rgb(
                    crate::appearance::theme::Color::AccentText,
                ))
            })
            .child(text)
            .on_click(move |e, w, cx| click(e, w, cx))
            .when_some(popup, |button, menu| {
                button.child(
                    deferred(
                        anchored()
                            .anchor(Corner::TopLeft)
                            .snap_to_window_with_margin(px(8.))
                            .child(div().absolute().top(px(25.)).child(menu)),
                    )
                    .with_priority(1),
                )
            });
        desc.wrap(button)
    }
}

fn populate(mut popup: PopupMenu, items: &[OwnedMenuItem]) -> PopupMenu {
    for item in items {
        popup = match item {
            OwnedMenuItem::Separator => popup.separator(),
            OwnedMenuItem::Action { name, action, .. } => {
                popup.command(name.clone(), action.boxed_clone())
            }
            // The Linux file-window catalog only contains commands and separators.
            _ => popup,
        };
    }
    popup
}

pub(crate) fn application_bar(focus: FocusHandle, cx: &App) -> impl IntoElement {
    Description::new("application-menu", Role::MenuBar, "Application Menu").wrap(
        div().flex().items_center().gap_1().children(
            cx.get_menus()
                .unwrap_or_default()
                .into_iter()
                .map(|menu| MenuButton::application(menu, focus.clone())),
        ),
    )
}
