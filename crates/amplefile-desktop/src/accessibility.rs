//! Per-window semantic tree for the native file manager. Accessibility actions
//! are dispatched to the same FileManager methods as pointer and key input.
use super::*;
#[path = "version_history_accessibility.rs"]
mod version_history_accessibility;
use accesskit::{
    Action, ActionData, ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate,
};
use async_channel::Sender;
use gpui::{WeakEntity, WindowId};
use std::{
    cell::RefCell,
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    rc::{Rc, Weak},
};

#[cfg(target_os = "linux")]
pub(super) type Adapter = accesskit_unix::Adapter;
#[cfg(target_os = "macos")]
pub(super) type Adapter = accesskit_macos::SubclassingAdapter;
pub(super) const ROOT: NodeId = NodeId(1);

#[derive(Clone, Hash, PartialEq, Eq)]
enum Target {
    Tour(tour::Step, tour::Command),
    TourModel(amplefile_engine::Harness, String),
    TourFilter,
    TourCode(amplefile_engine::Harness, Uuid),
    Files,
    File(PathBuf),
    Child(String),
    ConnectFromInfo,
    SetUpPanelAi,
    Divider(panes::Pane),
    ChatBack,
    AgentChats,
    AgentResultFile(String, String),
    RetryAgent,
    RemoveChatReference(String),
    AgentChat(String),
    AgentChatSearch,
    AgentChatActions(String),
    AgentChatRename(String),
    AgentChatDelete(String),
    AgentChatTitle,
    AgentChatSave(String),
    ResumeAgentDraft,
    Info,
    History,
    OpenVersionHistory(PathBuf),
    VersionHistory(gpui::EntityId, version_history_accessibility::Control),
    Restore(crate::history_panel::Restore),
    UndoRestore(crate::history_panel::Restore),
    MoreHistory,
    RetryHistory,
    RelatedFile(PathBuf),
    MeasureFolder(PathBuf),
    RemoveInfoReference(String),
    QuestionOption(String, String),
    OpenPicture(String),
    FolderPicture(String, bool),
    FolderSetup(bool),
    SuggestedRequest(PathBuf, String),
    AutomationList(PathBuf),
    FolderAutomation(PathBuf, String),
    SmartSearch,
    QuestionInput(String),
    AnswerQuestion(String),
    Composer,
    ModelMenu,
    ModelFilter,
    Model(amplefile_engine::Harness, String, Option<String>),
    ModelDefault,
    ComposerSettings(Option<amplefile_engine::Harness>),
    ShowContext,
    CompactChat,
}

pub(super) enum Event {
    Activate,
    Deactivate,
    Act(ActionRequest),
}
#[derive(Clone)]
struct Events(Sender<Event>);
impl accesskit::ActivationHandler for Events {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let _ = self.0.try_send(Event::Activate);
        None
    }
}
impl accesskit::ActionHandler for Events {
    fn do_action(&mut self, req: ActionRequest) {
        let _ = self.0.try_send(Event::Act(req));
    }
}
impl accesskit::DeactivationHandler for Events {
    fn deactivate_accessibility(&mut self) {
        let _ = self.0.try_send(Event::Deactivate);
    }
}

struct WindowAccessibility {
    adapter: Option<Adapter>,
    bounds: HashMap<NodeId, accesskit::Rect>,
    needs_layout: bool,
    listening: bool,
    target: Option<WeakEntity<FileManager>>,
    settings: Option<WeakEntity<crate::settings::Settings>>,
    actions: HashMap<NodeId, Target>,
    components: super::semantics::ComponentActions,
    pending: Option<TreeUpdate>,
    updates: super::semantics::Updates,
    frame: super::semantics::FrameCache,
    revision: u64,
    legacy: Option<LegacyState>,
    legacy_dirty: bool,
    legacy_suppressed: bool,
    legacy_inputs: Vec<LegacyInput>,
}

#[derive(PartialEq)]
struct LegacyState {
    view: gpui::EntityId,
    focus: Option<gpui::FocusHandle>,
    viewport: gpui::Size<gpui::Pixels>,
    scroll_top: usize,
    tour: Option<tour::Step>,
    history: bool,
}

type LegacyInput = (
    WeakEntity<gpui_component::input::InputState>,
    gpui::SharedString,
);
thread_local! {
    static WINDOWS:RefCell<HashMap<WindowId,Weak<RefCell<WindowAccessibility>>>>=RefCell::new(HashMap::new());
}
#[derive(Clone)]
pub(super) struct Accessibility(Rc<RefCell<WindowAccessibility>>);
pub(super) fn platform(_window: &Window) -> (Option<Adapter>, async_channel::Receiver<Event>) {
    let (send, recv) = async_channel::unbounded();
    let events = Events(send);
    #[cfg(target_os = "linux")]
    let adapter = Some(Adapter::new(events.clone(), events.clone(), events));
    #[cfg(target_os = "macos")]
    let adapter = {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match HasWindowHandle::window_handle(_window)
            .ok()
            .map(|h| h.as_raw())
        {
            Some(RawWindowHandle::AppKit(h)) => {
                // GPUI owns this NSView for the lifetime of its window.
                Some(unsafe { Adapter::new(h.ns_view.as_ptr(), events.clone(), events) })
            }
            _ => None,
        }
    };
    (adapter, recv)
}
impl Accessibility {
    pub fn new(window: &Window, cx: &mut Context<FileManager>) -> Self {
        cx.observe_self(|view, cx| {
            let mut shared = view.accessibility.0.borrow_mut();
            if shared
                .target
                .as_ref()
                .is_some_and(|target| target.entity_id() == cx.entity_id())
            {
                shared.legacy_dirty = true;
            }
        })
        .detach();
        let id = window.window_handle().window_id();
        if let Some(value) = WINDOWS.with(|w| w.borrow().get(&id).and_then(Weak::upgrade)) {
            return Self(value);
        }
        let (adapter, recv) = platform(window);
        let shared = Rc::new(RefCell::new(WindowAccessibility {
            adapter,
            bounds: Default::default(),
            needs_layout: false,
            listening: false,
            target: None,
            settings: None,
            actions: HashMap::new(),
            components: Default::default(),
            pending: None,
            updates: Default::default(),
            frame: Default::default(),
            revision: 0,
            legacy: None,
            legacy_dirty: true,
            legacy_suppressed: false,
            legacy_inputs: Vec::new(),
        }));
        WINDOWS.with(|w| {
            let mut w = w.borrow_mut();
            w.retain(|_, s| s.strong_count() > 0);
            w.insert(id, Rc::downgrade(&shared));
        });
        let weak = Rc::downgrade(&shared);
        cx.spawn_in(window, async move |_, cx| {
            while let Ok(event) = recv.recv().await {
                let Some(shared) = weak.upgrade() else { break };
                if matches!(event, Event::Activate | Event::Deactivate) {
                    let mut state = shared.borrow_mut();
                    state.updates.reset();
                    state.frame = Default::default();
                }
                let settings = shared.borrow().settings.clone();
                if let Some(settings) = settings {
                    let _ = settings.update_in(cx, |settings, w, cx| {
                        settings.accessibility_event(event, w, cx)
                    });
                    continue;
                }
                if matches!(event, Event::Deactivate) {
                    let mut state = shared.borrow_mut();
                    state.listening = false;
                    state.actions.clear();
                    state.components.clear();
                    state.pending = None;
                    state.bounds.clear();
                    state.legacy_inputs.clear();
                    continue;
                }
                if let Event::Act(req) = &event {
                    let action = super::semantics::dispatch(&shared.borrow().components, req);
                    if let Some(action) = action {
                        let _ = cx.update(action);
                        continue;
                    }
                }
                if matches!(event, Event::Activate) {
                    shared.borrow_mut().listening = true;
                }
                let (target, command) = {
                    let state = shared.borrow();
                    let cmd = match &event {
                        Event::Activate | Event::Deactivate => None,
                        Event::Act(req) if !state.legacy_suppressed => {
                            state.actions.get(&req.target_node).cloned()
                        }
                        Event::Act(_) => None,
                    };
                    (state.target.clone(), cmd)
                };
                if let Some(target) = target {
                    let _ = target.update_in(cx, |view, w, cx| match (event, command) {
                        (Event::Act(req), Some(cmd)) => act(view, cmd, req, w, cx),
                        (Event::Activate, _) => {
                            cx.notify();
                            w.refresh();
                        }
                        _ => (),
                    });
                }
            }
        })
        .detach();
        Self(shared)
    }
    pub fn is_listening(&self) -> bool {
        self.0.borrow().listening
    }
    pub fn row_bounds(&self, path: &Path, cx: &Context<FileManager>) -> Option<gpui::AnyElement> {
        self.control_bounds(|| Target::File(path.to_owned()), cx)
    }
    pub(crate) fn file_menu_position(
        &self,
        path: &Path,
        w: &Window,
    ) -> Option<gpui::Point<gpui::Pixels>> {
        let bounds = self.0.borrow();
        let row = bounds.bounds.get(&id(Target::File(path.to_owned())))?;
        let scale = f64::from(w.scale_factor());
        Some(gpui::point(
            px((row.x0 / scale) as f32),
            px((row.y1 / scale) as f32),
        ))
    }
    pub fn composer_bounds(&self, cx: &Context<FileManager>) -> Option<gpui::AnyElement> {
        self.control_bounds(|| Target::Composer, cx)
    }
    pub fn question_input_bounds(
        &self,
        question: &str,
        cx: &Context<FileManager>,
    ) -> Option<gpui::AnyElement> {
        self.control_bounds(|| Target::QuestionInput(question.to_owned()), cx)
    }
    fn control_bounds(
        &self,
        target: impl FnOnce() -> Target,
        cx: &Context<FileManager>,
    ) -> Option<gpui::AnyElement> {
        if !self.0.borrow().listening {
            return None;
        }
        let key = id(target());
        let shared = Rc::downgrade(&self.0);
        let view = cx.entity_id();
        Some(
            gpui::canvas(
                move |b, w, _| {
                    let Some(shared) = shared.upgrade() else {
                        return;
                    };
                    let mut state = shared.borrow_mut();
                    let scale = w.scale_factor() as f64;
                    let x = f32::from(b.origin.x) as f64 * scale;
                    let y = f32::from(b.origin.y) as f64 * scale;
                    let rect = accesskit::Rect::new(
                        x,
                        y,
                        x + f32::from(b.size.width) as f64 * scale,
                        y + f32::from(b.size.height) as f64 * scale,
                    );
                    if state.bounds.insert(key, rect) != Some(rect) && !state.needs_layout {
                        state.needs_layout = true;
                        w.on_next_frame(move |_, app| app.notify(view));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }
    pub fn update(&self, view: &FileManager, w: &Window, cx: &Context<FileManager>) {
        let mut shared = self.0.borrow_mut();
        shared.target = Some(cx.weak_entity());
        if shared.settings.is_some() || !shared.listening {
            return;
        }
        let state = LegacyState {
            view: cx.entity_id(),
            focus: w.focused(cx),
            viewport: w.viewport_size(),
            scroll_top: list_top(view),
            tour: view.visible_tour(),
            history: crate::dialog::current_history(w, cx).is_some(),
        };
        if !shared.legacy_dirty
            && !shared.needs_layout
            && shared.pending.is_some()
            && !state.history
            && shared.legacy.as_ref() == Some(&state)
            && shared.legacy_inputs.iter().all(|(input, value)| {
                input
                    .upgrade()
                    .is_some_and(|input| input.read(cx).value() == *value)
            })
        {
            return;
        }
        shared.legacy = Some(state);
        shared.legacy_dirty = false;
        shared.revision = shared.revision.wrapping_add(1);
        let WindowAccessibility {
            actions,
            bounds,
            needs_layout,
            pending,
            legacy_inputs,
            ..
        } = &mut *shared;
        *needs_layout = false;
        legacy_inputs.clear();
        let tree = build(view, w, cx, actions, bounds, legacy_inputs);
        bounds.retain(|id, _| actions.contains_key(id));
        *pending = Some(tree);
    }
}

pub(super) fn file_window(body: impl IntoElement) -> impl IntoElement {
    super::semantics::WindowElement::new(body, |body, w, cx| {
        let Some(shared) = window_accessibility(w) else {
            body.paint(w, cx);
            return;
        };
        if shared.borrow().pending.is_none() || shared.borrow().settings.is_some() {
            body.paint(w, cx);
            return;
        }
        super::semantics::Frame::begin(w);
        body.paint(w, cx);
        w.defer(cx, move |w, _| {
            let Some(frame) = super::semantics::Frame::end(w) else {
                return;
            };
            let mut shared = shared.borrow_mut();
            let WindowAccessibility {
                adapter,
                pending,
                components,
                updates,
                revision,
                frame: cache,
                legacy_suppressed,
                ..
            } = &mut *shared;
            if let (Some(adapter), Some(base)) = (adapter, pending.as_ref()) {
                *legacy_suppressed = frame.has_modal();
                let tree = cache.update(frame, base, *revision, components);
                updates.publish_frame(adapter, w, tree);
            }
        });
    })
}

fn window_accessibility(w: &Window) -> Option<Rc<RefCell<WindowAccessibility>>> {
    WINDOWS.with(|windows| {
        windows
            .borrow()
            .get(&w.window_handle().window_id())
            .and_then(Weak::upgrade)
    })
}

pub(super) fn set_settings(
    w: &Window,
    settings: Option<WeakEntity<crate::settings::Settings>>,
    cx: &mut App,
) {
    let Some(shared) = window_accessibility(w) else {
        return;
    };
    let mut shared = shared.borrow_mut();
    if shared.settings == settings {
        return;
    }
    shared.settings = settings;
    shared.frame = Default::default();
    if let Some(target) = shared.target.as_ref().and_then(WeakEntity::upgrade) {
        cx.notify(target.entity_id());
    }
}

pub(super) fn settings_publisher(w: &Window) -> Option<Accessibility> {
    window_accessibility(w)
        .filter(|window| window.borrow().settings.is_some())
        .map(Accessibility)
}

impl Accessibility {
    pub(super) fn publish_settings(&self, w: &Window, update: impl FnOnce() -> TreeUpdate) {
        let mut shared = self.0.borrow_mut();
        let WindowAccessibility {
            adapter, updates, ..
        } = &mut *shared;
        if let Some(adapter) = adapter {
            updates.publish(adapter, w, update());
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) fn x11_bounds(w: &Window) -> Option<accesskit::Rect> {
    // GPUI's Linux raw-window-handle entry point panics on X11.
    if std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_none() {
        return None;
    }
    let b = w.bounds();
    let scale = f64::from(w.scale_factor());
    let x = f64::from(f32::from(b.origin.x)) * scale;
    let y = f64::from(f32::from(b.origin.y)) * scale;
    Some(accesskit::Rect::new(
        x,
        y,
        x + f64::from(f32::from(b.size.width)) * scale,
        y + f64::from(f32::from(b.size.height)) * scale,
    ))
}

pub(super) fn publish(adapter: &mut Adapter, w: &Window, update: impl FnOnce() -> TreeUpdate) {
    #[cfg(target_os = "linux")]
    {
        if let Some(rect) = x11_bounds(w) {
            adapter.set_root_window_bounds(rect, rect);
        }
        adapter.update_window_focus_state(w.is_window_active());
        adapter.update_if_active(update);
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(events) = adapter.update_view_focus_state(w.is_window_active()) {
            events.raise()
        }
        if let Some(events) = adapter.update_if_active(update) {
            events.raise()
        }
    }
}
struct Contents<'a> {
    rows: Vec<(NodeId, Node)>,
    actions: &'a mut HashMap<NodeId, Target>,
    bounds: &'a HashMap<NodeId, accesskit::Rect>,
    focus: NodeId,
    inputs: &'a mut Vec<LegacyInput>,
}
pub(super) fn id(key: impl Hash) -> NodeId {
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    NodeId(hash.finish() | (1 << 63))
}
impl Contents<'_> {
    fn node(
        &mut self,
        parent: &mut Node,
        role: Role,
        label: impl Into<Box<str>>,
        target: Target,
        actions: &[Action],
    ) -> (NodeId, Node) {
        let key = id(&target);
        let mut node = Node::new(role);
        node.set_label(label.into());
        if let Some(rect) = self.bounds.get(&key) {
            node.set_bounds(*rect);
        }
        for &a in actions {
            node.add_action(a)
        }
        self.actions.insert(key, target);
        parent.push_child(key);
        (key, node)
    }
    fn button(&mut self, parent: &mut Node, label: impl Into<Box<str>>, target: Target) {
        let item = self.node(parent, Role::Button, label, target, &[Action::Click]);
        self.rows.push(item);
    }
    fn text(&mut self, parent: &mut Node, key: impl Hash, label: impl Into<Box<str>>) {
        let key = id(("text", key));
        let mut node = Node::new(Role::Label);
        node.set_value(label.into());
        parent.push_child(key);
        self.rows.push((key, node));
    }
    fn picture(
        &mut self,
        parent: &mut Node,
        v: &FileManager,
        image: &amplefile_engine::ChatToolImage,
    ) {
        self.button(
            parent,
            format!("Open {}", image.name),
            Target::OpenPicture(image.id.clone()),
        );
        if !v.agent && v.folder.is_some() {
            let show = v.chat.pictures.placed(&image.id);
            let verb = if show {
                "Show in Files"
            } else {
                "Add to Folder"
            };
            self.button(
                parent,
                format!("{verb}, {}", image.name),
                Target::FolderPicture(image.id.clone(), show),
            );
        }
    }
    fn input(
        &mut self,
        parent: &mut Node,
        label: &str,
        target: Target,
        input: &gpui::Entity<gpui_component::input::InputState>,
        w: &Window,
        cx: &App,
    ) {
        let (key, mut node) = self.node(
            parent,
            Role::TextInput,
            label,
            target,
            &[Action::Focus, Action::SetValue],
        );
        let value = input.read(cx).value();
        self.inputs.push((input.downgrade(), value.clone()));
        let mut text = Node::new(Role::TextRun);
        text.set_character_lengths(
            value
                .chars()
                .map(|c| c.len_utf8() as u8)
                .collect::<Vec<_>>(),
        );
        text.set_value(value.to_string());
        let text_id = id(("input-text", key));
        node.push_child(text_id);
        self.rows.push((text_id, text));
        if input.read(cx).focus_handle(cx).is_focused(w) {
            self.focus = key
        }
        self.rows.push((key, node));
    }
}
fn list_top(view: &FileManager) -> usize {
    let scroll = view.scroll.0.borrow();
    scroll
        .deferred_scroll_to_item
        .as_ref()
        .map(|target| target.item_index)
        .unwrap_or_else(|| {
            scroll.last_item_size.map_or(0, |size| {
                (-f32::from(scroll.base_handle.offset().y) / f32::from(size.item.height).max(1.))
                    .max(0.) as usize
            })
        })
}

fn build(
    v: &FileManager,
    w: &Window,
    cx: &App,
    actions: &mut HashMap<NodeId, Target>,
    bounds: &HashMap<NodeId, accesskit::Rect>,
    inputs: &mut Vec<LegacyInput>,
) -> TreeUpdate {
    actions.clear();
    let mut t = Contents {
        rows: vec![],
        actions,
        bounds,
        focus: ROOT,
        inputs,
    };
    let mut root = Node::new(Role::Window);
    root.set_label(if v.agent {
        "AmpleFile Agent".to_owned()
    } else {
        format!("{} — AmpleFile", v.place_name())
    });
    if let Some((owner, history, title)) = crate::dialog::current_history(w, cx) {
        version_history_accessibility::dialog(owner, history, title, &mut t, &mut root, cx);
        t.rows.push((ROOT, root));
        return TreeUpdate {
            nodes: t.rows,
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: t.focus,
        };
    }
    if let Some(step) = v.visible_tour() {
        let (title, body) = v.tour_copy(step);
        let mut tutorial = Node::new(Role::Dialog);
        tutorial.set_label(title);
        tutorial.set_modal();
        t.text(
            &mut tutorial,
            ("tour-progress", step),
            v.tour.progress(step),
        );
        t.text(&mut tutorial, ("tour-copy", step), body);
        use crate::settings::harness_setup::{self, ProviderSurface};
        if step == tour::Step::Model
            && let (Some(catalog), Some(setup)) = (&v.tour.catalog, &v.tour.setup)
        {
            for h in catalog
                .iter()
                .filter(|h| !harness_setup::other(h) || setup.other_open)
            {
                t.text(
                    &mut tutorial,
                    ("tour-provider", h.status.harness),
                    format!("{}, {}", h.status.harness.label(), v.provider_status(h)),
                );
                if let Some(op) = setup
                    .states
                    .get(&h.status.harness)
                    .filter(|op| op.phase == amplefile_engine::SetupPhase::Code)
                {
                    t.input(
                        &mut tutorial,
                        "Sign-in code",
                        Target::TourCode(h.status.harness, op.id),
                        &setup.codes[&h.status.harness],
                        w,
                        cx,
                    );
                }
            }
            if let Some(c) = &v.tour.choice {
                t.text(
                    &mut tutorial,
                    "tour-model-choice",
                    format!("Worker Model, {}", models::display_name(catalog, c)),
                );
            }
            if v.tour.picker
                && let Some(filter) = &v.tour.filter
            {
                t.input(
                    &mut tutorial,
                    "Search Models",
                    Target::TourFilter,
                    filter,
                    w,
                    cx,
                );
                let q = filter.read(cx).value().trim().to_lowercase();
                for h in catalog.iter().filter(|h| h.ready()) {
                    for m in h.models.iter().filter(|m| models::matches(h, m, &q)) {
                        t.button(
                            &mut tutorial,
                            format!("{}, {}", h.status.harness.label(), m.name),
                            Target::TourModel(h.status.harness, m.id.clone()),
                        );
                    }
                }
            }
        }
        for (index, (action, label)) in v.tour.controls(step).into_iter().enumerate() {
            let target = Target::Tour(step, action);
            if index == v.tour.selected {
                t.focus = id(&target);
            }
            let accessible = match action {
                tour::Command::Setup(h)
                | tour::Command::Cancel(h, _)
                | tour::Command::Update(h)
                | tour::Command::SubmitCode(h, _) => format!("{label} {}", h.label()),
                _ => label.to_owned(),
            };
            t.button(&mut tutorial, accessible, target);
        }
        root.push_child(NodeId(4));
        t.rows.push((NodeId(4), tutorial));
        t.rows.push((ROOT, root));
        return TreeUpdate {
            nodes: t.rows,
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: t.focus,
        };
    }
    if !v.agent {
        for pane in [panes::Pane::Sidebar, panes::Pane::Inspector] {
            if pane == panes::Pane::Inspector && !v.panel {
                continue;
            }
            let (key, mut divider) = t.node(
                &mut root,
                Role::Splitter,
                pane.label(),
                Target::Divider(pane),
                &[
                    Action::Focus,
                    Action::Increment,
                    Action::Decrement,
                    Action::SetValue,
                ],
            );
            let (min, _, max) = pane.limits();
            divider.set_orientation(accesskit::Orientation::Vertical);
            divider.set_min_numeric_value(min.into());
            divider.set_max_numeric_value(max.into());
            divider.set_numeric_value(v.pane_width(pane, w).into());
            divider.set_numeric_value_step(8.);
            if v.panes.focus(pane).is_focused(w) {
                t.focus = key;
            }
            t.rows.push((key, divider));
        }
        if !v.search.open && !v.is_trash() {
            let len = v.entries.len();
            let cols = v.columns(w);
            let (list_id, mut list) = t.node(
                &mut root,
                Role::ListBox,
                if v.special == Some(SpecialPlace::Recents) {
                    "Recent files".into()
                } else {
                    format!("{} contents", v.place_name())
                },
                Target::Files,
                &[Action::Focus, Action::ScrollDown, Action::ScrollUp],
            );
            list.set_multiselectable();
            if v.focus.is_focused(w) {
                t.focus = list_id;
            }
            let top = list_top(v).saturating_mul(cols).min(len);
            let count = ((f32::from(w.bounds().size.height) / 24.).ceil() as usize + 2) * cols;
            let end = top.saturating_add(count).min(len);
            for i in (top..end).chain(
                v.cursor
                    .filter(|i| *i < v.entries.len() && !(*i >= top && *i < end)),
            ) {
                let e = &v.entries[i];
                let (key, mut node) = t.node(
                    &mut list,
                    Role::ListBoxOption,
                    e.name.clone(),
                    Target::File(e.path.clone()),
                    &[Action::Focus, Action::Click, Action::ScrollIntoView],
                );
                node.set_selected(v.selected.contains(&e.path));
                node.set_size_of_set(v.entries.len());
                node.set_position_in_set(i + 1);
                if v.mode == places::ViewMode::Icons {
                    node.set_row_index(i / cols);
                    node.set_column_index(i % cols);
                }
                node.set_description(format!(
                    "{}{}{}{}",
                    places::kind_label(e),
                    e.modified
                        .map(|value| format!(", {}", places::date(value)))
                        .unwrap_or_default(),
                    e.size_bytes
                        .map(|size| format!(", {}", places::bytes(size)))
                        .unwrap_or_default(),
                    if v.worker_changed(&e.path) {
                        ", Changed by the Worker"
                    } else {
                        ""
                    },
                ));
                if v.focus.is_focused(w) && v.cursor == Some(i) {
                    t.focus = key
                }
                t.rows.push((key, node));
            }
            t.rows.push((list_id, list));
        }
    }
    if v.agent {
        if let Some(error) = v.agent_load_error() {
            t.text(
                &mut root,
                "agent-load-error",
                format!("The AmpleFile Agent is unavailable. {error}"),
            );
            t.button(&mut root, "Try Again", Target::RetryAgent);
            t.rows.push((ROOT, root));
            return TreeUpdate {
                nodes: t.rows,
                tree: Some(TreeInfo::new(ROOT)),
                tree_id: TreeId::ROOT,
                focus: t.focus,
            };
        }
        let history = v.agent_history.as_ref().filter(|history| history.open);
        t.button(
            &mut root,
            if history.is_some() {
                "Back to Chat"
            } else {
                "Chats"
            },
            Target::AgentChats,
        );
        if history.is_none() {
            t.text(&mut root, "agent-chat-title", v.agent_chat_title());
            if v.chat.unavailable {
                t.text(&mut root, "agent-missing-chat", "This Chat is unavailable.");
                t.button(&mut root, "Choose Another Chat", Target::AgentChats);
                t.rows.push((ROOT, root));
                return TreeUpdate {
                    nodes: t.rows,
                    tree: Some(TreeInfo::new(ROOT)),
                    tree_id: TreeId::ROOT,
                    focus: t.focus,
                };
            }
        }
        if let Some(history) = history {
            t.input(
                &mut root,
                "Search Chats",
                Target::AgentChatSearch,
                &history.query,
                w,
                cx,
            );
            if v.agent_unsaved_draft_visible() && !v.agent_send_pending() {
                t.button(&mut root, "New Chat · Draft", Target::ResumeAgentDraft);
            }
            for row in v.agent_filtered_chats() {
                let chat = &row.chat;
                let status = row.status;
                let label = status.map_or_else(
                    || chat.title.clone(),
                    |status| format!("{} · {status}", chat.title),
                );
                t.button(&mut root, label, Target::AgentChat(chat.id.clone()));
                if !history.busy && status != Some("Working") {
                    t.button(
                        &mut root,
                        format!("Actions for {}", chat.title),
                        Target::AgentChatActions(chat.id.clone()),
                    );
                }
            }
            match &history.editing {
                Some(agent::HistoryEdit::Menu(id)) if !history.busy => {
                    t.button(&mut root, "Rename", Target::AgentChatRename(id.clone()));
                    if !matches!(
                        v.agent_chat_status(id),
                        Some("Question" | "Needs Your Answer")
                    ) {
                        t.button(
                            &mut root,
                            "Delete Chat",
                            Target::AgentChatDelete(id.clone()),
                        );
                    }
                }
                Some(agent::HistoryEdit::Rename(id)) if !history.busy => {
                    t.input(
                        &mut root,
                        "Chat Title",
                        Target::AgentChatTitle,
                        &history.rename,
                        w,
                        cx,
                    );
                    if !history.rename.read(cx).value().trim().is_empty() {
                        t.button(&mut root, "Save", Target::AgentChatSave(id.clone()));
                    }
                }
                _ => {}
            }
            if let Some(error) = &history.error {
                t.text(&mut root, "agent-history-error", error.clone());
            }
            t.rows.push((ROOT, root));
            return TreeUpdate {
                nodes: t.rows,
                tree: Some(TreeInfo::new(ROOT)),
                tree_id: TreeId::ROOT,
                focus: t.focus,
            };
        }
    }
    if let Some(path) = version_history_accessibility::selected_file(v) {
        t.button(
            &mut root,
            "Version History",
            Target::OpenVersionHistory(path.to_owned()),
        );
    }
    if v.agent || v.panel {
        if let Some(child) = v
            .selected_child()
            .filter(|_| v.chat.tab == chat::PanelTab::Chat)
        {
            t.button(
                &mut root,
                format!("Back to {}", v.parent_chat_title(child)),
                Target::ChatBack,
            );
            t.text(&mut root, "open-child-title", child.title.clone());
            t.text(&mut root, "open-child-status", v.child_meta(child));
            if let Some((task, id)) = &child.native {
                if let Some(n) = v
                    .chat
                    .turns
                    .iter()
                    .find(|t| t.request.id == *task)
                    .and_then(|t| t.native_children.iter().find(|n| &n.id == id))
                {
                    t.text(&mut root, "native-assignment", n.prompt.clone());
                    for step in &n.steps {
                        t.text(
                            &mut root,
                            ("native-step", &step.id),
                            format!("{}: {}", step.title, step.text),
                        );
                    }
                }
            }
        } else if !v.agent && v.chat.tab == chat::PanelTab::Chat {
            t.button(&mut root, v.back_label(), Target::ChatBack);
            if let Some(chat) = v.chat.chats.iter().find(|c| c.id == v.chat.id) {
                t.text(&mut root, "open-chat-title", chat.title.clone());
            }
        } else if !v.agent && v.folder.is_some() {
            let tabs_id = id("inspector-tabs");
            let mut tabs = Node::new(Role::TabList);
            tabs.set_label("Panel");
            for (label, target, active) in [
                ("Info", Target::Info, v.chat.tab == chat::PanelTab::Info),
                (
                    "History",
                    Target::History,
                    v.chat.tab == chat::PanelTab::History,
                ),
            ] {
                let (id, mut tab) = t.node(
                    &mut tabs,
                    Role::Tab,
                    label,
                    target,
                    &[Action::Click, Action::Focus],
                );
                tab.set_selected(active);
                if v.inspector_focus[usize::from(label == "History")].is_focused(w) {
                    t.focus = id;
                }
                t.rows.push((id, tab));
            }
            root.push_child(tabs_id);
            t.rows.push((tabs_id, tabs));
        }
        match v.chat.tab {
            chat::PanelTab::Info => {
                if !v.agent && v.special.is_none() && v.folder.is_none() && !v.loading {
                    if v.can_connect_here() {
                        t.text(
                            &mut root,
                            "connect-info",
                            "Connect this folder to add a Worker and History.",
                        );
                        t.button(&mut root, "Connect This Folder", Target::ConnectFromInfo);
                    } else if v.setup_ai_needed() {
                        t.text(
                            &mut root,
                            "connect-info",
                            "Set up an AI agent app to message Workers.",
                        );
                    }
                    if v.setup_ai_needed() {
                        t.button(&mut root, "Set Up AI…", Target::SetUpPanelAi);
                    }
                }
                if !v.agent && v.special.is_none() && v.folder.is_some() && !v.chat.has_message {
                    for label in v.suggested_requests() {
                        t.button(
                            &mut root,
                            label.clone(),
                            Target::SuggestedRequest(v.path.clone(), label),
                        );
                    }
                }
                if v.special.is_none()
                    && v.selected.is_empty()
                    && v.folder.as_ref().is_some_and(|f| f.root == v.path)
                {
                    let templates = v.suggested_automations();
                    if !templates.is_empty() {
                        let (id, mut list) = t.node(
                            &mut root,
                            Role::Button,
                            "Automations",
                            Target::AutomationList(v.path.clone()),
                            &[Action::Click],
                        );
                        list.set_expanded(!v.extras.templates_collapsed);
                        t.rows.push((id, list));
                    }
                    if !v.extras.templates_collapsed {
                        for row in templates {
                            if let (Some(title), Some(key)) =
                                (row["title"].as_str(), row["automationId"].as_str())
                            {
                                let (id, mut item) = t.node(
                                    &mut root,
                                    Role::Switch,
                                    title,
                                    Target::FolderAutomation(v.path.clone(), key.to_owned()),
                                    &[Action::Click],
                                );
                                item.set_toggled((row["enabled"] == true).into());
                                t.rows.push((id, item));
                            }
                        }
                    }
                }

                if !v.agent
                    && v.special.is_none()
                    && v.selected.is_empty()
                    && v.folder.as_ref().is_some_and(|f| f.root == v.path)
                    && let Some(index) = v.smart.status.as_ref().filter(|s| s.master_enabled)
                {
                    let phase = crate::panel_search::Phase::for_status(
                        Some(index),
                        v.smart.error.is_some(),
                    );
                    t.button(&mut root, phase.tile(), Target::SmartSearch);
                }
                if v.extras.setup_offer && !v.agent && v.folder.is_some() {
                    t.button(&mut root, "Set Up for Me", Target::FolderSetup(true));
                    t.button(&mut root, "No Thanks", Target::FolderSetup(false));
                }
                if v.is_trash() {
                    let text = if v.trash.saved.selected.len() == 1 {
                        v.trash
                            .chosen()
                            .next()
                            .map(|i| {
                                format!(
                                    "{}. In the Trash. Was in {}. Deleted {}. Size {}",
                                    i.name,
                                    trash::location_text(i),
                                    trash::deleted_text(i),
                                    trash::size_text(i)
                                )
                            })
                            .unwrap_or_default()
                    } else if v.trash.saved.selected.is_empty() {
                        "The computer’s Trash".into()
                    } else {
                        format!(
                            "{} in the Trash",
                            places::item_count(v.trash.saved.selected.len())
                        )
                    };
                    t.text(&mut root, "inspector", text);
                } else if v.special.is_some() {
                    t.text(
                        &mut root,
                        "inspector",
                        "Recents. Files changed in the last 30 days",
                    );
                } else if v.selected.len() > 1 {
                    t.text(
                        &mut root,
                        "inspector",
                        format!("{} Items Selected", v.selected.len()),
                    );
                    for (i, e) in v
                        .entries
                        .iter()
                        .filter(|e| v.selected.contains(&e.path))
                        .take(8)
                        .enumerate()
                    {
                        t.text(&mut root, ("selected-info", i), e.name.clone());
                    }
                    if v.selected.len() > 8 {
                        t.text(
                            &mut root,
                            "selection-overflow",
                            format!("{} more", v.selected.len() - 8),
                        );
                    }
                } else {
                    let entry = v
                        .selected
                        .first()
                        .and_then(|path| v.entries.iter().find(|e| e.path == *path));
                    let label = entry.map_or_else(|| v.place_name(), |e| e.name.clone());
                    t.text(&mut root, "inspector", label);
                    for (k, value) in &v.item_info.rows {
                        t.text(&mut root, ("item-info", k), format!("{k}, {value}"));
                    }
                    if entry.is_none_or(|e| e.kind == amplefile_core::EntryKind::Folder) {
                        let path = entry.map_or(&v.path, |e| &e.path);
                        match v.measurement(path) {
                            Some(item_info::Measurement::Ready(size)) => t.text(
                                &mut root,
                                "folder-size",
                                format!(
                                    "{}, {}",
                                    places::bytes(size.bytes),
                                    places::item_count(size.items as usize)
                                ),
                            ),
                            Some(item_info::Measurement::Calculating) => {
                                t.text(&mut root, "folder-size", "Calculating…")
                            }
                            other => t.button(
                                &mut root,
                                if other.is_some() {
                                    "Try Again"
                                } else {
                                    "Calculate Size"
                                },
                                Target::MeasureFolder(path.clone()),
                            ),
                        }
                    }
                }
                if !v.item_info.related.is_empty() {
                    t.text(&mut root, "related-files", "Related");
                    for p in &v.item_info.related {
                        t.button(
                            &mut root,
                            format!("Show {}", p.display()),
                            Target::RelatedFile(p.clone()),
                        );
                    }
                }
            }
            chat::PanelTab::History => {
                let file = v.history_file().is_some();
                t.text(
                    &mut root,
                    "history-heading",
                    if file { "Versions" } else { "Changes" },
                );
                if v.chat.history_loading {
                    t.text(&mut root, "history-status", "Loading History…");
                } else if let Some(error) = &v.chat.history_read_error {
                    t.text(&mut root, "history-status", error.clone());
                    t.button(&mut root, "Try Again", Target::RetryHistory);
                } else if v.chat.history.is_empty() {
                    t.text(
                        &mut root,
                        "history-status",
                        if file {
                            "No earlier versions yet."
                        } else {
                            "No changes yet."
                        },
                    );
                }
                if let Some(undo) = v.chat.history_undo.clone() {
                    t.button(&mut root, "Undo Restore", Target::UndoRestore(undo));
                }
                for (i, s) in v
                    .chat
                    .history
                    .iter()
                    .take(v.chat.visible_history())
                    .enumerate()
                {
                    t.text(
                        &mut root,
                        ("history", i),
                        if s.restore.is_none() {
                            format!("{} · {} · Current", s.title, s.detail)
                        } else {
                            format!("{} · {}", s.title, s.detail)
                        },
                    );
                    if let Some(action) = s.restore.clone() {
                        t.button(
                            &mut root,
                            format!("{} {}", s.label, s.title),
                            Target::Restore(action),
                        );
                    }
                }
                if let Some(label) = v.chat.history_disclosure() {
                    t.button(&mut root, label, Target::MoreHistory);
                }
            }
            chat::PanelTab::Chat => {
                if let Some((_, folder)) = v.chat_context() {
                    let id = v
                        .selected_child()
                        .map_or(v.chat.id.as_str(), |c| c.chat.as_str());
                    for c in v.extras.branches.children(&folder, id) {
                        t.button(
                            &mut root,
                            format!("Open {}", c.title),
                            Target::Child(c.chat.clone()),
                        );
                    }
                }
                if v.selected_child().is_none_or(|c| c.native.is_none()) {
                    for question in &v.chat.questions.rows {
                        let id = &question.question_id;
                        t.text(&mut root, ("person-question", id), question.text.clone());
                        for option in &question.options {
                            t.button(
                                &mut root,
                                option.clone(),
                                Target::QuestionOption(id.clone(), option.clone()),
                            );
                        }
                        if let Some(input) = v.chat.questions.inputs.get(id) {
                            t.input(
                                &mut root,
                                &format!("Your answer to {}", question.text),
                                Target::QuestionInput(id.clone()),
                                input,
                                w,
                                cx,
                            );
                            t.button(&mut root, "Send Answer", Target::AnswerQuestion(id.clone()));
                        }
                    }
                    let mut image_ids = std::collections::HashSet::new();
                    use crate::transcript::Line;
                    for line in v.chat.transcript.visible_lines() {
                        let m = match line {
                            Line::Portable(i) => &v.chat.messages[i],
                            Line::Prompt(i) | Line::Reply(i) => {
                                let turn = &v.chat.turns[i];
                                let (id, text) = match line {
                                    Line::Prompt(_) => {
                                        (turn.user_message_id(), &turn.request.prompt)
                                    }
                                    _ => (turn.assistant_message_id(), &turn.reply),
                                };
                                t.text(&mut root, ("message", id), text.clone());
                                continue;
                            }
                            Line::Error(i) => {
                                let turn = &v.chat.turns[i];
                                if let Some(error) = &turn.error {
                                    t.text(
                                        &mut root,
                                        ("turn-error", turn.request.id),
                                        error.clone(),
                                    );
                                }
                                continue;
                            }
                            _ => continue,
                        };
                        t.text(&mut root, ("message", &m.id), m.content.clone());
                        for image in crate::chat_pictures::portable(m).filter_map(|raw| {
                            serde_json::from_value::<amplefile_engine::ChatToolImage>(raw.clone())
                                .ok()
                        }) {
                            if v.chat.pictures.ready(&image.id)
                                && image_ids.insert(image.id.clone())
                            {
                                t.picture(&mut root, v, &image);
                            }
                        }
                    }
                    for image in v
                        .chat
                        .turns
                        .iter()
                        .flat_map(|turn| turn.tools.iter())
                        .filter_map(|tool| tool.image.as_ref())
                    {
                        if v.chat.pictures.ready(&image.id) && image_ids.insert(image.id.clone()) {
                            t.picture(&mut root, v, image);
                        }
                    }
                }
            }
        }
        if v.agent
            && let Some(work) = &v.chat.questions.work
        {
            for (index, label) in crate::chat_work::agent_placement_labels(work)
                .into_iter()
                .enumerate()
            {
                t.text(&mut root, ("agent-placement", index), label);
            }
            if !work.children.is_empty() {
                t.text(&mut root, "agent-delegated-work", "Delegated Work");
                for (index, child) in work.children.iter().enumerate() {
                    t.text(
                        &mut root,
                        ("agent-work-child", index),
                        format!("{} · {}", child.title, child.label),
                    );
                }
            }
            for file in &work.files {
                let title = places::folder_name(Path::new(&file.path));
                t.button(
                    &mut root,
                    title,
                    Target::AgentResultFile(file.connected_folder_id.clone(), file.path.clone()),
                );
            }
        }
        if (v.agent || v.folder.is_some()) && v.chat.child.is_none() {
            if v.agent || v.chat.tab == chat::PanelTab::Chat {
                for path in &v.chat.refs.items {
                    let label = if path.contains("://") {
                        path.clone()
                    } else {
                        places::folder_name(Path::new(path))
                    };
                    t.button(
                        &mut root,
                        format!("Remove {label}"),
                        Target::RemoveChatReference(path.clone()),
                    );
                }
            }
            if !v.agent && v.chat.tab != chat::PanelTab::Chat {
                let (count, first) = v.reference_summary();
                if let Some((path, _)) = first {
                    t.button(
                        &mut root,
                        format!("Remove {}", places::folder_name(Path::new(path))),
                        Target::RemoveInfoReference(path.to_owned()),
                    );
                    if count > 1 {
                        t.text(
                            &mut root,
                            "additional-references",
                            format!("+{}", count - 1),
                        );
                    }
                }
            }

            t.input(
                &mut root,
                &v.composer_hint(),
                Target::Composer,
                &v.chat.input,
                w,
                cx,
            );
            let (key, mut trigger) = t.node(
                &mut root,
                Role::Button,
                if v.chat.models.needs_setup() {
                    v.chat.models.label()
                } else {
                    format!("Model, {}", v.chat.models.label())
                },
                Target::ModelMenu,
                &[Action::Click],
            );
            trigger.set_expanded(v.chat.models.open);
            trigger.set_has_popup(accesskit::HasPopup::Listbox);
            t.rows.push((key, trigger));
            if v.chat.tab == crate::chat::PanelTab::Chat && v.chat.models.selected.is_some() {
                let (detail, _) = v.context_details();
                let (key, mut context) = t.node(
                    &mut root,
                    Role::Button,
                    "Context",
                    Target::ShowContext,
                    &[Action::Click],
                );
                context.set_description(detail.clone());
                context.set_expanded(v.chat.models.context_open);
                t.rows.push((key, context));
                if v.chat.models.context_open {
                    t.text(&mut root, "context-detail", detail);
                    if v.can_compact_chat() {
                        t.button(&mut root, "Compact Chat", Target::CompactChat);
                    }
                }
            }
            if v.chat.models.open {
                let picker = &v.chat.models;
                if picker.filterable() {
                    t.input(
                        &mut root,
                        "Search Chat Models",
                        Target::ModelFilter,
                        &picker.filter,
                        w,
                        cx,
                    );
                }
                if picker.overridden {
                    t.button(&mut root, "Use Default", Target::ModelDefault);
                }
                let query = picker.filter.read(cx).value().to_lowercase();
                let mut list = Node::new(Role::ListBox);
                list.set_label("Chat Models");
                for provider in &picker.catalog {
                    let harness = provider.status.harness;
                    let mut group = Node::new(Role::Group);
                    group.set_label(harness.label());
                    for model in provider
                        .models
                        .iter()
                        .filter(|m| models::matches(provider, m, &query))
                    {
                        let (key, mut option) = t.node(
                            &mut group,
                            Role::ListBoxOption,
                            model.name.clone(),
                            Target::Model(harness, model.id.clone(), None),
                            &[Action::Click],
                        );
                        option.set_selected(picker.selected.as_ref().is_some_and(|choice| {
                            choice.id == harness && choice.model == model.id
                        }));
                        t.rows.push((key, option));
                    }
                    if !group.children().is_empty() {
                        let key = id(("model-provider", harness));
                        list.push_child(key);
                        t.rows.push((key, group));
                    }
                }
                let key = id("chat-models");
                root.push_child(key);
                t.rows.push((key, list));
                if query.trim().is_empty() && !v.agent {
                    for provider in picker.catalog.iter().filter(|p| !p.ready()) {
                        t.button(
                            &mut root,
                            format!("Set up {}", provider.status.harness.label()),
                            Target::ComposerSettings(Some(provider.status.harness)),
                        );
                    }
                }
                t.button(&mut root, "Model Settings", Target::ComposerSettings(None));
                if let Some(c) = &picker.selected
                    && let Some(r) =
                        models::model_info(&picker.catalog, c).and_then(|m| m.reasoning.as_ref())
                {
                    for level in &r.levels {
                        let (key, mut option) = t.node(
                            &mut root,
                            Role::RadioButton,
                            format!("Reasoning, {level}"),
                            Target::Model(c.id, c.model.clone(), Some(level.clone())),
                            &[Action::Click],
                        );
                        option.set_toggled((c.thinking.as_ref() == Some(level)).into());
                        t.rows.push((key, option));
                    }
                }
            }
        }
    }
    if v.chat.tab == crate::chat::PanelTab::Chat && v.panel {
        let label = if !v.chat.questions.rows.is_empty()
            || v.chat
                .turns
                .iter()
                .any(|turn| !turn.status.is_terminal() && turn.interaction.is_some())
        {
            Some("Worker has a question")
        } else if v.chat.stopping {
            Some("Stopping")
        } else if v.chat.running().is_some() {
            Some("Worker is working")
        } else {
            v.chat
                .turns
                .last()
                .filter(|turn| v.chat.reply_notice == Some(turn.request.id))
                .map(|_| {
                    if v.agent {
                        "The AmpleFile Agent replied."
                    } else {
                        "The Worker replied."
                    }
                })
        };
        if let Some(label) = label {
            let key = id(("chat-announcement", &v.chat.id, v.chat.reply_notice));
            let mut status = Node::new(Role::Status);
            status.set_live(accesskit::Live::Polite);
            status.set_label(label);
            root.push_child(key);
            t.rows.push((key, status));
        }
    }
    for (key, message, error) in [
        (NodeId(3), &v.error, true),
        (NodeId(5), &v.operation_notice, false),
    ] {
        if let Some(message) = message {
            let mut status = Node::new(if error { Role::Alert } else { Role::Status });
            status.set_live(if error {
                accesskit::Live::Assertive
            } else {
                accesskit::Live::Polite
            });
            status.set_label(message.clone());
            root.push_child(key);
            t.rows.push((key, status));
        }
    }
    t.rows.push((ROOT, root));
    let mut tree = TreeInfo::new(ROOT);
    tree.toolkit_name = Some("GPUI".into());
    TreeUpdate {
        nodes: t.rows,
        tree: Some(tree),
        tree_id: TreeId::ROOT,
        focus: t.focus,
    }
}
fn act(
    v: &mut FileManager,
    target: Target,
    req: ActionRequest,
    w: &mut Window,
    cx: &mut Context<FileManager>,
) {
    if let Target::VersionHistory(owner, control) = target {
        // Restore and Undo read the file view's shared job state.
        w.defer(cx, move |w, cx| {
            version_history_accessibility::act(owner, control, w, cx)
        });
        return;
    }
    if crate::dialog::current_history(w, cx).is_some() {
        return;
    }
    match target {
        Target::Tour(step, action) => v.tour_command(step, action, w, cx),
        Target::TourModel(h, model) => v.tour_choose_model(
            amplefile_engine::ModelChoice {
                id: h,
                model,
                thinking: None,
            },
            cx,
        ),
        Target::TourFilter | Target::TourCode(_, _) => {
            if v.tour.step != Some(tour::Step::Model) {
                return;
            }
            let input = match target {
                Target::TourFilter if v.tour.picker => v.tour.filter.as_ref(),
                Target::TourCode(h, id) => v
                    .tour
                    .setup
                    .as_ref()
                    .filter(|s| s.states.get(&h).is_some_and(|op| op.id == id))
                    .and_then(|s| s.codes.get(&h)),
                _ => None,
            };
            if let Some(input) = input {
                input.update(cx, |f, cx| {
                    f.focus(w, cx);
                    if let (Action::SetValue, Some(ActionData::Value(value))) =
                        (req.action, req.data)
                    {
                        f.set_value(value.into_string(), w, cx);
                    }
                });
            }
        }
        Target::Files => match req.action {
            Action::Focus => v.focus.focus(w),
            Action::ScrollDown | Action::ScrollUp => {
                let page = ((f32::from(w.bounds().size.height) / 32.).floor() as usize)
                    .saturating_sub(3)
                    .max(1)
                    * v.columns(w);
                let (cur, len) = (v.cursor.unwrap_or(0), v.entries.len());
                let i = if req.action == Action::ScrollDown {
                    cur.saturating_add(page)
                } else {
                    cur.saturating_sub(page)
                };
                v.select(i.min(len.saturating_sub(1)), false, false, w, cx);
            }
            _ => (),
        },
        Target::File(path) => {
            if let Some(i) = v.entries.iter().position(|f| f.path == path) {
                v.select(i, false, false, w, cx);
            }
        }
        Target::SmartSearch => v.open_smart_search(cx),
        Target::Divider(pane) => {
            let width = v.pane_width(pane, w);
            match (req.action, req.data) {
                (Action::Focus, _) => v.panes.focus(pane).focus(w),
                (Action::Increment, _) => v.adjust_pane(pane, width + 8., w, cx),
                (Action::Decrement, _) => v.adjust_pane(pane, width - 8., w, cx),
                (Action::SetValue, Some(ActionData::NumericValue(n))) if n.is_finite() => {
                    v.adjust_pane(pane, n as f32, w, cx)
                }
                _ => (),
            }
        }
        Target::ChatBack => v.chat_back(w, cx),
        Target::AgentChats => v.toggle_agent_chats(w, cx),
        Target::AgentResultFile(folder, path) => {
            if let Some(file) = v
                .chat
                .questions
                .work
                .as_ref()
                .and_then(|work| {
                    work.files
                        .iter()
                        .find(|file| file.connected_folder_id == folder && file.path == path)
                })
                .cloned()
            {
                v.open_work_file(file, cx);
            }
        }
        Target::RetryAgent => v.load_agent(w, cx),
        Target::RemoveChatReference(path) => v.remove_chat_reference(&path, cx),
        Target::ResumeAgentDraft => v.new_agent_chat(w, cx),
        Target::AgentChat(id) => {
            if v.agent_history.as_ref().is_some_and(|history| history.open)
                && v.agent_filtered_chats().any(|row| row.chat.id == id)
            {
                v.select_agent_chat(id, w, cx);
            }
        }
        Target::AgentChatActions(id) => v.toggle_agent_chat_actions(id, cx),
        Target::AgentChatRename(id) => v.begin_agent_rename(id, w, cx),
        Target::AgentChatDelete(id) => v.delete_agent_chat(id, w, cx),
        Target::AgentChatSave(id) => v.submit_agent_rename(id, w, cx),
        Target::AgentChatSearch | Target::AgentChatTitle => {
            if let Some(history) = v.agent_history.as_ref().filter(|history| history.open) {
                let entity = if target == Target::AgentChatTitle {
                    &history.rename
                } else {
                    &history.query
                };
                entity.update(cx, |input, cx| {
                    if let (Action::SetValue, Some(ActionData::Value(value))) =
                        (req.action, req.data)
                    {
                        input.set_value(String::from(value), w, cx);
                    }
                    input.focus(w, cx);
                });
            }
        }
        Target::Child(chat) => v.open_chat(chat, w, cx),
        Target::Info => v.focus_inspector_tab(false, w, cx),
        Target::History => v.focus_inspector_tab(true, w, cx),
        Target::OpenVersionHistory(path) => {
            if version_history_accessibility::selected_file(v) == Some(path.as_path()) {
                v.open_version_history(&path, w, cx);
            }
        }
        Target::VersionHistory(_, _) => {}

        Target::ConnectFromInfo => v.connect(w, cx),
        Target::SetUpPanelAi => v.open_panel_ai_setup(w, cx),
        Target::Restore(action) | Target::UndoRestore(action) => v.restore_history(action, w, cx),
        Target::RelatedFile(path) => v.show_related_file(path, w, cx),
        Target::RetryHistory => v.show_history(cx),
        Target::RemoveInfoReference(path) => {
            if v.chat.tab != chat::PanelTab::Chat
                && v.reference_summary().1.is_some_and(|(p, _)| p == path)
            {
                v.remove_info_reference(&path, cx);
            }
        }
        Target::MeasureFolder(path) => {
            let current = v.selected.first().unwrap_or(&v.path);
            if v.chat.tab == chat::PanelTab::Info && v.selected.len() <= 1 && current == &path {
                v.measure(path, cx);
            }
        }
        Target::MoreHistory => v.toggle_history(cx),
        Target::FolderPicture(id, reveal) => v.folder_picture(id, reveal, w, cx),
        Target::SuggestedRequest(path, label) => {
            if v.path == path
                && v.chat.tab == chat::PanelTab::Info
                && !v.chat.has_message
                && v.suggested_requests().contains(&label)
            {
                v.send_suggestion(label, w, cx);
            }
        }
        Target::AutomationList(path) => {
            if v.path == path {
                v.toggle_automation_list(cx)
            }
        }
        Target::FolderAutomation(path, id) => {
            if v.path == path
                && let Some(row) = v
                    .suggested_automations()
                    .into_iter()
                    .find(|row| row["automationId"] == id)
                    .cloned()
            {
                let enabled = row["enabled"] != true;
                v.toggle_template(row, enabled, cx);
            }
        }
        Target::FolderSetup(send) => v.answer_setup(send, w, cx),
        Target::OpenPicture(id) => v.open_chat_picture(id, cx),
        Target::QuestionOption(id, answer) => v.answer_person_question(&id, answer, cx),
        Target::AnswerQuestion(id) => {
            if let Some(input) = v.chat.questions.inputs.get(&id) {
                v.answer_person_question(&id, input.read(cx).value().to_string(), cx);
            }
        }
        Target::QuestionInput(id) => {
            if let Some(input) = v.chat.questions.inputs.get(&id) {
                input.update(cx, |s, cx| {
                    if let (Action::SetValue, Some(ActionData::Value(value))) =
                        (req.action, req.data)
                    {
                        s.set_value(String::from(value), w, cx);
                    }
                    s.focus(w, cx);
                });
                cx.notify();
            }
        }
        Target::ModelMenu => v.show_models(false, w, cx),
        Target::ShowContext => {
            v.chat.models.context_open = !v.chat.models.context_open;
            v.chat.models.open = false;
            cx.notify();
        }
        Target::CompactChat => v.compact_current_chat(None, None, w, cx),
        Target::ComposerSettings(providers) => v.open_composer_settings(providers.is_some(), w, cx),
        Target::ModelDefault => v.choose_model(None, cx),
        Target::Model(id, model, thinking) => v.choose_model(
            Some(amplefile_engine::ModelChoice {
                id,
                model,
                thinking,
            }),
            cx,
        ),
        Target::Composer | Target::ModelFilter => {
            if target == Target::Composer && v.agent_send_pending() {
                return;
            }
            let input = if target == Target::Composer {
                &v.chat.input
            } else if target == Target::ModelFilter {
                &v.chat.models.filter
            } else {
                &v.search.input
            };
            input.update(cx, |s, cx| {
                if let (Action::SetValue, Some(ActionData::Value(value))) = (req.action, req.data) {
                    s.set_value(String::from(value), w, cx);
                }
                s.focus(w, cx);
            });
            cx.notify();
        }
    }
}
