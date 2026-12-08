//! Per-window semantic tree for the native file manager. Accessibility actions
//! are dispatched to the same FileManager methods as pointer and key input.
use super::*;
use accesskit::{ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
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
    listening: bool,
    target: Option<WeakEntity<FileManager>>,
    settings: Option<WeakEntity<crate::settings::Settings>>,
    components: super::semantics::ComponentActions,
    pending: Option<TreeUpdate>,
    updates: super::semantics::Updates,
    frame: super::semantics::FrameCache,
    revision: u64,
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
            listening: false,
            target: None,
            settings: None,
            components: Default::default(),
            pending: None,
            updates: Default::default(),
            frame: Default::default(),
            revision: 0,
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
                    state.listening = matches!(event, Event::Activate);
                    state.components.clear();
                }
                if let Event::Act(req) = &event {
                    let action = super::semantics::dispatch(&shared.borrow().components, req);
                    if let Some(action) = action {
                        let _ = cx.update(action);
                        continue;
                    }
                }
                let settings = shared.borrow().settings.clone();
                if let Some(settings) = settings {
                    let _ = settings.update_in(cx, |settings, w, cx| {
                        settings.accessibility_event(event, w, cx)
                    });
                    continue;
                }
                if matches!(event, Event::Deactivate) {
                    shared.borrow_mut().pending = None;
                } else if matches!(event, Event::Activate) {
                    let target = shared.borrow().target.clone();
                    if let Some(target) = target {
                        let _ = target.update_in(cx, |_, w, cx| {
                            cx.notify();
                            w.refresh();
                        });
                    }
                }
            }
        })
        .detach();
        Self(shared)
    }
    pub fn is_listening(&self) -> bool {
        self.0.borrow().listening
    }
    pub(crate) fn file_menu_position(
        &self,
        path: &Path,
        w: &Window,
    ) -> Option<gpui::Point<gpui::Pixels>> {
        let row = self.0.borrow().updates.bounds_of(id(("file-row", path)))?;
        let scale = f64::from(w.scale_factor());
        Some(gpui::point(
            px((row.x0 / scale) as f32),
            px((row.y1 / scale) as f32),
        ))
    }
    pub fn update(&self, view: &FileManager, cx: &Context<FileManager>) {
        let mut shared = self.0.borrow_mut();
        shared.target = Some(cx.weak_entity());
        if shared.settings.is_some() || !shared.listening {
            return;
        }
        let title = if view.agent {
            "AmpleFile Agent".to_owned()
        } else {
            format!("{} — AmpleFile", view.place_name())
        };
        if shared
            .pending
            .as_ref()
            .and_then(|tree| tree.nodes.first())
            .is_some_and(|(_, root)| root.label() == Some(title.as_str()))
        {
            return;
        }
        let mut root = Node::new(Role::Window);
        root.set_label(title);
        let mut tree = TreeInfo::new(ROOT);
        tree.toolkit_name = Some("GPUI".into());
        shared.revision = shared.revision.wrapping_add(1);
        shared.pending = Some(TreeUpdate {
            nodes: vec![(ROOT, root)],
            tree: Some(tree),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        });
    }
}

pub(super) fn file_window(body: impl IntoElement) -> impl IntoElement {
    accessible_window(body, false)
}

pub(super) fn settings_window(body: impl IntoElement) -> impl IntoElement {
    accessible_window(body, true)
}

fn accessible_window(body: impl IntoElement, settings: bool) -> impl IntoElement {
    super::semantics::WindowElement::new(body, move |body, w, cx| {
        let Some(shared) = window_accessibility(w) else {
            body.paint(w, cx);
            return;
        };
        let capture = {
            let state = shared.borrow();
            state.pending.is_some() && state.settings.is_some() == settings
        };
        if !capture {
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
                ..
            } = &mut *shared;
            if let (Some(adapter), Some(base)) = (adapter, pending.as_ref()) {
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
    shared.pending = None;
    shared.components.clear();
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
    pub(super) fn prepare_settings(&self, update: impl FnOnce() -> TreeUpdate) {
        let mut shared = self.0.borrow_mut();
        if shared.listening {
            let tree = update();
            if shared.pending.as_ref() != Some(&tree) {
                shared.revision = shared.revision.wrapping_add(1);
                shared.pending = Some(tree);
            }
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

pub(super) fn id(key: impl Hash) -> NodeId {
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    NodeId(hash.finish() | (1 << 63))
}
