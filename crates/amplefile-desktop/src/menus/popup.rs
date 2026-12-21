//! Menu rows own their paint, focus and activation. The selected row is the
//! actual GPUI focus target, so keyboard travel and the accessibility tree
//! follow the same path through the menu.
use crate::motion::{MenuEntrance, OutgoingOverlay, OverlayExit};
use crate::semantics::{Click, Description};
use accesskit::Role;
use amplefile_desktop::ui::{MenuRow, MenuSurface, icons, tokens};
use gpui::{
    Action, AnyElement, App, AppContext, AsKeystroke, Bounds, ClickEvent, Context, Corner,
    DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyBinding, MouseButton, ParentElement, Pixels, Point, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, WeakEntity, Window, actions, anchored, canvas, div, point,
    prelude::*,
};
use gpui_component::kbd::Kbd;
use std::{cell::Cell, rc::Rc};

const CONTEXT: &str = "AmpleFileMenu";

actions!(
    menu,
    [
        Previous, Next, First, Last, Close, CloseAll, Back, Forward, Activate
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", Previous, Some(CONTEXT)),
        KeyBinding::new("down", Next, Some(CONTEXT)),
        KeyBinding::new("home", First, Some(CONTEXT)),
        KeyBinding::new("end", Last, Some(CONTEXT)),
        KeyBinding::new("escape", Close, Some(CONTEXT)),
        KeyBinding::new("tab", CloseAll, Some(CONTEXT)),
        KeyBinding::new("shift-tab", CloseAll, Some(CONTEXT)),
        KeyBinding::new("left", Back, Some(CONTEXT)),
        KeyBinding::new("right", Forward, Some(CONTEXT)),
        KeyBinding::new("enter", Activate, Some(CONTEXT)),
        KeyBinding::new("space", Activate, Some(CONTEXT)),
    ]);
}

type Content = dyn Fn(&mut Window, &mut App) -> AnyElement;

#[derive(Clone, Copy)]
enum SelectionMark {
    CheckBox(bool),
    Radio(bool),
}

pub(crate) struct PopupMenuItem {
    label: SharedString,
    disabled: bool,
    mark: Option<SelectionMark>,
    command: Option<Box<dyn Action>>,
    shortcut: Option<SharedString>,
    click: Option<Click>,
    content: Option<Box<Content>>,
}

impl FluentBuilder for PopupMenuItem {}

impl PopupMenuItem {
    pub(crate) fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            disabled: false,
            mark: None,
            command: None,
            shortcut: None,
            click: None,
            content: None,
        }
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn checked(mut self, checked: bool) -> Self {
        self.mark = Some(SelectionMark::CheckBox(checked));
        self
    }

    pub(crate) fn radio(mut self, checked: bool) -> Self {
        self.mark = Some(SelectionMark::Radio(checked));
        self
    }

    pub(crate) fn action(mut self, command: Box<dyn Action>) -> Self {
        self.command = Some(command);
        self
    }

    pub(crate) fn shortcut_label(mut self, label: impl Into<SharedString>) -> Self {
        self.shortcut = Some(label.into());
        self
    }

    pub(crate) fn content<E: IntoElement>(
        mut self,
        render: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content = Some(Box::new(move |w, cx| render(w, cx).into_any_element()));
        self
    }

    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.click = Some(Rc::new(handler));
        self
    }
}

enum Row {
    Command(PopupMenuItem),
    Submenu(SharedString, Entity<PopupMenu>, Rc<Cell<Bounds<Pixels>>>),
    Label(SharedString),
    Separator,
}

impl Row {
    fn enabled(&self) -> bool {
        match self {
            Self::Command(item) => !item.disabled,
            Self::Submenu(..) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
enum Travel {
    Previous,
    Next,
    First,
    Last,
}

struct MenuFocus<T> {
    trigger: Option<T>,
    submenu: Option<usize>,
}

impl<T> MenuFocus<T> {
    fn new(trigger: Option<T>) -> Self {
        Self {
            trigger,
            submenu: None,
        }
    }

    fn travel(controls: &[Option<T>], current: Option<usize>, direction: Travel) -> Option<usize> {
        let enabled = || {
            controls
                .iter()
                .enumerate()
                .filter_map(|(index, focus)| focus.as_ref().map(|_| index))
        };
        match direction {
            Travel::First => enabled().next(),
            Travel::Last => enabled().next_back(),
            Travel::Previous => enabled()
                .rev()
                .find(|index| current.is_none_or(|current| *index < current))
                .or_else(|| enabled().next_back()),
            Travel::Next => enabled()
                .find(|index| current.is_none_or(|current| *index > current))
                .or_else(|| enabled().next()),
        }
    }

    fn focus_row<'a>(&mut self, controls: &'a [Option<T>], index: usize) -> Option<&'a T> {
        let control = controls.get(index)?.as_ref()?;
        self.submenu = None;
        Some(control)
    }

    fn show_submenu(&mut self, index: Option<usize>) -> bool {
        std::mem::replace(&mut self.submenu, index) != index
    }

    fn return_focus(&self, focus_is_inside: bool) -> Option<&T> {
        self.trigger.as_ref().filter(|_| focus_is_inside)
    }
}

pub(crate) struct PopupMenu {
    label: String,
    id: gpui::EntityId,
    root: WeakEntity<Self>,
    parent: Option<(WeakEntity<Self>, usize)>,
    navigation: MenuFocus<FocusHandle>,
    command_focus: Option<FocusHandle>,
    focus: FocusHandle,
    keyboard_focus: bool,
    rows: Vec<Row>,
    controls: Vec<Option<FocusHandle>>,
    scroll: ScrollHandle,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    entrance: MenuEntrance,
    origin: Point<f32>,
    anchor: Rc<Cell<Option<Point<Pixels>>>>,
    paint: gpui::PaintCapture,
    inline: bool,
    inline_children: bool,
    revealing_branch: Rc<Cell<bool>>,
    painted_submenu: Option<usize>,
    submenu_exit: Option<OutgoingOverlay>,
}

impl FluentBuilder for PopupMenu {}

impl PopupMenu {
    pub(crate) fn build(
        w: &mut Window,
        cx: &mut App,
        build: impl FnOnce(Self, &mut Window, &mut Context<Self>) -> Self,
    ) -> Entity<Self> {
        // Tab context menus are built while FileTabs has an active update.
        w.defer(cx, |w, cx| crate::dialog::clear_popup_exit(w, cx));
        cx.new(|cx| {
            let menu = Self {
                label: "Context Menu".to_owned(),
                id: cx.entity_id(),
                root: cx.weak_entity(),
                parent: None,
                navigation: MenuFocus::new(w.focused(cx)),
                command_focus: None,
                focus: cx.focus_handle(),
                keyboard_focus: false,
                rows: Vec::new(),
                controls: Vec::new(),
                scroll: ScrollHandle::new(),
                bounds: Default::default(),
                entrance: MenuEntrance::new(),
                origin: point(0., 0.),
                anchor: Rc::default(),
                paint: gpui::PaintCapture::default(),
                inline: false,
                inline_children: false,
                revealing_branch: Rc::default(),
                painted_submenu: None,
                submenu_exit: None,
            };
            let mut menu = build(menu, w, cx);
            menu.controls = menu
                .rows
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    if let Row::Submenu(_, child, _) = row {
                        let parent = cx.weak_entity();
                        child.update(cx, |child, child_cx| {
                            child.parent = Some((parent, i));
                            child.attach_root(&menu.root, child_cx);
                        });
                    }
                    row.enabled().then(|| cx.focus_handle())
                })
                .collect();
            menu
        })
    }

    fn attach_root(&mut self, root: &WeakEntity<Self>, cx: &mut App) {
        self.root = root.clone();
        for row in &self.rows {
            if let Row::Submenu(_, child, _) = row {
                child.update(cx, |child, cx| child.attach_root(root, cx));
            }
        }
    }

    pub(crate) fn named(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub(crate) fn returning_to(mut self, previous: FocusHandle) -> Self {
        self.navigation.trigger = Some(previous);
        self
    }

    pub(crate) fn action_context(mut self, focus: FocusHandle) -> Self {
        self.command_focus = Some(focus);
        self
    }

    pub(crate) fn keyboard_focus(mut self, visible: bool) -> Self {
        self.keyboard_focus = visible;
        self
    }

    pub(crate) fn show_keyboard_focus(&mut self) {
        self.keyboard_focus = true;
    }

    pub(crate) fn entry(mut self, item: PopupMenuItem) -> Self {
        self.rows.push(Row::Command(item));
        self
    }

    pub(crate) fn command(self, label: impl Into<SharedString>, command: Box<dyn Action>) -> Self {
        self.entry(PopupMenuItem::new(label).action(command))
    }

    pub(crate) fn toggle(
        self,
        label: &'static str,
        command: Box<dyn Action>,
        checked: bool,
    ) -> Self {
        self.entry(PopupMenuItem::new(label).action(command).checked(checked))
    }

    pub(crate) fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.rows.push(Row::Label(label.into()));
        self
    }

    pub(crate) fn separator(mut self) -> Self {
        if self
            .rows
            .last()
            .is_some_and(|row| !matches!(row, Row::Separator))
        {
            self.rows.push(Row::Separator);
        }
        self
    }

    pub(crate) fn submenu(
        mut self,
        label: impl Into<SharedString>,
        w: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(Self, &mut Window, &mut Context<Self>) -> Self,
    ) -> Self {
        let label = label.into();
        let child = Self::build(w, cx, |menu, w, cx| {
            build(menu.named(label.to_string()), w, cx)
        });
        self.rows
            .push(Row::Submenu(label, child, Default::default()));
        self
    }

    pub(crate) fn chat_list(mut self) -> Self {
        self.inline_children = true;
        self
    }

    pub(crate) fn chat_branch(
        mut self,
        label: impl Into<SharedString>,
        w: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(Self, &mut Window, &mut Context<Self>) -> Self,
    ) -> Self {
        self.inline_children = true;
        // Inline children share the viewport that owns the entire tree.
        let scroll = self.scroll.clone();
        self.submenu(label, w, cx, |mut child, w, cx| {
            child.inline = true;
            child.scroll = scroll;
            build(child, w, cx)
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(crate) fn focus_first(&self, w: &mut Window) {
        self.controls
            .iter()
            .flatten()
            .next()
            .unwrap_or(&self.focus)
            .focus(w);
    }

    fn current(&self, w: &Window) -> Option<usize> {
        self.controls
            .iter()
            .position(|focus| focus.as_ref().is_some_and(|focus| focus.is_focused(w)))
    }

    fn pin_new_chat(&self) -> bool {
        self.inline_children && !self.inline && self.rows.len() > 1
    }

    fn focus_row(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.navigation.focus_row(&self.controls, index) {
            self.keyboard_focus = true;
            if !self.inline {
                if index == 0 {
                    self.scroll.set_offset(Point::default());
                } else if index + 1 == self.rows.len() {
                    self.scroll.scroll_to_bottom();
                } else {
                    // Each inline branch adds a folding container, even
                    // when closed. New Chat sits outside this viewport.
                    let branches = self.rows[..index]
                        .iter()
                        .filter(
                            |row| matches!(row, Row::Submenu(_, child, _) if child.read(cx).inline),
                        )
                        .count();
                    self.scroll
                        .scroll_to_item(index + branches - usize::from(self.pin_new_chat()));
                }
            }
            focus.focus(w);
            cx.notify();
        }
    }

    fn navigate(&mut self, direction: Travel, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = MenuFocus::travel(&self.controls, self.current(w), direction) {
            self.focus_row(index, w, cx);
        }
    }

    fn choose(&mut self, index: usize, event: &ClickEvent, w: &mut Window, cx: &mut Context<Self>) {
        match self.rows.get(index) {
            Some(Row::Submenu(_, child, _)) => {
                if child.read(cx).inline && self.navigation.submenu == Some(index) {
                    self.focus_row(index, w, cx);
                    return;
                }
                self.navigation.show_submenu(Some(index));
                child.update(cx, |child, cx| {
                    child.keyboard_focus = event.is_keyboard();
                    child.navigation.show_submenu(None);
                    child.revealing_branch.set(child.inline);
                    child.focus_first(w);
                    cx.notify();
                });
                cx.notify();
            }
            Some(Row::Command(item)) if !item.disabled => {
                let click = item.click.clone();
                let command = item.command.as_ref().map(|command| command.boxed_clone());
                let root = self.root.clone();
                let event = event.clone();
                w.defer(cx, move |w, cx| {
                    let Some(root) = root.upgrade() else { return };
                    let command_focus = root.read(cx).command_focus.clone();
                    root.update(cx, |root, cx| root.dismiss(w, cx));
                    if let Some(click) = click {
                        click(&event, w, cx);
                    } else if let Some(command) = command {
                        if let Some(focus) = command_focus {
                            focus.focus(w);
                        }
                        w.dispatch_action(command, cx);
                    }
                });
            }
            _ => (),
        }
    }

    fn close_branch(&self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((parent, index)) = &self.parent {
            let _ = parent.update(cx, |parent, cx| parent.focus_row(*index, w, cx));
        } else {
            self.dismiss(w, cx);
        }
    }

    pub(super) fn dismiss(&self, w: &mut Window, cx: &mut Context<Self>) {
        if !crate::appearance::reduce_motion()
            && let Some(exit) = self.exit(w)
        {
            w.defer(cx, move |w, cx| crate::dialog::exit_popup(exit, w, cx));
        }
        if let Some(previous) = self
            .navigation
            .return_focus(self.focus.contains_focused(w, cx))
        {
            previous.focus(w);
        }
        cx.emit(DismissEvent);
    }

    pub(crate) fn anchor_position(&self) -> Rc<Cell<Option<Point<Pixels>>>> {
        self.anchor.clone()
    }

    fn exit(&self, w: &Window) -> Option<OutgoingOverlay> {
        self.paint.snapshot(w).map(|paint| {
            OutgoingOverlay::new(
                paint,
                OverlayExit::Menu {
                    origin: self.origin,
                },
            )
        })
    }

    fn submenu_opens_left(&self, w: &Window) -> bool {
        self.bounds.get().right() + MenuSurface::MIN_WIDTH > w.viewport_size().width
    }

    fn contains(&self, position: &Point<Pixels>, cx: &App) -> bool {
        self.bounds.get().contains(position)
            || self.navigation.submenu.and_then(|i| self.rows.get(i)).is_some_and(|row| {
                matches!(row, Row::Submenu(_, child, _) if child.read(cx).contains(position, cx))
            })
    }

    fn close_all(&self, w: &mut Window, cx: &mut Context<Self>) {
        let root = self.root.clone();
        w.defer(cx, move |w, cx| {
            let _ = root.update(cx, |root, cx| root.dismiss(w, cx));
        });
    }

    fn choose_focused(&mut self, submenu_only: bool, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.current(w)
            && (!submenu_only || matches!(self.rows.get(i), Some(Row::Submenu(..))))
        {
            self.choose(i, &ClickEvent::default(), w, cx);
        }
    }

    fn node_id(&self) -> accesskit::NodeId {
        crate::accessibility::id(("popup-menu", self.id))
    }
}

impl EventEmitter<DismissEvent> for PopupMenu {}

impl Focusable for PopupMenu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PopupMenu {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let node = self.node_id();
        let outer = Description::new("popup-menu", Role::Menu, self.label.clone())
            .identified_by(node)
            .focused_with(self.focus.clone());
        let outer = if let Some((parent, _)) = &self.parent {
            if let Some(parent) = parent.upgrade() {
                outer.with_parent(parent.read(cx).node_id())
            } else {
                outer.overlay()
            }
        } else {
            outer.overlay()
        };
        let bounds = self.bounds.clone();
        let reveal = self
            .inline
            .then(|| (self.revealing_branch.clone(), self.scroll.clone()));
        let icon_column = self.inline_children
            || self
                .rows
                .iter()
                .any(|row| matches!(row, Row::Command(item) if item.mark.is_some()));
        let count = self.rows.len();
        let ui = crate::appearance::overlay_ui();
        let pinned = self.pin_new_chat();
        let mut header = None;
        let mut items = MenuSurface::items(ui, "items", w.viewport_size(), self.inline || pinned)
            .when(!self.inline, |items| items.track_scroll(&self.scroll));
        for (i, entry) in self.rows.iter().enumerate() {
            let (label, role, checked, disabled, submenu, content, shortcut) = match entry {
                Row::Separator if i + 1 == count => continue,
                Row::Separator => {
                    // AccessKit has no generic separator role. Its Unix adapter
                    // maps DocPageBreak to a passive AT-SPI separator.
                    items = items.child(
                        Description::new(("menu-separator", i), Role::DocPageBreak, "")
                            .wrap(MenuSurface::separator(ui)),
                    );
                    continue;
                }
                Row::Label(label) => {
                    items = items.child(crate::semantics::text(
                        ("menu-label", i),
                        label.to_string(),
                        MenuSurface::label(ui, label.clone()),
                    ));
                    continue;
                }
                Row::Submenu(label, child, _) => {
                    let child = child.read(cx);
                    let selected = child.inline
                        && self.navigation.submenu != Some(i)
                        && matches!(child.rows.first(), Some(Row::Command(item))
                            if matches!(item.mark, Some(SelectionMark::Radio(true))));
                    (
                        label.clone(),
                        Role::MenuItem,
                        selected.then_some(true),
                        false,
                        true,
                        None,
                        None,
                    )
                }
                Row::Command(item) => {
                    let (role, checked) = match item.mark {
                        Some(SelectionMark::CheckBox(checked)) => {
                            (Role::MenuItemCheckBox, Some(checked))
                        }
                        Some(SelectionMark::Radio(checked)) => (Role::MenuItemRadio, Some(checked)),
                        None => (Role::MenuItem, None),
                    };
                    let shortcut = match &item.shortcut {
                        Some(label) if label.is_empty() => None,
                        Some(label) => Some(label.clone()),
                        None => item.command.as_deref().and_then(|action| {
                            self.command_focus
                                .as_ref()
                                .and_then(|focus| {
                                    w.highest_precedence_binding_for_action_in(action, focus)
                                })
                                .or_else(|| w.highest_precedence_binding_for_action(action))
                                .and_then(|key| {
                                    key.keystrokes()
                                        .first()
                                        .map(|stroke| Kbd::format(stroke.as_keystroke()).into())
                                })
                        }),
                    };
                    (
                        item.label.clone(),
                        role,
                        checked,
                        item.disabled,
                        false,
                        item.content.as_ref().map(|render| render(w, cx)),
                        shortcut,
                    )
                }
            };
            let mut description = Description::new(("menu-entry", i), role, label.to_string())
                .properties(|node| {
                    if let Some(checked) = checked {
                        node.set_toggled(checked.into());
                    }
                    if disabled {
                        node.set_disabled();
                    }
                    if submenu {
                        node.set_has_popup(accesskit::HasPopup::Menu);
                        node.set_expanded(self.navigation.submenu == Some(i));
                    }
                });
            let mut row = MenuRow::layout(ui, ("popup-row", i), !disabled)
                .when(!disabled, |row| {
                    if self.keyboard_focus {
                        MenuRow::keyboard_focus(ui, row)
                    } else {
                        MenuRow::pointer_focus(ui, row)
                    }
                })
                .relative()
                .when(icon_column, |row| {
                    row.child(MenuSurface::check(checked == Some(true)))
                })
                .child(div().flex_1().min_w_0().child(content.unwrap_or_else(|| {
                    MenuSurface::command_label(ui, ("menu-label", i), label.clone())
                        .w_full()
                        .into_any_element()
                })))
                .children(shortcut.map(|label| MenuSurface::shortcut(ui, label)))
                .when(submenu, |row| {
                    if self.inline_children {
                        row.child(crate::motion::chat::StepChevron {
                            id: ("menu-child-chevron", i).into(),
                            open: self.navigation.submenu == Some(i),
                            duration: 180,
                        })
                    } else {
                        row.child(icons::glyph("chevron", tokens::SPACE_12))
                    }
                });
            if let Some(focus) = &self.controls[i] {
                let view = cx.weak_entity();
                let click: Click = Rc::new(move |event, w, cx| {
                    cx.stop_propagation();
                    let _ = view.update(cx, |menu, cx| menu.choose(i, event, w, cx));
                });
                description = description.focused_with(focus.clone()).click(click.clone());
                if self.inline && self.keyboard_focus {
                    description = description
                        .reveal_in(&crate::semantics::FocusScroll::Pane(self.scroll.clone()));
                }
                row = row
                    .track_focus(focus)
                    .on_mouse_move(cx.listener(move |menu, _, w, cx| {
                        // Scrolling under a stationary pointer must not change
                        // the destination of the next Return key.
                        let keyboard = std::mem::take(&mut menu.keyboard_focus);
                        let moved = menu.current(w) != Some(i);
                        if moved && let Some(control) = &menu.controls[i] {
                            control.focus(w);
                        }
                        let branch = !menu.inline_children
                            && menu.navigation.show_submenu(submenu.then_some(i));
                        if keyboard || moved || branch {
                            cx.notify();
                        }
                    }))
                    .on_click(move |event, w, cx| click(event, w, cx));
            }
            if let Row::Submenu(_, _, bounds) = entry {
                let bounds = bounds.clone();
                row = row.child(
                    canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                );
            }
            if pinned && i == 0 {
                header = Some(description.wrap(row));
                continue;
            }
            items = items.child(description.wrap(row));
            if let Row::Submenu(_, child, _) = entry
                && child.read(cx).inline
            {
                items = items.child(crate::motion::chat::BlockFold {
                    id: ("menu-child-branch", i).into(),
                    rows: (self.navigation.submenu == Some(i)).then(|| {
                        div()
                            .pl(MenuSurface::BRANCH_INDENT)
                            .child(child.clone())
                            .into_any_element()
                    }),
                    kind: crate::motion::chat::FoldKind::ChildBranch,
                });
            }
        }
        let items = if let Some(new_chat) = header {
            MenuSurface::chat_list(ui, w.viewport_size(), new_chat, items).into_any_element()
        } else {
            items.into_any_element()
        };
        let reduced = crate::appearance::reduce_motion();
        let submenu_index = self.navigation.submenu.filter(|&index| {
            matches!(self.rows.get(index), Some(Row::Submenu(_, child, _)) if !child.read(cx).inline)
        });
        if reduced {
            self.submenu_exit = None;
        }
        if self.painted_submenu != submenu_index {
            self.submenu_exit = if !reduced && submenu_index.is_none() {
                self.painted_submenu
                    .and_then(|index| self.rows.get(index))
                    .and_then(|row| match row {
                        Row::Submenu(_, child, _) => child.read(cx).exit(w),
                        _ => None,
                    })
            } else {
                None
            };
            if let Some(Row::Submenu(_, child, _)) = submenu_index.and_then(|i| self.rows.get(i)) {
                child.update(cx, |child, cx| {
                    child.entrance = MenuEntrance::new();
                    child.paint = gpui::PaintCapture::default();
                    cx.notify();
                });
            }
            self.painted_submenu = submenu_index;
        }
        let submenu_exit = self.submenu_exit.as_mut().and_then(|exit| exit.paint(w));
        if submenu_exit.is_none() {
            self.submenu_exit = None;
        }
        let submenu = self
            .navigation
            .submenu
            .and_then(|i| match self.rows.get(i)? {
                Row::Submenu(_, child, row) if !child.read(cx).inline => {
                    let row = row.get();
                    let (edge, x) = if self.submenu_opens_left(w) {
                        (Corner::TopRight, self.bounds.get().left())
                    } else {
                        (Corner::TopLeft, self.bounds.get().right())
                    };
                    Some(
                        anchored()
                            .anchor(edge)
                            .position(point(x, row.top()))
                            .snap_to_window_with_margin(MenuSurface::WINDOW_INSET)
                            .child(child.clone()),
                    )
                }
                _ => None,
            });
        let root = self.parent.is_none();
        let opens_left = self.parent.as_ref().is_some_and(|(parent, _)| {
            parent
                .upgrade()
                .is_some_and(|parent| parent.read(cx).submenu_opens_left(w))
        });
        self.origin = self.anchor.get().map_or_else(
            || point(f32::from(opens_left), 0.),
            |anchor| menu_origin(anchor, bounds.get()),
        );
        let (transform, opacity) = if self.inline {
            (
                gpui::PaintTransform::new(1., Point::default(), point(0., 0.)),
                1.,
            )
        } else {
            self.entrance.sample_anchored(w, self.origin, false)
        };
        outer.wrap(
            div()
                .id("popup")
                .paint_transform(transform)
                .opacity(opacity)
                .when(!reduced, |popup| popup.capture_paint(self.paint.clone()))
                .occlude()
                .track_focus(&self.focus)
                .when(!self.inline, |popup| MenuSurface::frame(popup, ui))
                .key_context(CONTEXT)
                .on_action(
                    cx.listener(|menu, _: &Previous, w, cx| menu.navigate(Travel::Previous, w, cx)),
                )
                .on_action(cx.listener(|menu, _: &Next, w, cx| menu.navigate(Travel::Next, w, cx)))
                .on_action(
                    cx.listener(|menu, _: &First, w, cx| menu.navigate(Travel::First, w, cx)),
                )
                .on_action(cx.listener(|menu, _: &Last, w, cx| menu.navigate(Travel::Last, w, cx)))
                .on_action(cx.listener(|menu, _: &Close, w, cx| menu.close_branch(w, cx)))
                .on_action(cx.listener(|menu, _: &CloseAll, w, cx| menu.close_all(w, cx)))
                .on_action(cx.listener(|menu, _: &Back, w, cx| {
                    if menu.parent.is_some() {
                        menu.close_branch(w, cx);
                    }
                }))
                .on_action(cx.listener(|menu, _: &Forward, w, cx| menu.choose_focused(true, w, cx)))
                .on_action(
                    cx.listener(|menu, _: &Activate, w, cx| menu.choose_focused(false, w, cx)),
                )
                .when(root, |div| {
                    div.on_mouse_down_out(cx.listener(
                        |menu, event: &gpui::MouseDownEvent, w, cx| {
                            if matches!(event.button, MouseButton::Left | MouseButton::Right)
                                && !menu.contains(&event.position, cx)
                            {
                                menu.dismiss(w, cx);
                            }
                        },
                    ))
                })
                .child(items)
                .children(submenu)
                .children(submenu_exit)
                .child(
                    canvas(
                        move |area, w, _| {
                            bounds.set(area);
                            if let Some((opening, scroll)) = &reveal
                                && opening.get()
                            {
                                // The fold can still be at zero height on the
                                // first focus event. Follow it only until Open
                                // This Chat and the first child are in view.
                                let viewport = scroll.bounds();
                                let height = area.size.height.min(ui.metrics.menu_row() * 2.);
                                let remaining = area.top() + height - viewport.bottom();
                                if remaining <= Pixels::ZERO {
                                    opening.set(false);
                                } else {
                                    let offset = scroll.offset();
                                    let y = (offset.y - remaining).max(-scroll.max_offset().height);
                                    if y < offset.y {
                                        scroll.set_offset(point(offset.x, y));
                                        w.request_animation_frame();
                                    }
                                }
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                ),
        )
    }
}

// The first entrance frame is transparent. Its prepaint measures the
// clamped menu so the first visible frame scales around the actual trigger.
fn menu_origin(anchor: Point<Pixels>, bounds: Bounds<Pixels>) -> Point<f32> {
    if bounds.size.width <= Pixels::ZERO || bounds.size.height <= Pixels::ZERO {
        return point(0., 0.);
    }
    let offset = anchor - bounds.origin;
    point(
        offset.x.max(Pixels::ZERO) / bounds.size.width,
        offset.y.max(Pixels::ZERO) / bounds.size.height,
    )
}

#[cfg(test)]
mod tests {
    use super::{MenuFocus, Travel};

    #[test]
    fn a_menu_clamped_to_the_window_grows_from_its_pointer() {
        let bounds = gpui::Bounds::new(
            gpui::point(100_f32.into(), 80_f32.into()),
            gpui::size(200_f32.into(), 400_f32.into()),
        );
        let origin = |x: f32, y: f32| super::menu_origin(gpui::point(x.into(), y.into()), bounds);
        assert_eq!(origin(100., 80.), gpui::point(0., 0.));
        assert_eq!(origin(95., 70.), gpui::point(0., 0.));
        assert_eq!(origin(250., 180.), gpui::point(0.75, 0.25));
        assert_eq!(origin(300., 480.), gpui::point(1., 1.));
    }

    #[test]
    fn travels_and_wraps_between_enabled_commands() {
        let rows = [
            None,
            Some("Open"),
            None,
            Some("Recent"),
            None,
            Some("Quit"),
            None,
        ];
        for (from, key, expected) in [
            (None, Travel::Next, Some(1)),
            (None, Travel::Previous, Some(5)),
            (Some(1), Travel::Next, Some(3)),
            (Some(3), Travel::Previous, Some(1)),
            (Some(5), Travel::Next, Some(1)),
            (Some(1), Travel::Previous, Some(5)),
            (Some(3), Travel::First, Some(1)),
            (Some(3), Travel::Last, Some(5)),
        ] {
            assert_eq!(MenuFocus::travel(&rows, from, key), expected);
        }
        assert_eq!(
            MenuFocus::<&str>::travel(&[None, None], None, Travel::Next),
            None
        );
    }

    #[test]
    fn submenu_close_returns_to_its_row_and_dismiss_returns_to_the_trigger() {
        let mut menu = MenuFocus::new(Some("Action"));
        let rows = [Some("Open Recent"), None, Some("Quit")];
        assert!(menu.show_submenu(Some(0)));
        assert_eq!(menu.submenu, Some(0));
        assert_eq!(menu.focus_row(&rows, 1), None);
        assert_eq!(menu.submenu, Some(0));
        assert_eq!(menu.focus_row(&rows, 0), Some(&"Open Recent"));
        assert_eq!(menu.submenu, None);
        assert_eq!(menu.return_focus(true), Some(&"Action"));
        assert_eq!(menu.return_focus(false), None);
    }
}
