//! Per-window semantic tree for the native file manager. Accessibility actions
//! are dispatched to the same FileManager methods as pointer and key input.
use super::*;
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
const ROOT: NodeId = NodeId(1);

#[derive(Clone, Hash, PartialEq, Eq)]
enum Target {
    Files,
    File(PathBuf),
    Folder(PathBuf),
    Chat(String, String),
    Recents,
    Trash,
    Settings,
    Back,
    Forward,
    Search,
    Find,
    Panel,
    Info,
    History,
    Restore(crate::history_panel::Restore),
    UndoRestore(crate::history_panel::Restore),
    MoreHistory,
    QuestionOption(String, String),
    OpenPicture(String),
    FolderPicture(String, bool),
    FolderSetup(bool),
    QuestionInput(String),
    AnswerQuestion(String),
    Composer,
    Send,
    Stop,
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
    actions: HashMap<NodeId, Target>,
}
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
            actions: HashMap::new(),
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
                if matches!(event, Event::Deactivate) {
                    let mut state = shared.borrow_mut();
                    state.listening = false;
                    state.actions.clear();
                    state.bounds.clear();
                    continue;
                }
                let (target, command) = {
                    let state = shared.borrow();
                    let cmd = match &event {
                        Event::Activate | Event::Deactivate => None,
                        Event::Act(req) => state.actions.get(&req.target_node).cloned(),
                    };
                    (state.target.clone(), cmd)
                };
                if let Some(target) = target {
                    let _ = target.update_in(cx, |view, w, cx| match (event, command) {
                        (Event::Act(req), Some(cmd)) => act(view, cmd, req, w, cx),
                        (Event::Activate, _) => cx.notify(),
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
    pub fn search_input_bounds(&self, cx: &Context<FileManager>) -> Option<gpui::AnyElement> {
        self.control_bounds(|| Target::Find, cx)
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
        let WindowAccessibility {
            adapter,
            actions,
            bounds,
            listening,
            needs_layout,
            ..
        } = &mut *shared;
        let Some(adapter) = adapter else { return };
        publish(adapter, w, || {
            *listening = true;
            *needs_layout = false;
            let tree = build(view, w, cx, actions, bounds);
            bounds.retain(|id, _| actions.contains_key(id));
            tree
        });
    }
}
pub(super) fn publish(adapter: &mut Adapter, w: &Window, update: impl FnOnce() -> TreeUpdate) {
    #[cfg(target_os = "linux")]
    {
        // GPUI's Linux raw-window-handle entry point panics on X11.
        // GPUI already exposes the logical bounds used by its renderer.
        if std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_some() {
            let b = w.bounds();
            let scale = w.scale_factor() as f64;
            let x = f32::from(b.origin.x) as f64 * scale;
            let y = f32::from(b.origin.y) as f64 * scale;
            let rect = accesskit::Rect::new(
                x,
                y,
                x + f32::from(b.size.width) as f64 * scale,
                y + f32::from(b.size.height) as f64 * scale,
            );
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
        node.set_value(input.read(cx).value().to_string());
        if input.read(cx).focus_handle(cx).is_focused(w) {
            self.focus = key
        }
        self.rows.push((key, node));
    }
}
fn build(
    v: &FileManager,
    w: &Window,
    cx: &App,
    actions: &mut HashMap<NodeId, Target>,
    bounds: &HashMap<NodeId, accesskit::Rect>,
) -> TreeUpdate {
    actions.clear();
    let mut t = Contents {
        rows: vec![],
        actions,
        bounds,
        focus: ROOT,
    };
    let mut root = Node::new(Role::Window);
    root.set_label(if v.agent {
        "AmpleFile Agent".to_owned()
    } else {
        format!("{} — AmpleFile", v.place_name())
    });
    if !v.agent {
        let mut nav = Node::new(Role::Navigation);
        nav.set_label("Sidebar");
        t.button(&mut nav, "Recents", Target::Recents);
        t.button(&mut nav, "Trash", Target::Trash);
        for (path, label, _) in &v.standard {
            t.button(&mut nav, label.clone(), Target::Folder(path.clone()));
        }
        for f in &v.folders {
            // The same folder can also be a Standard Folder. Expose each
            // destination once so the platform tree contains unique nodes.
            if !t.actions.contains_key(&id(Target::Folder(f.root.clone()))) {
                t.button(&mut nav, f.name.clone(), Target::Folder(f.root.clone()));
            }
        }
        for c in &v.extras.chats {
            t.button(
                &mut nav,
                c.chat.title.clone(),
                Target::Chat(c.folder.id.clone(), c.chat.id.clone()),
            );
        }
        t.button(&mut nav, "Settings", Target::Settings);
        root.push_child(NodeId(2));
        t.rows.push((NodeId(2), nav));
        if !v.direction.is_empty() {
            t.button(&mut root, "Back", Target::Back)
        }
        if !v.forward.is_empty() {
            t.button(&mut root, "Forward", Target::Forward)
        }
        t.button(&mut root, "Search", Target::Search);
        t.button(
            &mut root,
            if v.panel { "Hide panel" } else { "Show panel" },
            Target::Panel,
        );
        if v.search.open {
            t.input(
                &mut root,
                "Search files",
                Target::Find,
                &v.search.input,
                w,
                cx,
            );
        }
        if !v.search.open {
            let (list_id, mut list) = t.node(
                &mut root,
                Role::ListBox,
                format!("{} items in {}", v.entries.len(), v.place_name()),
                Target::Files,
                &[Action::Focus, Action::ScrollDown, Action::ScrollUp],
            );
            list.set_multiselectable();
            if v.focus.is_focused(w) {
                t.focus = list_id;
            }
            let top = {
                let scroll = v.scroll.0.borrow();
                let row = scroll
                    .deferred_scroll_to_item
                    .as_ref()
                    .map(|s| s.item_index)
                    .unwrap_or_else(|| {
                        scroll.last_item_size.map_or(0, |s| {
                            (-f32::from(scroll.base_handle.offset().y)
                                / f32::from(s.item.height).max(1.))
                            .max(0.) as usize
                        })
                    });
                row.saturating_mul(v.columns(w)).min(v.entries.len())
            };
            let count =
                ((f32::from(w.bounds().size.height) / 24.).ceil() as usize + 2) * v.columns(w);
            let end = top.saturating_add(count).min(v.entries.len());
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
                node.set_description(format!(
                    "{:?}{}",
                    e.kind,
                    e.size_bytes
                        .map(|size| format!(", {}", places::bytes(size)))
                        .unwrap_or_default()
                ));
                if v.focus.is_focused(w) && v.cursor == Some(i) {
                    t.focus = key
                }
                t.rows.push((key, node));
            }
            t.rows.push((list_id, list));
        }
    }
    if v.agent || v.panel {
        if !v.agent {
            t.button(&mut root, "Info", Target::Info);
            t.button(&mut root, "History", Target::History);
        }
        match v.chat.tab {
            chat::PanelTab::Info => {
                if v.extras.setup_offer && !v.agent && v.folder.is_some() {
                    t.button(&mut root, "Set Up for Me", Target::FolderSetup(true));
                    t.button(&mut root, "No Thanks", Target::FolderSetup(false));
                }
                let content = v
                    .cursor
                    .and_then(|i| v.entries.get(i))
                    .map(|e| {
                        format!(
                            "{}{}",
                            e.name,
                            e.size_bytes
                                .map(|n| format!(", {}", places::bytes(n)))
                                .unwrap_or_default()
                        )
                    })
                    .unwrap_or_else(|| v.place_name());
                t.text(&mut root, "inspector", content);
            }
            chat::PanelTab::History => {
                if let Some(undo) = v.chat.history_undo.clone() {
                    t.button(&mut root, "Undo Restore", Target::UndoRestore(undo));
                }
                for (i, s) in v.chat.history.iter().take(v.chat.history_limit).enumerate() {
                    t.text(
                        &mut root,
                        ("history", i),
                        format!("{} · {}", s.title, s.detail),
                    );
                    if let Some(action) = s.restore.clone() {
                        t.button(
                            &mut root,
                            format!("{} {}", s.label, s.title),
                            Target::Restore(action),
                        );
                    }
                }
                if v.chat.history.len() > v.chat.history_limit {
                    t.button(&mut root, "Show More", Target::MoreHistory);
                }
            }
            chat::PanelTab::Chat => {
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
                for m in v
                    .chat
                    .transcript
                    .portable_window()
                    .filter_map(|i| v.chat.messages.get(i))
                {
                    t.text(
                        &mut root,
                        ("message", &m.id),
                        format!("{}: {}", m.role, m.content),
                    );
                    for image in crate::chat_pictures::portable(m).filter_map(|raw| {
                        serde_json::from_value::<amplefile_engine::ChatToolImage>(raw.clone()).ok()
                    }) {
                        if v.chat.pictures.ready(&image.id) && image_ids.insert(image.id.clone()) {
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
        if v.agent || v.folder.is_some() {
            t.input(
                &mut root,
                if v.agent {
                    "Message AmpleFile Agent"
                } else {
                    "Message this Worker"
                },
                Target::Composer,
                &v.chat.input,
                w,
                cx,
            );
            if v.chat.running().is_some() {
                t.button(&mut root, "Stop", Target::Stop)
            } else if !v.chat.input.read(cx).value().is_empty() {
                t.button(&mut root, "Send", Target::Send)
            }
        }
    }
    if let Some(msg) = v.error.as_ref().or(v.operation_notice.as_ref()) {
        let mut status = Node::new(Role::Status);
        status.set_live(accesskit::Live::Polite);
        status.set_label(msg.clone());
        root.push_child(NodeId(3));
        t.rows.push((NodeId(3), status));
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
    match target {
        Target::Files => match req.action {
            Action::Focus => v.focus.focus(w),
            Action::ScrollDown | Action::ScrollUp => {
                let page = ((f32::from(w.bounds().size.height) / 32.).floor() as usize)
                    .saturating_sub(3)
                    .max(1)
                    * v.columns(w);
                let cur = v.cursor.unwrap_or(0);
                let i = if req.action == Action::ScrollDown {
                    cur.saturating_add(page)
                } else {
                    cur.saturating_sub(page)
                };
                v.select(
                    i.min(v.entries.len().saturating_sub(1)),
                    false,
                    false,
                    w,
                    cx,
                );
            }
            _ => (),
        },
        Target::File(path) => {
            if let Some(i) = v.entries.iter().position(|f| f.path == path) {
                v.select(i, false, false, w, cx);
            }
        }
        Target::Folder(path) => v.go(path, w, cx),
        Target::Chat(owner, chat) => {
            if let Some(f) = v.folders.iter().find(|f| f.id == owner).cloned() {
                v.visit_chat(f, chat, w, cx)
            }
        }
        Target::Recents => v.go_recent(w, cx),
        Target::Trash => crate::trash::open(v.state.clone(), cx),
        Target::Settings => crate::settings::open(
            v.state.clone(),
            v.folder.clone(),
            crate::settings::Page::Appearance,
            cx,
        ),
        Target::Back => v.history_back(w, cx),
        Target::Forward => v.history_forward(w, cx),
        Target::Search => v.toggle_search(w, cx),
        Target::Panel => {
            v.panel = !v.panel;
            cx.notify();
        }
        Target::Info => {
            v.chat.tab = chat::PanelTab::Info;
            cx.notify();
        }
        Target::History => v.show_history(cx),
        Target::Restore(action) | Target::UndoRestore(action) => v.restore_history(action, w, cx),
        Target::MoreHistory => {
            v.chat.history_limit += 20;
            cx.notify();
        }
        Target::FolderPicture(id, reveal) => v.folder_picture(id, reveal, w, cx),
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
        Target::Composer | Target::Find => {
            let input = if target == Target::Composer {
                &v.chat.input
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
        Target::Send => v.send(w, cx),
        Target::Stop => v.stop(cx),
    }
}
