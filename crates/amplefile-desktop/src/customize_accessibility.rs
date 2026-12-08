//! Screen-reader controls for the Connected Folder pinned to this window.
use super::*;
use crate::accessibility::{self as platform, Event};
use crate::appearance::theme::FOLDER_COLOR_PRESETS as COLORS;
use crate::semantics::{self, ComponentActions, WindowElement};
use accesskit::{Action, ActionData, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, Hash)]
enum Control {
    Close,
    Index,
    Pictures,
    RetryIndex,
    Color(usize),
    Import,
    Export,
    Name,
    SearchIcons,
    Group(&'static str),
    Icon(&'static str),
    PreviousPage,
    NextPage,
    Reset,
    Undo,
    Input(usize),
    RetryInstructions,
}

pub(super) struct Tree {
    adapter: Rc<RefCell<Option<platform::Adapter>>>,
    components: Rc<RefCell<ComponentActions>>,
}

impl Tree {
    pub(super) fn new(w: &Window, cx: &mut Context<Customize>) -> Self {
        let (adapter, events) = platform::platform(w);
        let components = Rc::new(RefCell::new(ComponentActions::new()));
        let handlers = components.clone();
        cx.spawn_in(w, async move |view, cx| {
            while let Ok(event) = events.recv().await {
                if let Event::Act(request) = &event {
                    let action = semantics::dispatch(&handlers.borrow(), request);
                    if let Some(action) = action {
                        let _ = cx.update(action);
                        continue;
                    }
                }
                if view
                    .update_in(cx, |s, w, cx| match event {
                        Event::Activate => cx.notify(),
                        Event::Deactivate => (),
                        Event::Act(request) => {
                            let control = controls(s).into_iter().find_map(|(c, _, _)| {
                                (platform::id(c) == request.target_node).then_some(c)
                            });
                            if let Some(control) = control {
                                if let Some(input) = input(s, control) {
                                    input.update(cx, |input, cx| {
                                        if let (Action::SetValue, Some(ActionData::Value(value))) =
                                            (request.action, request.data)
                                        {
                                            input.set_value(String::from(value), w, cx);
                                        }
                                        input.focus(w, cx);
                                    });
                                } else if request.action == Action::Click {
                                    match control {
                                        Control::Close => s.close(w, cx),
                                        Control::Index => s.toggle_search(false, cx),
                                        Control::Pictures => s.toggle_search(true, cx),
                                        Control::RetryIndex => s.read_search(cx),
                                        Control::Color(i) => s.set_color(COLORS[i].1, w, cx),
                                        Control::Import => s.import(w, cx),
                                        Control::Export => s.export(w, cx),
                                        Control::Reset if !s.appearance.is_null() => {
                                            s.change_appearance(AppearanceAct::Reset, w, cx)
                                        }
                                        Control::Undo if s.can_undo => {
                                            s.change_appearance(AppearanceAct::Undo, w, cx)
                                        }
                                        Control::RetryInstructions => s.save_instructions(w, cx),
                                        Control::Group(group) => {
                                            s.icon_picker.choose_group(group, w, cx)
                                        }
                                        Control::Icon(name) => s.set_icon(name, w, cx),
                                        Control::PreviousPage => {
                                            s.icon_picker.page =
                                                s.icon_picker.page.saturating_sub(1);
                                            cx.notify();
                                        }
                                        Control::NextPage => {
                                            s.icon_picker.next();
                                            cx.notify();
                                        }
                                        _ => {}
                                    }
                                }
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
            adapter: Rc::new(RefCell::new(adapter)),
            components,
        }
    }

    pub(super) fn wrap(
        &self,
        s: &Customize,
        body: impl IntoElement,
        w: &Window,
        cx: &App,
    ) -> WindowElement {
        let base = self.base(s, w, cx);
        let adapter = self.adapter.clone();
        let handlers = self.components.clone();
        WindowElement::new(body, move |body, w, cx| {
            if adapter.borrow().is_none() {
                body.paint(w, cx);
                return;
            }
            semantics::Frame::begin(w);
            body.paint(w, cx);
            let base = base.clone();
            let adapter = adapter.clone();
            let handlers = handlers.clone();
            w.defer(cx, move |w, _| {
                if let (Some(frame), Some(adapter)) =
                    (semantics::Frame::end(w), adapter.borrow_mut().as_mut())
                {
                    platform::publish(adapter, w, || frame.merge(base, &mut handlers.borrow_mut()));
                }
            });
        })
    }

    fn base(&self, s: &Customize, w: &Window, cx: &App) -> TreeUpdate {
        let root = NodeId(1);
        let mut parent = Node::new(Role::Window);
        parent.set_label(format!("Customize {}", s.folder.name));
        let mut focus = root;
        let mut nodes = vec![];
        let colors_id = platform::id("connected-folder-color-presets");
        let mut colors = Node::new(Role::Group);
        colors.set_label("Connected Folder color presets");
        for (control, label, checked) in controls(s) {
            let id = platform::id(control);
            let mut node = Node::new(if matches!(control, Control::Index | Control::Pictures) {
                Role::Switch
            } else if input(s, control).is_some() {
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
            if let Some(input) = input(s, control) {
                let input = input.read(cx);
                let value = input.value();
                let text_id = platform::id(("customize-input-text", control));
                let mut text = Node::new(Role::TextRun);
                text.set_character_lengths(
                    value
                        .chars()
                        .map(|c| c.len_utf8() as u8)
                        .collect::<Vec<_>>(),
                );
                text.set_value(value.to_string());
                node.push_child(text_id);
                nodes.push((text_id, text));
                node.set_value(value.to_string());
                node.add_action(Action::Focus);
                node.add_action(Action::SetValue);
                if input.focus_handle(cx).is_focused(w) {
                    focus = id;
                }
            } else if s.search_saving && matches!(control, Control::Index | Control::Pictures)
                || matches!(control, Control::Reset) && s.appearance.is_null()
                || matches!(control, Control::Undo) && !s.can_undo
                || matches!(control, Control::PreviousPage) && s.icon_picker.page == 0
                || matches!(control, Control::NextPage)
                    && s.icon_picker.page + 1 >= s.icon_picker.pages()
            {
                node.set_disabled();
            } else {
                node.add_action(Action::Click);
            }
            if matches!(control, Control::Color(_)) {
                colors.push_child(id);
            } else {
                parent.push_child(id);
            }
            nodes.push((id, node));
        }
        if s.loaded {
            parent.push_child(colors_id);
            nodes.push((colors_id, colors));
        }
        for (i, text) in [
            s.notice.as_ref(),
            s.search_error.as_ref(),
            s.name_error.as_ref(),
        ]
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
    }
}

fn input(s: &Customize, control: Control) -> Option<&Entity<InputState>> {
    match control {
        Control::Input(i) => Some(&s.inputs[i]),
        Control::Name => Some(&s.name),
        Control::SearchIcons => Some(&s.icon_picker.search),
        _ => None,
    }
}

fn controls(s: &Customize) -> Vec<(Control, String, Option<bool>)> {
    let mut rows = vec![
        (
            Control::Close,
            "Close Customize Connected Folder".into(),
            None,
        ),
        (Control::Name, "Name".into(), None),
    ];
    if !s.loaded {
        return rows;
    }
    rows.extend([
        (Control::Undo, "Undo Appearance".into(), None),
        (Control::Reset, "Reset Appearance".into(), None),
        (Control::Import, "Import".into(), None),
        (Control::Export, "Export".into(), None),
        (
            Control::SearchIcons,
            "Search Connected Folder icons".into(),
            None,
        ),
    ]);
    rows.extend(crate::connected_folder_icons::groups().iter().map(|group| {
        (
            Control::Group(&group.id),
            group.label.clone(),
            Some(group.id == s.icon_picker.group),
        )
    }));
    rows.extend(s.icon_picker.visible().iter().map(|icon| {
        (
            Control::Icon(&icon.name),
            format!("Use {} Icon", icon.label),
            Some(s.selected_icon() == Some(&icon.name)),
        )
    }));
    if s.icon_picker.pages() > 1 {
        rows.extend([
            (Control::PreviousPage, "Previous Icon Page".into(), None),
            (Control::NextPage, "Next Icon Page".into(), None),
        ]);
    }
    let current = s.folder_style().color;
    rows.extend(COLORS.iter().enumerate().map(|(i, (label, color))| {
        (
            Control::Color(i),
            format!("Use {label} Color"),
            Some(*color == current),
        )
    }));
    if let Some(index) = s.search.as_ref().filter(|i| i.master_enabled) {
        rows.push((
            Control::Index,
            "Smart Search for This Folder".into(),
            Some(index.enabled),
        ));
        if index.enabled {
            rows.push((
                Control::Pictures,
                "Read Text in Pictures and Scans".into(),
                Some(index.pictures),
            ));
        }
    }
    if s.search_error.is_some() {
        rows.push((Control::RetryIndex, "Try Again".into(), None));
    }
    rows.push((Control::Input(4), "Instructions".into(), None));
    if s.instructions_error.is_some() {
        rows.push((Control::RetryInstructions, "Try Again".into(), None));
    }
    rows
}
