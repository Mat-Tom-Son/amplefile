//! Settings is a separate GPUI window with its own platform accessibility tree.
use super::*;
use crate::accessibility::{self as platform, Event};
use crate::appearance::{self, Palette};
use accesskit::{Action, ActionData, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use amplefile_engine::{Harness, HarnessReadiness, SetupAction, SetupPhase, SetupRequest};
use std::{cell::RefCell, collections::HashMap};

#[derive(Clone, Hash)]
enum Control {
    Page(Page),
    Computer(ComputerControlAction),
    Status(Harness),
    StartProvider(Harness),
    CancelProvider(Harness, Uuid),
    UpdateProvider(Harness, String),
    Code(Harness),
    EditImageKey(Option<String>),
    ImageKey(String),
    SaveImageKey(String, bool),
    ImageModel(Option<(String, String)>),
    SubmitCode(Harness, Uuid),
    Choice(&'static str, &'static str),
    Builtin(Palette),
    Undo,
    Reset,
    SavePreset,
    ImportPreset,
    Customize,
    UsePreset(String),
    ExportPreset(String),
    RemovePreset(String),
    Accent,
    PresetName,
    ApplyAccent,
    Limits,
    Continuations(bool),
    Scope(bool),
    Filter,
    Refresh,
    Updates,
    Model(Harness, String),
    SearchMaster(bool),
}
impl Control {
    fn input<'a>(&self, s: &'a Settings) -> Option<&'a Entity<InputState>> {
        match self {
            Self::Filter => Some(&s.filter),
            Self::Code(h) => s.setup.codes.get(h),
            Self::ImageKey(_) => Some(&s.images.key),
            Self::Accent => Some(&s.style.accent),
            Self::PresetName => Some(&s.style.name),
            _ => None,
        }
    }
    fn apply(
        self,
        req: accesskit::ActionRequest,
        s: &mut Settings,
        w: &mut Window,
        cx: &mut Context<Settings>,
    ) {
        if let Some(input) = self.input(s) {
            input.update(cx, |f, cx| {
                if let (Action::SetValue, Some(ActionData::Value(value))) = (req.action, req.data) {
                    f.set_value(String::from(value), w, cx);
                }
                f.focus(w, cx);
            });
            return;
        }
        if req.action != Action::Click {
            return;
        }
        match self {
            Self::Page(p) => s.load(p, false, cx),
            Self::Computer(a) => s.computer_action(a, cx),
            Self::Choice(key, value) => s.choose_appearance(key, value, cx),
            Self::Builtin(p) => s.apply_builtin(p, cx),
            Self::Undo => s.undo_appearance(cx),
            Self::Reset => s.save_appearance(Default::default(), cx),
            Self::SavePreset => s.save_named_preset(w, cx),
            Self::ImportPreset => s.import_preset(w, cx),
            Self::UsePreset(name) => {
                if let Some(p) = s.style.presets.iter().find(|p| p.name == name) {
                    s.save_appearance(appearance::settings().apply_preset(p.preferences), cx);
                }
            }
            Self::ExportPreset(name) => {
                if let Some(p) = s.style.presets.iter().find(|p| p.name == name).cloned() {
                    s.export_preset(p, w, cx);
                }
            }
            Self::RemovePreset(name) => s.remove_preset(&name, cx),
            Self::ApplyAccent => {
                let value = s.style.accent.read(cx).value().to_string();
                s.choose_appearance("accent", &value, cx)
            }
            Self::Customize => {
                if let Some(f) = s.folder.clone() {
                    crate::customize::open(f, s.state.clone(), cx);
                }
            }
            Self::Limits => {
                s.limits_open = !s.limits_open;
                cx.notify();
            }
            Self::Continuations(enabled) => s.act(ManagementAct::SetContinuations { enabled }, cx),
            Self::Scope(agent) => {
                s.agent = agent;
                s.load(Page::Models, false, cx);
            }
            Self::Status(_) | Self::Code(_) | Self::ImageKey(_) => (),
            Self::EditImageKey(id) => s.edit_image_key(id, w, cx),
            Self::SaveImageKey(id, remove) => s.save_image_key(id, remove, w, cx),
            Self::ImageModel(model) => s.choose_image_model(model, cx),
            Self::StartProvider(h) => {
                if let Some((_, what)) = s
                    .catalog
                    .iter()
                    .find(|m| m.status.harness == h)
                    .and_then(harness_setup::primary_action)
                {
                    let req = match what {
                        SetupAction::SignIn => SetupRequest::SignIn,
                        SetupAction::Install => SetupRequest::Install,
                        SetupAction::Update => return,
                    };
                    s.request_setup(h, req, cx);
                }
            }
            Self::CancelProvider(h, id) => s.request_setup(h, SetupRequest::Cancel { id }, cx),
            Self::UpdateProvider(h, version) => {
                s.request_setup(h, SetupRequest::Update { version }, cx)
            }
            Self::SubmitCode(h, id) => {
                if let Some(input) = s.setup.codes.get(&h) {
                    let code = input.read(cx).value().to_string();
                    input.update(cx, |i, cx| i.set_value("", w, cx));
                    s.request_setup(h, SetupRequest::SubmitCode { id, code }, cx);
                }
            }
            Self::Refresh => s.load(Page::Models, true, cx),
            Self::Updates => s.read_updates(true, cx),
            Self::Model(id, model) => {
                let scope = s.scope();
                let choice = ModelChoice {
                    id,
                    model,
                    thinking: None,
                };
                s.change(
                    move |h| h.choose_model(Some(&scope), None, Some(choice)),
                    cx,
                )
            }
            Self::SearchMaster(enabled) => s.change(
                move |h| {
                    h.window_action(amplefile_host::WindowAction::SetSmartSearchMaster { enabled })
                        .map(|_| ())
                },
                cx,
            ),
            Self::Filter | Self::Accent | Self::PresetName => (),
        }
    }
}
pub(super) struct SettingsTree {
    adapter: RefCell<Option<platform::Adapter>>,
    actions: RefCell<HashMap<NodeId, Control>>,
}
impl SettingsTree {
    pub(super) fn new(w: &Window, cx: &mut Context<Settings>) -> Self {
        let (adapter, events) = platform::platform(w);
        cx.spawn_in(w, async move |view, cx| {
            while let Ok(event) = events.recv().await {
                if view
                    .update_in(cx, |s, w, cx| match event {
                        Event::Activate => cx.notify(),
                        Event::Deactivate => s.access.actions.borrow_mut().clear(),
                        Event::Act(req) => {
                            let action = s.access.actions.borrow().get(&req.target_node).cloned();
                            if let Some(action) = action {
                                action.apply(req, s, w, cx);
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
            actions: Default::default(),
        }
    }
    pub(super) fn update(&self, s: &Settings, w: &Window, cx: &App) {
        let mut adapter = self.adapter.borrow_mut();
        if let Some(adapter) = adapter.as_mut() {
            platform::publish(adapter, w, || {
                let mut actions = self.actions.borrow_mut();
                actions.clear();
                let root = NodeId(1);
                let mut window = Node::new(Role::Window);
                window.set_label("AmpleFile Settings");
                let mut nodes = vec![];
                let mut focus = root;
                let mut add = |label: String, role: Role, act: Control, selected: Option<bool>| {
                    let key = platform::id(&act);
                    let mut node = Node::new(role);
                    node.set_label(label);
                    if let Some(v) = selected {
                        node.set_selected(v);
                    }
                    if let Some(input) = act.input(s) {
                        node.add_action(Action::Focus);
                        node.add_action(Action::SetValue);
                        if !matches!(act, Control::Code(_) | Control::ImageKey(_)) {
                            node.set_value(input.read(cx).value().to_string());
                        }
                        if input.read(cx).focus_handle(cx).is_focused(w) {
                            focus = key;
                        }
                    } else if role != Role::Label {
                        node.add_action(Action::Click);
                    }
                    window.push_child(key);
                    actions.insert(key, act);
                    nodes.push((key, node));
                };
                for &p in Page::ALL {
                    add(
                        p.label().into(),
                        Role::Tab,
                        Control::Page(p),
                        Some(p == s.page),
                    );
                }
                match s.page {
                    Page::Appearance => {
                        let prefs = appearance::settings();
                        let values = serde_json::to_value(prefs).expect("serializable appearance");
                        if s.can_undo_appearance() {
                            add("Undo Appearance".into(), Role::Button, Control::Undo, None);
                        }
                        if prefs != Default::default() {
                            add(
                                "Reset Appearance".into(),
                                Role::Button,
                                Control::Reset,
                                None,
                            );
                        }
                        for (p, label) in appearance::PRESETS {
                            add(
                                format!("Preset, {label}"),
                                Role::Button,
                                Control::Builtin(p),
                                None,
                            );
                        }
                        for choice in appearance::CHOICES {
                            for &(value, label) in choice.options {
                                if cfg!(target_os = "macos")
                                    && choice.key == "font"
                                    && value == "stable"
                                {
                                    continue;
                                }
                                let current = &values[choice.key];
                                let active = current.as_str() == Some(value)
                                    || current.as_u64().is_some_and(|n| value.parse() == Ok(n));
                                add(
                                    format!("{}, {label}", choice.label),
                                    Role::RadioButton,
                                    Control::Choice(choice.key, value),
                                    Some(active),
                                );
                            }
                        }
                        add(
                            "Accent, Device Setting".into(),
                            Role::RadioButton,
                            Control::Choice("accent", "system"),
                            Some(values["accent"] == "system"),
                        );
                        add(
                            "Custom Accent".into(),
                            Role::TextInput,
                            Control::Accent,
                            None,
                        );
                        add(
                            "Apply Color".into(),
                            Role::Button,
                            Control::ApplyAccent,
                            None,
                        );
                        add(
                            "Preset Name".into(),
                            Role::TextInput,
                            Control::PresetName,
                            None,
                        );
                        add(
                            "Save Preset".into(),
                            Role::Button,
                            Control::SavePreset,
                            None,
                        );
                        add(
                            "Import Preset".into(),
                            Role::Button,
                            Control::ImportPreset,
                            None,
                        );
                        for p in &s.style.presets {
                            for (verb, control) in [
                                ("Apply", Control::UsePreset(p.name.clone())),
                                ("Export", Control::ExportPreset(p.name.clone())),
                                ("Remove", Control::RemovePreset(p.name.clone())),
                            ] {
                                add(
                                    format!("{verb} preset {}", p.name),
                                    Role::Button,
                                    control,
                                    None,
                                );
                            }
                        }
                        if s.folder.is_some() {
                            add(
                                "Customize This Connected Folder".into(),
                                Role::Button,
                                Control::Customize,
                                None,
                            );
                        }
                    }
                    Page::ComputerControl => {
                        add(
                            s.computer_title().into(),
                            Role::Label,
                            Control::Page(Page::ComputerControl),
                            None,
                        );
                        for (label, action) in s.computer_actions() {
                            add(label, Role::Button, Control::Computer(action), None);
                        }
                    }
                    Page::Providers => {
                        add(
                            "Check for Updates".into(),
                            Role::Button,
                            Control::Updates,
                            None,
                        );
                        for model in &s.catalog {
                            let h = model.status.harness;
                            add(
                                format!(
                                    "{}, {}",
                                    h.label(),
                                    harness_status(model.status.readiness)
                                ),
                                Role::Label,
                                Control::Status(h),
                                None,
                            );
                            if let Some(state) = s
                                .setup
                                .states
                                .get(&h)
                                .filter(|state| state.phase != SetupPhase::Failed)
                            {
                                if state.phase == SetupPhase::Code {
                                    add(
                                        format!("Sign-in code for {}", h.label()),
                                        Role::PasswordInput,
                                        Control::Code(h),
                                        None,
                                    );
                                    add(
                                        format!("Submit code for {}", h.label()),
                                        Role::Button,
                                        Control::SubmitCode(h, state.id),
                                        None,
                                    );
                                }
                                add(
                                    format!("Cancel setup for {}", h.label()),
                                    Role::Button,
                                    Control::CancelProvider(h, state.id),
                                    None,
                                );
                            } else if !s.setup.submitting.contains(&h) {
                                if let Some((verb, _)) = harness_setup::primary_action(model) {
                                    add(
                                        format!("{verb} {}", h.label()),
                                        Role::Button,
                                        Control::StartProvider(h),
                                        None,
                                    );
                                }
                                if model.status.readiness != HarnessReadiness::NotInstalled
                                    && let Some(version) = s
                                        .setup
                                        .updates
                                        .get(&h)
                                        .and_then(|v| v.available_version.clone())
                                {
                                    add(
                                        format!("Update {} to {version}", h.label()),
                                        Role::Button,
                                        Control::UpdateProvider(h, version),
                                        None,
                                    );
                                }
                            }
                        }
                        for provider in s.data["providers"].as_array().into_iter().flatten() {
                            let (Some(id), Some(name)) =
                                (provider["id"].as_str(), provider["name"].as_str())
                            else {
                                continue;
                            };
                            let saved = provider["configured"] == true;
                            let verb = if saved { "Manage" } else { "Set Up" };
                            add(
                                format!("{verb} {name} Image Provider"),
                                Role::Button,
                                Control::EditImageKey(Some(id.to_owned())),
                                None,
                            );
                            if s.images.editing.as_deref() == Some(id) {
                                add(
                                    format!("{name} API Key"),
                                    Role::PasswordInput,
                                    Control::ImageKey(id.to_owned()),
                                    None,
                                );
                                add(
                                    format!("Save {name} API Key"),
                                    Role::Button,
                                    Control::SaveImageKey(id.to_owned(), false),
                                    None,
                                );
                                add(
                                    "Cancel".into(),
                                    Role::Button,
                                    Control::EditImageKey(None),
                                    None,
                                );
                                if saved {
                                    add(
                                        format!("Remove {name} API Key"),
                                        Role::Button,
                                        Control::SaveImageKey(id.to_owned(), true),
                                        None,
                                    );
                                }
                            }
                        }
                    }
                    Page::Automations => {
                        add(
                            "Limits".into(),
                            Role::Button,
                            Control::Limits,
                            Some(s.limits_open),
                        );
                        if s.limits_open {
                            let enabled = s.data["continuationsEnabled"].as_bool().unwrap_or(true);
                            add(
                                "Follow-up turns".into(),
                                Role::Switch,
                                Control::Continuations(!enabled),
                                Some(enabled),
                            );
                        }
                    }
                    Page::Models => {
                        for (name, choice, selected) in s.image_choices() {
                            add(
                                format!("Image Model, {name}"),
                                Role::RadioButton,
                                Control::ImageModel(choice),
                                Some(selected),
                            );
                        }
                        if let Some(f) = &s.folder {
                            add(
                                format!("This Worker · {}", f.name),
                                Role::Button,
                                Control::Scope(false),
                                Some(!s.agent),
                            );
                        }
                        add(
                            "AmpleFile Agent".into(),
                            Role::Button,
                            Control::Scope(true),
                            Some(s.agent),
                        );
                        add(
                            "Search Models".into(),
                            Role::TextInput,
                            Control::Filter,
                            None,
                        );
                        add(
                            "Refresh Models".into(),
                            Role::Button,
                            Control::Refresh,
                            None,
                        );

                        let query = s.filter.read(cx).value().to_lowercase();
                        for provider in &s.catalog {
                            for model in &provider.models {
                                let harness = provider.status.harness;
                                if !format!("{} {} {}", harness.label(), model.name, model.id)
                                    .to_lowercase()
                                    .contains(&query)
                                {
                                    continue;
                                }
                                let selected = s
                                    .choice
                                    .as_ref()
                                    .is_some_and(|v| v.id == harness && v.model == model.id);
                                add(
                                    format!("{}, {}", harness.label(), model.name),
                                    Role::RadioButton,
                                    Control::Model(harness, model.id.clone()),
                                    Some(selected),
                                );
                            }
                        }
                    }
                    Page::Search => {
                        if let Some(enabled) = s.data["enabled"].as_bool() {
                            add(
                                if enabled {
                                    "Turn Off Smart Search"
                                } else {
                                    "Turn On Smart Search"
                                }
                                .into(),
                                Role::Button,
                                Control::SearchMaster(!enabled),
                                None,
                            );
                        }
                    }
                    _ => (),
                }
                if s.page == Page::Shortcuts {
                    for (group, label, keys) in crate::shortcuts::bindings(cx) {
                        let key = platform::id(&(group, label));
                        let mut item = Node::new(Role::Label);
                        item.set_value(format!("{label}, {keys}"));
                        item.set_label(label);
                        nodes.push((key, item));
                        window.push_child(key);
                    }
                }
                if let Some(message) = &s.error {
                    let key = NodeId(2);
                    let mut error = Node::new(Role::Status);
                    error.set_label(message.clone());
                    error.set_live(accesskit::Live::Polite);
                    nodes.push((key, error));
                    window.push_child(key);
                }
                nodes.push((root, window));
                let mut tree = TreeInfo::new(root);
                tree.toolkit_name = Some("GPUI".into());
                TreeUpdate {
                    nodes,
                    tree: Some(tree),
                    tree_id: TreeId::ROOT,
                    focus,
                }
            });
        }
    }
}
