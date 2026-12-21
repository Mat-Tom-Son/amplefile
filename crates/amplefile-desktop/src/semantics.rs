//! AccessKit descriptions attached to the elements they describe. GPUI lays out
//! each element once, and the accessibility tree uses that same hierarchy,
//! geometry and focus. Commands use the same callbacks as pointer input.
use crate::accessibility::{self, Event, ROOT};
use accesskit::{
    Action, ActionData, ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate,
};
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, Element, ElementId, FocusHandle, Focusable,
    GlobalElementId, InspectorElementId, InteractiveElement, IntoElement, LayoutId, ParentElement,
    Pixels, Stateful, StatefulInteractiveElement, StyleRefinement, Styled, Window, WindowId,
};
use gpui_component::input::InputState;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

pub(crate) type ComponentActions = HashMap<NodeId, Callback>;
pub(crate) type Callback = Rc<dyn Fn(&ActionRequest, &mut Window, &mut App)>;
pub(crate) type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Default)]
pub(crate) struct Updates {
    previous: Option<TreeUpdate>,
    window_active: Option<bool>,
    #[cfg(target_os = "linux")]
    window_bounds: Option<accesskit::Rect>,
}

impl Updates {
    pub(crate) fn bounds_of(&self, id: NodeId) -> Option<accesskit::Rect> {
        self.previous
            .as_ref()?
            .nodes
            .iter()
            .find(|(key, _)| *key == id)?
            .1
            .bounds()
    }

    fn window_changed(&self, w: &Window) -> bool {
        #[cfg(target_os = "linux")]
        if self.window_bounds != accessibility::x11_bounds(w) {
            return true;
        }
        self.window_active != Some(w.is_window_active())
    }

    fn changed_tree(&mut self, tree: TreeUpdate) -> Option<TreeUpdate> {
        if self.previous.as_ref() == Some(&tree) {
            return None;
        }
        let delta = if let Some(previous) = &self.previous {
            let previous_nodes: HashMap<_, _> = previous
                .nodes
                .iter()
                .map(|(id, node)| (*id, node))
                .collect();
            let delta = TreeUpdate {
                nodes: tree
                    .nodes
                    .iter()
                    .filter(|(id, node)| previous_nodes.get(id) != Some(&node))
                    .cloned()
                    .collect(),
                tree: (tree.tree != previous.tree)
                    .then(|| tree.tree.clone())
                    .flatten(),
                tree_id: tree.tree_id,
                focus: tree.focus,
            };
            if delta.nodes.is_empty()
                && delta.tree.is_none()
                && previous.focus == delta.focus
                && previous.tree_id == delta.tree_id
            {
                self.previous = Some(tree);
                return None;
            }
            delta
        } else {
            tree.clone()
        };
        self.previous = Some(tree);
        Some(delta)
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn publish_frame(
        &mut self,
        adapter: &mut accessibility::Adapter,
        w: &Window,
        tree: Option<TreeUpdate>,
    ) {
        #[cfg(target_os = "linux")]
        {
            let bounds = accessibility::x11_bounds(w);
            if self.window_bounds != bounds
                && let Some(bounds) = bounds
            {
                adapter.set_root_window_bounds(bounds, bounds);
            }
            self.window_bounds = bounds;
        }
        let active = w.is_window_active();
        if self.window_active != Some(active) {
            self.window_active = Some(active);
            #[cfg(target_os = "linux")]
            adapter.update_window_focus_state(active);
            #[cfg(target_os = "macos")]
            if let Some(events) = adapter.update_view_focus_state(active) {
                events.raise()
            }
        }
        if let Some(delta) = tree.and_then(|tree| self.changed_tree(tree)) {
            #[cfg(target_os = "linux")]
            adapter.update_if_active(|| delta);
            #[cfg(target_os = "macos")]
            if let Some(events) = adapter.update_if_active(|| delta) {
                events.raise()
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Frame {
    nodes: Vec<(NodeId, Node)>,
    actions: HashMap<NodeId, Callback>,
    focus: Option<NodeId>,
    parent: Option<NodeId>,
    children: HashMap<NodeId, Vec<NodeId>>,
    modal: Option<NodeId>,
}

#[derive(Default)]
pub(crate) struct FrameCache {
    previous: Option<FrameDescription>,
}

struct FrameDescription {
    version: u64,
    nodes: Vec<(NodeId, Node)>,
    focus: Option<NodeId>,
    children: HashMap<NodeId, Vec<NodeId>>,
    modal: Option<NodeId>,
}

impl FrameCache {
    pub(crate) fn update(
        &mut self,
        mut frame: Frame,
        base: &TreeUpdate,
        version: u64,
        actions: &mut ComponentActions,
    ) -> Option<TreeUpdate> {
        if self.previous.as_ref().is_some_and(|previous| {
            previous.version == version
                && previous.nodes == frame.nodes
                && previous.focus == frame.focus
                && previous.children == frame.children
                && previous.modal == frame.modal
        }) {
            // Refresh captures even when the published roles and states are unchanged.
            frame.actions.retain(|id, _| actions.contains_key(id));
            *actions = frame.actions;
            return None;
        }
        self.previous = Some(FrameDescription {
            version,
            nodes: frame.nodes.clone(),
            focus: frame.focus,
            children: frame.children.clone(),
            modal: frame.modal,
        });
        Some(frame.merge(base.clone(), actions))
    }
}

thread_local! {
    static FRAMES: RefCell<HashMap<WindowId, Frame>> = RefCell::default();
}

impl Frame {
    pub(crate) fn begin(w: &Window) {
        FRAMES.with(|state| {
            state
                .borrow_mut()
                .insert(w.window_handle().window_id(), Self::default())
        });
    }

    pub(crate) fn end(w: &Window) -> Option<Self> {
        FRAMES.with(|state| state.borrow_mut().remove(&w.window_handle().window_id()))
    }

    pub(crate) fn merge(
        mut self,
        mut update: TreeUpdate,
        actions: &mut HashMap<NodeId, Callback>,
    ) -> TreeUpdate {
        if let Some(modal) = self.modal {
            update.nodes.retain(|(key, _)| *key == ROOT);
            self.children.insert(ROOT, vec![modal]);
            let mut visible = HashSet::from([modal]);
            let mut pending = vec![modal];
            while let Some(key) = pending.pop() {
                for &child in self.children.get(&key).into_iter().flatten() {
                    if visible.insert(child) {
                        pending.push(child);
                    }
                }
            }
            self.nodes.retain(|(key, _)| visible.contains(key));
            self.children
                .retain(|key, _| *key == ROOT || visible.contains(key));
            self.actions.retain(|key, _| visible.contains(key));
            update.focus = self
                .focus
                .filter(|key| visible.contains(key))
                .unwrap_or(modal);
            if let Some((_, root)) = update.nodes.iter_mut().find(|(id, _)| *id == ROOT) {
                root.set_children(Vec::new());
            }
        } else if let Some(focus) = self.focus {
            update.focus = focus;
        }
        for (key, node) in &mut self.nodes {
            if let Some(children) = self.children.remove(key) {
                node.set_children(children);
            }
        }
        for (key, node) in &mut update.nodes {
            if let Some(children) = self.children.remove(key) {
                for child in children {
                    node.push_child(child);
                }
            }
        }
        update.nodes.extend(self.nodes);
        let reachable = retain_rooted_tree(&mut update.nodes, &mut self.actions);
        update.nodes.retain_mut(|(id, node)| {
            if !reachable.contains_key(id) {
                #[cfg(debug_assertions)]
                eprintln!("Accessibility frame drops detached node {id:?}");
                return false;
            }
            let retained = |ids: &[NodeId]| {
                ids.iter()
                    .copied()
                    .filter(|id| reachable.contains_key(id))
                    .collect::<Vec<_>>()
            };
            if node
                .active_descendant()
                .is_some_and(|id| !reachable.contains_key(&id))
            {
                node.clear_active_descendant();
            }
            if node.controls().iter().any(|id| !reachable.contains_key(id)) {
                node.set_controls(retained(node.controls()));
            }
            true
        });
        if !reachable.contains_key(&update.focus) {
            update.focus = ROOT;
        }
        self.actions.retain(|id, _| reachable.contains_key(id));
        *actions = self.actions;
        update
    }
}

/// A child can outlive its painted parent for one frame. AccessKit requires a
/// single rooted tree, so preserve the first reachable attachment in tree order.
fn retain_rooted_tree(
    nodes: &mut Vec<(NodeId, Node)>,
    actions: &mut ComponentActions,
) -> HashMap<NodeId, NodeId> {
    use std::collections::hash_map::Entry;

    let mut positions = HashMap::with_capacity(nodes.len());
    nodes.retain(|(id, _)| {
        let position = positions.len();
        match positions.entry(*id) {
            Entry::Vacant(entry) => {
                entry.insert(position);
                true
            }
            Entry::Occupied(_) => {
                #[cfg(debug_assertions)]
                eprintln!("Accessibility frame repeats node {id:?}; keeping its first description");
                // The recorded callback may belong to the discarded description.
                actions.remove(id);
                false
            }
        }
    });
    if let Entry::Vacant(entry) = positions.entry(ROOT) {
        #[cfg(debug_assertions)]
        eprintln!("Accessibility frame has no window root");
        entry.insert(nodes.len());
        nodes.push((ROOT, Node::new(Role::Window)));
    }

    let mut parents = HashMap::with_capacity(positions.len());
    parents.insert(ROOT, ROOT);
    let mut pending = VecDeque::from([ROOT]);
    while let Some(parent) = pending.pop_front() {
        let node = &mut nodes[positions[&parent]].1;
        let mut retained: Option<Vec<NodeId>> = None;
        for (i, &child) in node.children().iter().enumerate() {
            let keep = if !positions.contains_key(&child) {
                #[cfg(debug_assertions)]
                eprintln!("Accessibility node {parent:?} references absent child {child:?}");
                false
            } else {
                match parents.entry(child) {
                    Entry::Vacant(entry) => {
                        entry.insert(parent);
                        pending.push_back(child);
                        true
                    }
                    Entry::Occupied(_first) => {
                        #[cfg(debug_assertions)]
                        eprintln!(
                            "Accessibility child {child:?} repeated under {parent:?}; keeping parent {:?}",
                            _first.get()
                        );
                        false
                    }
                }
            };
            if keep {
                if let Some(children) = &mut retained {
                    children.push(child);
                }
            } else if retained.is_none() {
                retained = Some(node.children()[..i].to_vec());
            }
        }
        if let Some(children) = retained {
            node.set_children(children);
        }
    }
    parents
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_text_exposes_its_value_without_a_shadowing_label() {
        let element = text("size", "Size, 337 B", gpui::div());
        let node = element.description.node;
        assert_eq!(node.role(), Role::Label);
        assert_eq!(node.label(), None);
        assert_eq!(node.value(), Some("Size, 337 B"));
    }

    #[test]
    fn focus_reveals_either_edge_and_keeps_the_start_of_an_oversized_choice() {
        use gpui::{point, size};
        let frame = |y: f32, h: f32| {
            Bounds::new(
                point(Pixels::ZERO, Pixels::from(y)),
                size(Pixels::from(200.), Pixels::from(h)),
            )
        };
        let view = frame(100., 150.);
        assert_eq!(reveal_delta(view, frame(101., 90.)), Pixels::ZERO);
        assert_eq!(reveal_delta(view, frame(98., 95.)), Pixels::from(2.));
        assert_eq!(reveal_delta(view, frame(200., 90.)), Pixels::from(-40.));
        assert_eq!(reveal_delta(view, frame(301., 230.)), Pixels::from(-201.));
    }

    #[test]
    fn a_new_chat_at_either_edge_reveals_once_without_following_background_changes() {
        use gpui::{point, size};
        let frame = |y: f32, h: f32| {
            Bounds::new(
                point(Pixels::ZERO, Pixels::from(y)),
                size(Pixels::from(160.), Pixels::from(h)),
            )
        };
        let view = frame(100., 150.);
        let idle = RowState::default();
        let chat = RowState {
            selected: true,
            viewport_height: view.size.height,
            ..RowState::default()
        };
        let before_updates = RowState {
            viewport_height: view.size.height + Pixels::from(28.),
            ..chat
        };
        let keyboard = RowState {
            focused: true,
            ..chat
        };
        for edge in [frame(72., 40.), frame(216., 40.)] {
            assert!(chat.entered(&idle, view, edge));
            assert!(chat.entered(&before_updates, view, edge));
            assert!(!chat.entered(&chat, view, edge));
        }
        for hidden in [frame(60., 40.), frame(250., 40.)] {
            assert!(!chat.entered(&idle, view, hidden));
            assert!(!chat.entered(&before_updates, view, hidden));
            assert!(keyboard.entered(&chat, view, hidden));
            assert!(!chat.entered(&keyboard, view, hidden));
        }
    }

    #[test]
    fn stable_paint_reuses_the_accessible_tree_and_scroll_publishes_new_rows() {
        const FIRST: NodeId = NodeId(70);
        const NEXT: NodeId = NodeId(71);
        let base = TreeUpdate {
            nodes: vec![(ROOT, Node::new(Role::Window))],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        };
        let frame = |row, name| {
            let mut node = Node::new(Role::Row);
            node.set_label(name);
            Frame {
                nodes: vec![(row, node)],
                children: HashMap::from([(ROOT, vec![row])]),
                ..Frame::default()
            }
        };
        let mut actions = ComponentActions::default();
        let mut cache = FrameCache::default();
        assert!(
            cache
                .update(frame(FIRST, "Visible row"), &base, 1, &mut actions)
                .is_some()
        );
        for _ in 0..120 {
            assert!(
                cache
                    .update(frame(FIRST, "Visible row"), &base, 1, &mut actions)
                    .is_none()
            );
        }
        let scrolled = cache
            .update(frame(NEXT, "New visible row"), &base, 1, &mut actions)
            .expect("Scrolling a new row into view changes the semantic tree");
        assert_eq!(scrolled.nodes[0].1.children(), &[NEXT]);
        assert_eq!(scrolled.nodes[1].1.label(), Some("New visible row"));
        assert!(
            cache
                .update(frame(NEXT, "New visible row"), &base, 1, &mut actions)
                .is_none()
        );
    }

    #[test]
    fn merge_publishes_one_file_row_even_if_the_frame_records_it_twice() {
        const LIST: NodeId = NodeId(60);
        const NOTE: NodeId = NodeId(61);
        const DETAILS: NodeId = NodeId(62);
        const MISSING: NodeId = NodeId(63);
        let mut note = Node::new(Role::ListBoxOption);
        note.set_label("Parity note.txt");
        let frame = Frame {
            nodes: vec![
                (LIST, Node::new(Role::ListBox)),
                (NOTE, note.clone()),
                (NOTE, note),
                (DETAILS, Node::new(Role::Group)),
            ],
            children: HashMap::from([
                (ROOT, vec![LIST, DETAILS]),
                (LIST, vec![NOTE, NOTE, MISSING]),
                (DETAILS, vec![NOTE, ROOT]),
            ]),
            focus: Some(NOTE),
            ..Frame::default()
        };
        let base = TreeUpdate {
            nodes: vec![(ROOT, Node::new(Role::Window))],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        };
        let merged = frame.merge(base, &mut HashMap::new());
        let edges: Vec<_> = merged
            .nodes
            .iter()
            .map(|(id, node)| (*id, node.children()))
            .collect();
        assert_eq!(
            edges,
            [
                (ROOT, [LIST, DETAILS].as_slice()),
                (LIST, [NOTE].as_slice()),
                (NOTE, [].as_slice()),
                (DETAILS, [].as_slice()),
            ],
        );
        assert_eq!(merged.focus, NOTE);
    }

    #[test]
    fn merge_drops_orphan_subtrees_and_their_references() {
        const MISSING: NodeId = NodeId(80);
        const ORPHAN: NodeId = NodeId(81);
        const CHILD: NodeId = NodeId(82);
        const TRIGGER: NodeId = NodeId(83);
        let mut trigger = Node::new(Role::Button);
        trigger.set_controls(vec![ORPHAN]);
        trigger.set_active_descendant(CHILD);
        let mut frame = Frame::default();
        frame.nodes.extend([
            (TRIGGER, trigger),
            (ORPHAN, Node::new(Role::Group)),
            (CHILD, Node::new(Role::Button)),
        ]);
        frame.children.extend([
            (ROOT, vec![TRIGGER]),
            (MISSING, vec![ORPHAN]),
            (ORPHAN, vec![CHILD]),
        ]);
        frame.focus = Some(CHILD);
        for node in [TRIGGER, CHILD] {
            frame.actions.insert(node, Rc::new(|_, _, _| {}));
        }
        let base = TreeUpdate {
            nodes: vec![(ROOT, Node::new(Role::Window))],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        };
        let mut actions = HashMap::new();
        let merged = frame.merge(base, &mut actions);
        let [(ROOT, root), (TRIGGER, trigger)] = merged.nodes.as_slice() else {
            panic!("expected only the root and its trigger");
        };
        assert_eq!(root.children(), [TRIGGER]);
        assert!(trigger.controls().is_empty());
        assert_eq!(trigger.active_descendant(), None);
        assert_eq!(merged.focus, ROOT);
        assert!(actions.contains_key(&TRIGGER));
        assert!(!actions.contains_key(&CHILD));
    }

    #[test]
    fn unchanged_paints_refresh_callbacks_without_rebuilding_or_publishing() {
        const ITEM: NodeId = NodeId(30);
        let base = TreeUpdate {
            nodes: vec![(ROOT, Node::new(Role::Window))],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        };
        let frame = |label: &'static str, focused: bool| {
            let mut frame = Frame::default();
            let mut node = Node::new(Role::Button);
            node.set_label(label);
            frame.nodes.push((ITEM, node));
            frame.children.insert(ROOT, vec![ITEM]);
            frame.focus = focused.then_some(ITEM);
            frame.actions.insert(
                ITEM,
                Rc::new(move |_, _, _| {
                    let _ = label;
                }),
            );
            frame
        };
        let mut actions = HashMap::new();
        let mut cache = FrameCache::default();
        let mut updates = Updates::default();
        let initial = cache
            .update(frame("Open", false), &base, 1, &mut actions)
            .unwrap();
        assert_eq!(updates.changed_tree(initial).unwrap().nodes.len(), 2);
        let original = actions[&ITEM].clone();
        assert!(
            cache
                .update(frame("Open", false), &base, 1, &mut actions)
                .is_none()
        );
        assert!(!Rc::ptr_eq(&actions[&ITEM], &original));

        let changed = cache
            .update(frame("Open", true), &base, 1, &mut actions)
            .unwrap();
        let delta = updates.changed_tree(changed).unwrap();
        assert_eq!(delta.focus, ITEM);
        assert!(delta.nodes.is_empty());

        let changed = cache
            .update(frame("Save", true), &base, 1, &mut actions)
            .unwrap();
        let delta = updates.changed_tree(changed).unwrap();
        assert_eq!(delta.nodes.len(), 1);
        assert_eq!(delta.nodes[0].1.label(), Some("Save"));
        assert!(delta.tree.is_none());
    }

    #[test]
    fn merge_keeps_only_the_front_modal_tree_and_actions() {
        const BACKGROUND: NodeId = NodeId(20);
        const BASE_CONTROL: NodeId = NodeId(21);
        const MODAL: NodeId = NodeId(22);
        const INNER: NodeId = NodeId(23);
        const CONFIRM: NodeId = NodeId(24);

        for (base_control, top, focused, expected) in [
            (false, None, BACKGROUND, vec![BACKGROUND]),
            (true, None, BACKGROUND, vec![BASE_CONTROL, BACKGROUND]),
            (false, Some(MODAL), MODAL, vec![MODAL, BACKGROUND]),
            (true, Some(INNER), CONFIRM, vec![INNER, CONFIRM]),
            (false, Some(INNER), CONFIRM, vec![INNER, CONFIRM]),
        ] {
            let mut root = Node::new(Role::Window);
            let mut projected = vec![];
            if base_control {
                let control = Node::new(Role::Button);
                root.push_child(BASE_CONTROL);
                projected.push((BASE_CONTROL, control));
            }
            projected.push((ROOT, root));
            let update = TreeUpdate {
                nodes: projected,
                focus: if base_control { BASE_CONTROL } else { ROOT },
                tree: Some(TreeInfo::new(ROOT)),
                tree_id: TreeId::ROOT,
            };
            let mut frame = Frame {
                modal: top,
                ..Frame::default()
            };
            if top.is_some() {
                frame.nodes.push((MODAL, Node::new(Role::Dialog)));
                frame.children.insert(ROOT, vec![MODAL]);
                let mut children = vec![BACKGROUND];
                if top == Some(INNER) {
                    children.push(INNER);
                    frame.nodes.push((INNER, Node::new(Role::Dialog)));
                    frame.nodes.push((CONFIRM, Node::new(Role::Button)));
                    frame.children.insert(INNER, vec![CONFIRM]);
                    frame.actions.insert(CONFIRM, Rc::new(|_, _, _| {}));
                }
                frame.children.insert(MODAL, children);
            } else {
                frame.children.insert(ROOT, vec![BACKGROUND]);
            }
            frame.nodes.push((BACKGROUND, Node::new(Role::Button)));
            frame.actions.insert(BACKGROUND, Rc::new(|_, _, _| {}));
            frame.focus = Some(if top == Some(INNER) {
                CONFIRM
            } else {
                BACKGROUND
            });
            if top == Some(MODAL) {
                // A late-painted control outside the modal must not steal focus.
                frame.nodes.push((NodeId(25), Node::new(Role::Button)));
                frame.focus = Some(NodeId(25));
            }
            let mut actions = frame.actions.clone();
            let merged = frame.merge(update, &mut actions);
            let root = merged.nodes.iter().find(|(id, _)| *id == ROOT).unwrap();
            let direct = if top.is_some() {
                &expected[..1]
            } else {
                &expected
            };
            assert_eq!(root.1.children(), direct, "{base_control} {top:?}");
            assert_eq!(merged.focus, focused, "{base_control} {top:?}");
            assert_eq!(merged.nodes.len(), 1 + expected.len());
            for id in [BACKGROUND, CONFIRM] {
                assert_eq!(actions.contains_key(&id), expected.contains(&id));
            }
        }
    }
}

pub(crate) fn dispatch(
    actions: &HashMap<NodeId, Callback>,
    req: &ActionRequest,
) -> Option<impl FnOnce(&mut Window, &mut App) + use<>> {
    let callback = actions.get(&req.target_node)?.clone();
    let request = req.clone();
    Some(move |w: &mut Window, cx: &mut App| callback(&request, w, cx))
}

/// A portal window is independent of the file window and its tabs.
pub(crate) struct Surface {
    adapter: RefCell<Option<accessibility::Adapter>>,
    listening: std::cell::Cell<bool>,
    actions: RefCell<HashMap<NodeId, Callback>>,
    updates: RefCell<Updates>,
    frame: RefCell<FrameCache>,
    base: TreeUpdate,
    revision: std::cell::Cell<u64>,
    captured: RefCell<Option<SurfaceState>>,
}

#[derive(PartialEq)]
struct SurfaceState {
    revision: u64,
    focus: Option<FocusHandle>,
    scale: f32,
    text_size: f32,
    viewport: gpui::Size<Pixels>,
    layout: SurfaceLayout,
}

#[derive(PartialEq)]
pub(crate) struct SurfaceLayout {
    pub(crate) dropdown_revision: u64,
    pub(crate) sidebar_scroll: gpui::Point<Pixels>,
    pub(crate) listing_scroll: gpui::Point<Pixels>,
}

pub(crate) struct SurfacePaint(Option<SurfaceState>);

impl SurfacePaint {
    pub(crate) fn collects_nodes(&self) -> bool {
        self.0.is_some()
    }
}

impl Surface {
    pub(crate) fn new<V: 'static>(title: String, w: &Window, cx: &mut Context<V>) -> Rc<Self> {
        let (adapter, events) = accessibility::platform(w);
        let mut root = Node::new(Role::Window);
        root.set_label(title);
        let value = Rc::new(Self {
            adapter: RefCell::new(adapter),
            listening: Default::default(),
            actions: RefCell::default(),
            updates: RefCell::default(),
            frame: RefCell::default(),
            base: TreeUpdate {
                nodes: vec![(ROOT, root)],
                tree: Some(TreeInfo::new(ROOT)),
                tree_id: TreeId::ROOT,
                focus: ROOT,
            },
            revision: Default::default(),
            captured: Default::default(),
        });
        let state = Rc::downgrade(&value);
        cx.spawn_in(w, async move |view, cx| {
            while let Ok(event) = events.recv().await {
                let Some(state) = state.upgrade() else { break };
                match event {
                    Event::Activate => {
                        // Activation can arrive while GPUI is still registering
                        // the new window. Its first paint reads this flag.
                        state.listening.set(true);
                        state.updates.borrow_mut().reset();
                        *state.frame.borrow_mut() = FrameCache::default();
                        state.captured.borrow_mut().take();
                        let _ = view.update_in(cx, |_, w, cx| {
                            cx.notify();
                            w.refresh();
                        });
                    }
                    Event::Deactivate => {
                        state.listening.set(false);
                        state.actions.borrow_mut().clear();
                        state.updates.borrow_mut().reset();
                    }
                    Event::Act(req) => {
                        let action = dispatch(&state.actions.borrow(), &req);
                        if let Some(action) = action {
                            let _ = cx.update(action);
                        }
                    }
                }
            }
        })
        .detach();
        value
    }

    pub(crate) fn invalidate(&self) {
        self.revision.set(self.revision.get().wrapping_add(1));
    }

    pub(crate) fn paint_plan(&self, w: &Window, cx: &App, layout: SurfaceLayout) -> SurfacePaint {
        if !self.listening.get() {
            return SurfacePaint(None);
        }
        let state = SurfaceState {
            revision: self.revision.get(),
            focus: w.focused(cx),
            scale: w.scale_factor(),
            text_size: crate::appearance::text_size(),
            viewport: w.viewport_size(),
            layout,
        };
        let changed = self.captured.borrow().as_ref() != Some(&state);
        SurfacePaint(changed.then_some(state))
    }

    pub(crate) fn wrap(
        self: &Rc<Self>,
        body: impl IntoElement,
        plan: SurfacePaint,
    ) -> impl IntoElement {
        let this = self.clone();
        let plan = RefCell::new(plan.0);
        WindowElement::new(body, move |body, w, cx| {
            if !this.listening.get() {
                body.paint(w, cx);
                return;
            }
            let snapshot = plan.borrow_mut().take();
            let capture = snapshot.is_some();
            if let Some(snapshot) = snapshot {
                *this.captured.borrow_mut() = Some(snapshot);
                Frame::begin(w);
            }
            body.paint(w, cx);
            if !capture && !this.updates.borrow().window_changed(w) {
                return;
            }
            let this = this.clone();
            w.defer(cx, move |w, _| {
                if let Some(adapter) = this.adapter.borrow_mut().as_mut() {
                    let tree = if capture {
                        Frame::end(w).and_then(|frame| {
                            this.frame.borrow_mut().update(
                                frame,
                                &this.base,
                                0,
                                &mut this.actions.borrow_mut(),
                            )
                        })
                    } else {
                        None
                    };
                    this.updates.borrow_mut().publish_frame(adapter, w, tree);
                }
            });
        })
    }
}

/// The viewport that owns a keyboard-reachable control. GPUI lists can
/// reposition during layout. A regular scroll container needs its handle.
#[derive(Clone)]
pub(crate) enum FocusScroll {
    List,
    Pane(gpui::ScrollHandle),
}

fn reveal_delta(view: Bounds<Pixels>, target: Bounds<Pixels>) -> Pixels {
    if target.top() < view.top() || target.size.height > view.size.height {
        view.top() - target.top()
    } else {
        (view.bottom() - target.bottom()).min(Pixels::ZERO)
    }
}

impl FocusScroll {
    pub(crate) fn reveal(&self, bounds: Bounds<Pixels>, w: &mut Window) {
        let room = match self {
            Self::Pane(scroll) => scroll.bounds().size.height,
            Self::List => w.content_mask().bounds.size.height,
        };
        // When the whole form just fits, yield padding before clipping
        // the final control. Longer forms still start at their prompt.
        let mut margin = amplefile_desktop::ui::tokens::SPACE_12;
        if room >= bounds.size.height {
            margin = margin.min((room - bounds.size.height) / 2.);
        }
        let target = bounds.dilate(margin);
        match self {
            Self::List => {
                let mut target = target;
                // An oversized item must reveal its start even when the list is
                // approaching it from above.
                target.size.height = target.size.height.min(room);
                w.request_autoscroll(target);
            }
            Self::Pane(scroll) => {
                let mut offset = scroll.offset();
                let next = (offset.y + reveal_delta(scroll.bounds(), target))
                    .clamp(-scroll.max_offset().height, Pixels::ZERO);
                if next != offset.y {
                    offset.y = next;
                    scroll.set_offset(offset);
                    w.request_animation_frame();
                }
            }
        }
    }
}

struct Reveal {
    scroll: FocusScroll,
    below: Pixels,
    selected: bool,
}

#[derive(Default)]
struct RowState {
    focused: bool,
    selected: bool,
    viewport_height: Pixels,
}

impl RowState {
    fn entered(&self, old: &Self, view: Bounds<Pixels>, row: Bounds<Pixels>) -> bool {
        // Keyboard focus can travel to a hidden row. A new selection only
        // finishes revealing a row that's already in view. Check again if
        // the viewport shrinks (e.g. Updates appears after the row). Never
        // follow a background reply or undo a manual scroll.
        (self.focused && !old.focused)
            || (self.selected
                && (!old.selected || self.viewport_height < old.viewport_height)
                && view.intersects(&row))
    }
}

pub(crate) struct Description {
    id: ElementId,
    node_id: Option<NodeId>,
    node: Node,
    focus: Option<FocusHandle>,
    scroll: Option<Reveal>,
    callback: Option<Callback>,
    modal: bool,
    parent: Option<NodeId>,
    overlay: bool,
    geometry: Option<Rc<dyn Fn() -> Option<Bounds<Pixels>>>>,
}

impl Description {
    pub(crate) fn new(id: impl Into<ElementId>, role: Role, label: impl Into<String>) -> Self {
        let mut node = Node::new(role);
        node.set_label(label);
        Self::from_node(id, node)
    }

    fn from_node(id: impl Into<ElementId>, node: Node) -> Self {
        Self {
            id: id.into(),
            node_id: None,
            node,
            focus: None,
            scroll: None,
            callback: None,
            modal: false,
            parent: None,
            overlay: false,
            geometry: None,
        }
    }

    pub(crate) fn identified_by(mut self, id: NodeId) -> Self {
        self.node_id = Some(id);
        self
    }

    pub(crate) fn properties(mut self, configure: impl FnOnce(&mut Node)) -> Self {
        configure(&mut self.node);
        self
    }

    pub(crate) fn focused_with(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    pub(crate) fn reveal_in(self, scroll: &FocusScroll) -> Self {
        self.reveal_with_detail(scroll, Pixels::ZERO)
    }

    /// Keep the supporting line visible with its action without extending
    /// the control's click target or its accessibility frame.
    pub(crate) fn reveal_with_detail(mut self, scroll: &FocusScroll, below: Pixels) -> Self {
        self.scroll = Some(Reveal {
            scroll: scroll.clone(),
            below,
            selected: false,
        });
        self
    }

    pub(crate) fn selectable_in(mut self, handle: &gpui::ScrollHandle, selected: bool) -> Self {
        self.node.set_selected(selected);
        self.scroll = Some(Reveal {
            scroll: FocusScroll::Pane(handle.clone()),
            below: Pixels::ZERO,
            selected,
        });
        self
    }

    pub(crate) fn modal(mut self) -> Self {
        self.modal = true;
        self.node.set_modal();
        self
    }

    pub(crate) fn click(mut self, click: Click) -> Self {
        if !self.node.is_disabled() {
            self.node.add_action(Action::Click);
            self.callback = Some(Rc::new(move |req, w, cx| {
                if req.action == Action::Click {
                    click(&ClickEvent::default(), w, cx);
                }
            }));
        }
        self
    }

    pub(crate) fn actions(mut self, actions: &[Action], handle: Callback) -> Self {
        for &action in actions {
            self.node.add_action(action);
        }
        self.callback = Some(handle);
        self
    }

    pub(crate) fn geometry(
        mut self,
        bounds: impl Fn() -> Option<Bounds<Pixels>> + 'static,
    ) -> Self {
        self.geometry = Some(Rc::new(bounds));
        self
    }

    pub(crate) fn with_parent(mut self, parent: NodeId) -> Self {
        self.parent = Some(parent);
        self
    }

    pub(crate) fn overlay(mut self) -> Self {
        self.overlay = true;
        self
    }

    pub(crate) fn press(
        self,
        element: impl IntoElement<Element = Stateful<Div>>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Press {
        Press {
            description: self,
            element: element.into_element(),
            handler: Rc::new(handler),
            inset_focus: false,
        }
    }

    pub(crate) fn wrap(self, element: impl IntoElement) -> SemanticElement {
        SemanticElement {
            description: self,
            element: element.into_any_element(),
        }
    }
}

#[derive(IntoElement)]
pub(crate) struct Press {
    description: Description,
    element: Stateful<Div>,
    handler: Click,
    inset_focus: bool,
}

impl Press {
    pub(crate) fn inset_focus(mut self) -> Self {
        self.inset_focus = true;
        self
    }
}

impl Styled for Press {
    fn style(&mut self) -> &mut StyleRefinement {
        self.element.style()
    }
}

impl ParentElement for Press {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.element.extend(elements);
    }
}

impl gpui::RenderOnce for Press {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = self.description.focus.clone().unwrap_or_else(|| {
            w.use_keyed_state(self.description.id.clone(), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone()
        });
        let handler = self.handler.clone();
        self.description
            .focused_with(focus.clone())
            .click(self.handler)
            .wrap(
                self.element
                    .track_focus(&focus)
                    .focus(move |style| {
                        let accent =
                            crate::appearance::rgb(crate::appearance::theme::Color::AccentText);
                        if self.inset_focus {
                            style.inset_outline(amplefile_desktop::ui::tokens::BORDER, accent)
                        } else {
                            style.border_1().border_color(accent)
                        }
                    })
                    .on_click(move |e, w, cx| handler(e, w, cx)),
            )
    }
}

pub(crate) fn text(
    id: impl Into<ElementId>,
    value: impl Into<String>,
    element: impl IntoElement,
) -> SemanticElement {
    // Static text lives in the value. An explicit empty label takes
    // precedence over that value in the macOS accessibility adapter.
    let mut node = Node::new(Role::Label);
    node.set_value(value.into());
    Description::from_node(id, node).wrap(element)
}

pub(crate) fn input(
    id: impl Into<ElementId>,
    label: impl Into<String>,
    state: &gpui::Entity<InputState>,
    cx: &App,
    element: impl IntoElement,
) -> SemanticElement {
    let mut desc =
        Description::new(id, Role::TextInput, label).focused_with(state.read(cx).focus_handle(cx));
    desc.node.add_action(Action::SetValue);
    let weak = state.downgrade();
    desc.callback = Some(Rc::new(move |req, w, cx| {
        if req.action == Action::SetValue
            && let Some(state) = weak.upgrade()
        {
            let value = match &req.data {
                Some(ActionData::Value(value)) => value.to_string(),
                Some(ActionData::NumericValue(value)) => value.to_string(),
                _ => return,
            };
            state.update(cx, |input, cx| input.set_value(value, w, cx));
        }
    }));
    desc.wrap(element)
        .with_text(state.read(cx).value().to_string())
}

pub(crate) struct SemanticElement {
    description: Description,
    element: AnyElement,
}
impl SemanticElement {
    pub(crate) fn reveal_in(mut self, scroll: &FocusScroll) -> Self {
        self.description = self.description.reveal_in(scroll);
        self
    }

    pub(crate) fn properties(mut self, configure: impl FnOnce(&mut Node)) -> Self {
        configure(&mut self.description.node);
        self
    }

    fn with_text(self, text: String) -> Self {
        let mut this = self;
        this.description.node.set_value(text);
        this
    }
}

impl IntoElement for SemanticElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for SemanticElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.description.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.element.request_layout(w, cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.element.prepaint(w, cx);
        // One reveal on entry. Keeping a control focused must never fight
        // a deliberate scroll back up to the question.
        if let (Some(id), Some(focus), Some(reveal)) =
            (id, &self.description.focus, &self.description.scroll)
        {
            let view = match &reveal.scroll {
                FocusScroll::Pane(handle) => handle.bounds(),
                FocusScroll::List => w.content_mask().bounds,
            };
            let state = RowState {
                focused: focus.is_focused(w),
                selected: reveal.selected,
                viewport_height: view.size.height,
            };
            let entered = w.with_element_state(id, |old: Option<RowState>, _| {
                (state.entered(&old.unwrap_or_default(), view, bounds), state)
            });
            if entered {
                let mut row = bounds;
                row.size.height += reveal.below;
                reveal.scroll.reveal(row, w);
            }
        }
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let window = w.window_handle().window_id();
        let parent = FRAMES.with(|state| {
            let mut state = state.borrow_mut();
            let frame = state.get_mut(&window)?;
            let desc = &self.description;
            let key = desc
                .node_id
                .unwrap_or_else(|| accessibility::id(("component", id)));
            let parent = frame.parent.replace(key);
            let owner = if desc.overlay {
                frame.modal
            } else {
                desc.parent.or(parent)
            };
            frame
                .children
                .entry(owner.unwrap_or(ROOT))
                .or_default()
                .push(key);
            if desc.modal {
                frame.modal = Some(key);
                frame.focus = None;
            }
            let mut node = desc.node.clone();
            let bounds = desc
                .geometry
                .as_ref()
                .and_then(|read| read())
                .unwrap_or(bounds);
            let scale = f64::from(w.scale_factor());
            let to_screen = |p: Pixels| f64::from(f32::from(p)) * scale;
            node.set_bounds(accesskit::Rect::new(
                to_screen(bounds.left()),
                to_screen(bounds.top()),
                to_screen(bounds.right()),
                to_screen(bounds.bottom()),
            ));
            if let Some(focus) = &desc.focus {
                if focus.is_focused(w) {
                    frame.focus = Some(key);
                }
                if !node.is_disabled() {
                    node.add_action(Action::Focus);
                }
            }
            if desc.focus.is_some() || desc.callback.is_some() {
                let focus = desc.focus.clone();
                let callback = desc.callback.clone();
                frame.actions.insert(
                    key,
                    Rc::new(move |req: &ActionRequest, w, cx| {
                        if req.action == Action::Focus
                            && let Some(focus) = &focus
                        {
                            focus.focus(w);
                            w.refresh();
                        } else if let Some(callback) = &callback {
                            callback(req, w, cx);
                        }
                    }),
                );
            }
            if matches!(
                node.role(),
                Role::TextInput
                    | Role::SearchInput
                    | Role::MultilineTextInput
                    | Role::EditableComboBox
                    | Role::SpinButton
            ) && let Some(value) = node.value()
            {
                let text_id = accessibility::id(("component-input-text", key));
                let mut text = Node::new(Role::TextRun);
                text.set_character_lengths(
                    value
                        .chars()
                        .map(|c| c.len_utf8() as u8)
                        .collect::<Vec<_>>(),
                );
                text.set_value(value.to_owned());
                frame.children.entry(key).or_default().push(text_id);
                frame.nodes.push((text_id, text));
            }
            frame.nodes.push((key, node));
            Some(parent)
        });
        self.element.paint(w, cx);
        if let Some(parent) = parent {
            FRAMES.with(|state| {
                if let Some(frame) = state.borrow_mut().get_mut(&window) {
                    frame.parent = parent;
                }
            });
        }
    }
}

type Paint = dyn Fn(&mut AnyElement, &mut Window, &mut App);

pub(crate) struct WindowElement {
    element: AnyElement,
    paint: Box<Paint>,
}

impl WindowElement {
    pub(crate) fn new(
        element: impl IntoElement,
        paint: impl Fn(&mut AnyElement, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            element: element.into_any_element(),
            paint: Box::new(paint),
        }
    }
}

impl IntoElement for WindowElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for WindowElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.element.request_layout(w, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.element.prepaint(w, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        (self.paint)(&mut self.element, w, cx);
    }
}
