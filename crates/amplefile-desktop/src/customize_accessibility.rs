//! Screen-reader controls for the Connected Folder pinned to this window.
use super::*;
use crate::accessibility::{self as platform, Event};
use accesskit::{Action, ActionData, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use std::cell::RefCell;

#[derive(Clone, Copy, Hash)]
enum Control {
    Index,
    Pictures,
    RetryIndex,
    Color(usize),
    Import,
    Reset,
    Undo,
    Input(usize),
    SaveRole,
    SaveInstructions,
}

pub(super) struct Tree {
    adapter: RefCell<Option<platform::Adapter>>,
}

impl Tree {
    pub(super) fn new(w: &Window, cx: &mut Context<Customize>) -> Self {
        let (adapter, events) = platform::platform(w);
        cx.spawn_in(w, async move |view, cx| {
            while let Ok(event) = events.recv().await {
                if view
                    .update_in(cx, |s, w, cx| match event {
                        Event::Activate => cx.notify(),
                        Event::Deactivate => (),
                        Event::Act(request) => {
                            let control = controls(s).into_iter().find_map(|(c, _, _)| {
                                (platform::id(c) == request.target_node).then_some(c)
                            });
                            match control {
                                Some(Control::Input(i)) => {
                                    s.inputs[i].update(cx, |input, cx| {
                                        if let (Action::SetValue, Some(ActionData::Value(value))) =
                                            (request.action, request.data)
                                        {
                                            input.set_value(String::from(value), w, cx);
                                        }
                                        input.focus(w, cx);
                                    });
                                }
                                Some(c) if request.action == Action::Click => match c {
                                    Control::Index => s.toggle_search(false, cx),
                                    Control::Pictures => s.toggle_search(true, cx),
                                    Control::RetryIndex => s.read_search(cx),
                                    Control::Color(i) => s.set_color(COLORS[i].1, cx),
                                    Control::Import => s.import(w, cx),
                                    Control::Reset => s.change_appearance(AppearanceAct::Reset, cx),
                                    Control::Undo => s.change_appearance(AppearanceAct::Undo, cx),
                                    Control::SaveRole => s.save(true, cx),
                                    Control::SaveInstructions => s.save(false, cx),
                                    Control::Input(_) => (),
                                },
                                _ => (),
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            adapter: RefCell::new(adapter),
        }
    }

    pub(super) fn update(&self, s: &Customize, w: &Window, cx: &App) {
        if let Some(adapter) = self.adapter.borrow_mut().as_mut() {
            platform::publish(adapter, w, || {
                let root = NodeId(1);
                let mut parent = Node::new(Role::Window);
                parent.set_label(format!("Customize {}", s.folder.name));
                let mut focus = root;
                let mut nodes = vec![];
                for (control, label, checked) in controls(s) {
                    let id = platform::id(control);
                    let mut node = Node::new(if checked.is_some() {
                        Role::Switch
                    } else if matches!(control, Control::Input(_)) {
                        Role::TextInput
                    } else {
                        Role::Button
                    });
                    node.set_label(label);
                    if let Some(checked) = checked {
                        node.set_toggled(if checked {
                            accesskit::Toggled::True
                        } else {
                            accesskit::Toggled::False
                        });
                    }
                    if let Control::Input(i) = control {
                        let input = s.inputs[i].read(cx);
                        node.set_value(input.value().to_string());
                        node.add_action(Action::Focus);
                        node.add_action(Action::SetValue);
                        if input.focus_handle(cx).is_focused(w) {
                            focus = id;
                        }
                    } else if s.search_saving
                        && matches!(control, Control::Index | Control::Pictures)
                    {
                        node.set_disabled();
                    } else {
                        node.add_action(Action::Click);
                    }
                    parent.push_child(id);
                    nodes.push((id, node));
                }
                for (i, text) in [s.notice.as_ref(), s.search_error.as_ref()]
                    .into_iter()
                    .enumerate()
                {
                    if let Some(text) = text {
                        let id = platform::id(("customize-status", i));
                        let mut node = Node::new(Role::Status);
                        node.set_label(text.clone());
                        node.set_live(accesskit::Live::Polite);
                        parent.push_child(id);
                        nodes.push((id, node));
                    }
                }
                nodes.push((root, parent));
                TreeUpdate {
                    nodes,
                    tree: Some(TreeInfo::new(root)),
                    tree_id: TreeId::ROOT,
                    focus,
                }
            });
        }
    }
}

fn controls(s: &Customize) -> Vec<(Control, &'static str, Option<bool>)> {
    let mut rows = vec![];
    if !s.loaded {
        return rows;
    }
    if let Some(index) = s.search.as_ref().filter(|i| i.master_enabled) {
        rows.push((
            Control::Index,
            "Smart Search for This Folder",
            Some(index.enabled),
        ));
        if index.enabled {
            rows.push((
                Control::Pictures,
                "Read Text in Pictures and Scans",
                Some(index.pictures),
            ));
        }
    }
    if s.search_error.is_some() {
        rows.push((Control::RetryIndex, "Try Again", None));
    }
    rows.extend(
        COLORS
            .iter()
            .enumerate()
            .map(|(i, (label, _))| (Control::Color(i), *label, None)),
    );
    rows.extend([
        (Control::Import, "Import Appearance…", None),
        (Control::Reset, "Reset", None),
        (Control::Undo, "Undo", None),
    ]);
    rows.extend(
        INPUT_LABELS
            .iter()
            .enumerate()
            .map(|(i, label)| (Control::Input(i), *label, None)),
    );
    rows.extend([
        (Control::SaveRole, "Save Role", None),
        (Control::SaveInstructions, "Save Worker Instructions", None),
    ]);
    rows
}
