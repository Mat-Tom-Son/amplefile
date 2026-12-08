//! Settings publishes its controls through the owning file window’s accessibility adapter.
use super::*;
use crate::accessibility::{self as platform, Event};
use crate::appearance::{self, Palette};
use accesskit::{Action, ActionData, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use amplefile_engine::{Harness, SetupAction, SetupPhase, SetupRequest};
use std::{cell::RefCell, collections::HashMap};

#[derive(Clone, Hash)]
enum Control {
    Page(Page),
    Close,
    IconCredits,
    TakeTour,
    Computer(ComputerControlAction),
    ComputerStatus,
    ComputerSharing(usize),
    Status(Harness),
    StartProvider(Harness),
    CancelProvider(Harness, Uuid),
    UpdateProvider(Harness, String),
    Code(Harness),
    OtherProviderApps,
    ImageKeyVisibility,
    ImageProviderStatus(String),
    AgentAppsHeading,
    ImageProvidersHeading,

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
    CustomAccent,
    ApplyAccent,
    Limits,
    Continuations(bool),
    Scope(usize),
    DefaultModel(usize),
    ImageMenu,
    Reasoning(String),
    Filter,
    Refresh,
    OpenProviders,
    Updates,
    Model(Harness, String),
    RetryRead,
    SearchMaster(bool),
    SearchFolder(Option<String>, super::search_page::Action),
    Proposal(String, String),
    AutomationSelect(String),
    AutomationFilter(Option<String>),
    AutomationEdit,
    AutomationHistory(String),
    AutomationHistoryText(String, usize),
    AutomationWatchText(usize),
    LimitText(String),
    AutomationToggle(String, bool),
    AutomationRun(String, bool),
    AutomationDelete(String, String),
    Retention,
    SaveRetention,
    RestoreItem(String),
    RetryManagedTransfer(String),
    DeleteItem(String),
    InstallCommand(Option<String>),
    RemoveCommand(Option<String>),
    ShowSkill,
    CopySkill,
    #[cfg(target_os = "linux")]
    FileManagerSetting(usize, bool),
    CopyNotice(String),
}
impl Control {
    fn input<'a>(&self, s: &'a Settings) -> Option<&'a Entity<InputState>> {
        match self {
            Self::Retention => Some(&s.retention_field),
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
            Self::Retention | Self::CopyNotice(_) => (),
            Self::Close => crate::dialog::close(w, cx),
            Self::Page(p) => s.select_page(p, w, cx),
            Self::TakeTour => s.take_tour(w, cx),
            Self::IconCredits => {
                s.icon_credits = !s.icon_credits;
                cx.notify();
            }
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
            Self::CustomAccent => {
                let p = appearance::settings();
                let col = match p.preset(p.palette).accent {
                    appearance::Accent::Hex(v) => v,
                    _ => theme::PREVIEW_SYSTEM_ACCENT,
                };
                let hex = format!("#{col:06x}");
                s.style
                    .accent
                    .update(cx, |input, cx| input.set_value(hex.clone(), w, cx));
                s.choose_appearance("accent", &hex, cx);
            }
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
            Self::Scope(index) => s.open_model_row(index, s.model_row != Some(index), w, cx),
            Self::DefaultModel(index) => s.save_model_row(index, None, cx),
            Self::ImageMenu => s.open_model_row(
                s.model_rows.len(),
                s.model_row != Some(s.model_rows.len()),
                w,
                cx,
            ),
            Self::Reasoning(level) => {
                if let Some(i) = s.model_row
                    && let Some(mut choice) = s.model_rows.get(i).and_then(|m| m.choice.clone())
                {
                    choice.thinking = Some(level);
                    s.save_model_row(i, Some(choice), cx);
                }
            }
            Self::Status(_)
            | Self::ComputerStatus
            | Self::ComputerSharing(_)
            | Self::Code(_)
            | Self::ImageKey(_) => (),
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
            Self::SubmitCode(h, id) => s.submit_provider_code(h, id, w, cx),
            Self::OpenProviders => s.select_page(Page::Providers, w, cx),
            Self::Refresh => s.load(Page::Models, true, cx),
            Self::Updates => s.check_providers(cx),
            Self::OtherProviderApps => s.toggle_other_apps(cx),
            Self::ImageKeyVisibility => s.reveal_image_key(w, cx),
            Self::AgentAppsHeading | Self::ImageProvidersHeading | Self::ImageProviderStatus(_) => {
                ()
            }
            Self::Model(id, model) => {
                if let Some(i) = s.model_row {
                    s.save_model_row(
                        i,
                        Some(ModelChoice {
                            id,
                            model,
                            thinking: None,
                        }),
                        cx,
                    );
                }
            }
            Self::Proposal(file, digest) => {
                s.act(ManagementAct::EnableListedAutomation { file, digest }, cx)
            }
            Self::AutomationFilter(id) => s.filter_automations(id, cx),
            Self::AutomationEdit => s.edit_automation(cx),
            Self::AutomationHistory(id) => s.expand_automation_run(&id, cx),
            Self::AutomationHistoryText(..) => (),
            Self::AutomationWatchText(..) | Self::LimitText(..) => (),
            Self::AutomationSelect(id) => {
                s.automation_list_focus.focus(w);
                s.select_automation(id, cx);
            }
            Self::AutomationToggle(id, enabled) => {
                s.act(ManagementAct::SetAutomationEnabled { id, enabled }, cx)
            }
            Self::AutomationRun(id, stop) => s.run_or_stop(id, stop, cx),
            Self::AutomationDelete(id, name) => s.confirm_delete_automation(id, name, w, cx),
            Self::SaveRetention => s.save_retention(cx),
            Self::RestoreItem(id) => s.act(ManagementAct::RestoreRecentlyDeleted { id }, cx),
            Self::RetryManagedTransfer(id) => s.act(ManagementAct::RetryManagedTransfer { id }, cx),
            Self::DeleteItem(id) => s.review_delete(id, w, cx),
            Self::InstallCommand(target) => s.act(
                ManagementAct::InstallCommandLine {
                    targets: target.into_iter().collect(),
                },
                cx,
            ),
            Self::RemoveCommand(target) => s.act(ManagementAct::RemoveCommandLine { target }, cx),
            Self::ShowSkill => {
                s.show_outside_skill = !s.show_outside_skill;
                cx.notify()
            }
            Self::CopySkill => s.copy_skill(cx),
            #[cfg(target_os = "linux")]
            Self::FileManagerSetting(i, enabled) => {
                crate::linux_integration::change(s, i, enabled, cx)
            }
            Self::RetryRead => s.load(s.page, true, cx),
            Self::SearchFolder(_, action) => action.apply(s, w, cx),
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
#[derive(Default)]
pub(super) struct SettingsTree {
    actions: RefCell<HashMap<NodeId, Control>>,
    input_bounds: std::rc::Rc<RefCell<HashMap<gpui::EntityId, accesskit::Rect>>>,
}

impl Settings {
    pub(crate) fn accessibility_event(
        &mut self,
        event: Event,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            Event::Activate => cx.notify(),
            Event::Deactivate => self.access.actions.borrow_mut().clear(),
            Event::Act(req) => {
                let action = self.access.actions.borrow().get(&req.target_node).cloned();
                if let Some(action) = action {
                    action.apply(req, self, w, cx);
                }
            }
        }
    }
}

impl SettingsTree {
    pub(super) fn input_bounds(
        &self,
        input: &Entity<InputState>,
        cx: &Context<Settings>,
    ) -> gpui::AnyElement {
        let geometry = self.input_bounds.clone();
        let id = input.entity_id();
        let view = cx.entity_id();
        gpui::canvas(
            move |bounds, w, _| {
                let scale = w.scale_factor() as f64;
                let x = f32::from(bounds.origin.x) as f64 * scale;
                let y = f32::from(bounds.origin.y) as f64 * scale;
                let r = accesskit::Rect::new(
                    x,
                    y,
                    x + f32::from(bounds.size.width) as f64 * scale,
                    y + f32::from(bounds.size.height) as f64 * scale,
                );
                if geometry.borrow_mut().insert(id, r) != Some(r) {
                    w.on_next_frame(move |_, cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
    pub(super) fn update(&self, s: &Settings, w: &Window, cx: &App) {
        if let Some(adapter) = platform::settings_publisher(w) {
            adapter.publish_settings(w, || {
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
                    if role == Role::Label {
                        node.set_value(label.clone());
                    }
                    node.set_label(label);
                    #[cfg(target_os = "linux")]
                    if let Control::FileManagerSetting(i, _) = &act
                        && let Some(detail) = crate::linux_integration::ROWS
                            .get(*i)
                            .and_then(|row| row.detail(&s.data))
                    {
                        node.set_description(detail);
                    }
                    #[cfg(target_os = "linux")]
                    if let Control::FileManagerSetting(i, _) = &act
                        && crate::linux_integration::ROWS
                            .get(*i)
                            .is_some_and(|row| row.disabled(&s.data))
                    {
                        node.set_disabled();
                    }
                    if let Some(v) = selected {
                        if matches!(act, Control::Limits) {
                            node.set_expanded(v);
                        } else if matches!(role, Role::Switch | Role::RadioButton | Role::CheckBox)
                        {
                            node.set_toggled(if v {
                                accesskit::Toggled::True
                            } else {
                                accesskit::Toggled::False
                            });
                        } else {
                            node.set_selected(v);
                        }
                    }
                    if let Some(input) = act.input(s) {
                        if let Some(bounds) = self.input_bounds.borrow().get(&input.entity_id()) {
                            node.set_bounds(*bounds);
                        }
                        node.add_action(Action::Focus);
                        node.add_action(Action::SetValue);
                        if !matches!(act, Control::Code(_) | Control::ImageKey(_)) {
                            node.set_value(input.read(cx).value().to_string());
                        }
                        if input.read(cx).focus_handle(cx).is_focused(w) {
                            focus = key;
                        }
                    } else if (matches!(act, Control::Scope(_))
                        && !s.catalog.iter().any(HarnessModels::ready))
                        || (matches!(act, Control::ImageMenu) && s.image_choices().len() <= 1)
                        || matches!(act, Control::Computer(action) if s.computer_action_disabled(action))
                    {
                        node.set_disabled();
                    } else if role != Role::Label {
                        node.add_action(Action::Click);
                    }
                    window.push_child(key);
                    actions.insert(key, act);
                    nodes.push((key, node));
                };
                add("Close Settings".into(), Role::Button, Control::Close, None);
                for &p in Page::ALL {
                    add(
                        p.label().into(),
                        Role::Tab,
                        Control::Page(p),
                        Some(p == s.page),
                    );
                }
                if s.read_failed
                    || (s.page == Page::Automations && s.data["authorityError"].is_string())
                {
                    add("Try Again".into(), Role::Button, Control::RetryRead, None);
                }
                match s.page {
                    _ if s.read_failed && s.data.is_null() => (),
                    Page::About => {
                        add(
                            "Take the Tour".into(),
                            Role::Button,
                            Control::TakeTour,
                            None,
                        );
                        add(
                            "Icon Credits".into(),
                            Role::Button,
                            Control::IconCredits,
                            Some(s.icon_credits),
                        );
                    }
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
                            "Custom Color".into(),
                            Role::RadioButton,
                            Control::CustomAccent,
                            Some(values["accent"] != "system"),
                        );
                        if values["accent"] != "system" {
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
                        }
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
                            Control::ComputerStatus,
                            None,
                        );
                        for (index, line) in s.computer_sharing_lines().into_iter().enumerate() {
                            add(
                                line.into(),
                                Role::Label,
                                Control::ComputerSharing(index),
                                None,
                            );
                        }
                        for (label, action) in s.computer_actions() {
                            add(label, Role::Button, Control::Computer(action), None);
                        }
                    }
                    Page::Providers => {
                        add(
                            "AI Agent Apps".into(),
                            Role::Label,
                            Control::AgentAppsHeading,
                            None,
                        );
                        if !s.busy && !s.images.saving {
                            add("Check Again".into(), Role::Button, Control::Updates, None);
                        }
                        for model in &s.catalog {
                            let h = model.status.harness;
                            if harness_setup::other(model) {
                                add(
                                    "Other AI Agent Apps".into(),
                                    Role::Button,
                                    Control::OtherProviderApps,
                                    Some(s.setup.other_open),
                                );
                                if !s.setup.other_open {
                                    continue;
                                }
                            }
                            let mut summary =
                                format!("{}, {}", h.label(), s.provider_status(model));
                            if let Some(version) = s
                                .setup
                                .updates
                                .get(&h)
                                .and_then(|u| u.installed_version.as_deref())
                            {
                                summary.push_str(&format!(", version {version}"));
                            }
                            add(summary, Role::Label, Control::Status(h), None);
                            if let Some(state) = s
                                .setup
                                .states
                                .get(&h)
                                .filter(|op| op.phase != SetupPhase::Failed)
                            {
                                if state.phase == SetupPhase::Code {
                                    add(
                                        format!("Sign-in code for {}", h.label()),
                                        Role::PasswordInput,
                                        Control::Code(h),
                                        None,
                                    );
                                    if s.setup
                                        .codes
                                        .get(&h)
                                        .is_some_and(|v| !v.read(cx).value().trim().is_empty())
                                    {
                                        add(
                                            format!("Submit code for {}", h.label()),
                                            Role::Button,
                                            Control::SubmitCode(h, state.id),
                                            None,
                                        );
                                    }
                                }
                                if !s.setup.submitting.contains(&h) {
                                    add(
                                        format!("Cancel setup for {}", h.label()),
                                        Role::Button,
                                        Control::CancelProvider(h, state.id),
                                        None,
                                    );
                                }
                            } else if !s.setup.submitting.contains(&h) {
                                if let Some((label, what)) = harness_setup::primary_action(model) {
                                    let retry = s.setup.states.get(&h).is_some_and(|op| {
                                        op.phase == SetupPhase::Failed && op.action == what
                                    });
                                    add(
                                        format!(
                                            "{} {}",
                                            if retry { "Try Again," } else { label },
                                            h.label()
                                        ),
                                        Role::Button,
                                        Control::StartProvider(h),
                                        None,
                                    );
                                }
                                if let Some(version) = s
                                    .setup
                                    .updates
                                    .get(&h)
                                    .and_then(|u| u.available_version.clone())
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
                        add(
                            "Image Providers".into(),
                            Role::Label,
                            Control::ImageProvidersHeading,
                            None,
                        );
                        for provider in s.data["providers"].as_array().into_iter().flatten() {
                            let (Some(id), Some(name)) =
                                (provider["id"].as_str(), provider["name"].as_str())
                            else {
                                continue;
                            };
                            let saved = provider["configured"] == true;
                            let status = if provider["requiresReentry"] == true {
                                "Enter API Key Again"
                            } else if saved {
                                "API Key Saved"
                            } else {
                                "Not Connected"
                            };
                            add(
                                format!("{name}, {status}"),
                                Role::Label,
                                Control::ImageProviderStatus(id.into()),
                                None,
                            );
                            if s.images.editing.as_deref() != Some(id) {
                                if !s.busy && !s.images.saving {
                                    add(
                                        format!(
                                            "{} {name} API Key",
                                            if saved { "Change" } else { "Add" }
                                        ),
                                        Role::Button,
                                        Control::EditImageKey(Some(id.into())),
                                        None,
                                    );
                                }
                                continue;
                            }
                            add(
                                format!("{name} API Key"),
                                Role::PasswordInput,
                                Control::ImageKey(id.into()),
                                None,
                            );
                            if !s.busy && !s.images.saving {
                                add(
                                    format!(
                                        "{} {name} API Key",
                                        if s.images.revealed { "Hide" } else { "Show" }
                                    ),
                                    Role::Button,
                                    Control::ImageKeyVisibility,
                                    None,
                                );
                                if !s.images.key.read(cx).value().trim().is_empty() {
                                    add(
                                        format!("Save {name} API Key"),
                                        Role::Button,
                                        Control::SaveImageKey(id.into(), false),
                                        None,
                                    );
                                }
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
                                        Control::SaveImageKey(id.into(), true),
                                        None,
                                    );
                                }
                            }
                        }
                    }
                    Page::Automations => {
                        for p in s.data["proposals"]["items"]
                            .as_array()
                            .into_iter()
                            .flatten()
                        {
                            if let (Some(file), Some(digest), Some(title)) = (
                                p["fileName"].as_str(),
                                p["digest"].as_str(),
                                p["title"].as_str(),
                            ) {
                                add(
                                    format!("Turn On Proposal, {title}"),
                                    Role::Button,
                                    Control::Proposal(file.into(), digest.into()),
                                    None,
                                );
                            }
                        }
                        for (id, name) in s.automation_filters() {
                            let selected = s.automation_folder == id;
                            add(
                                format!("Filter by Connected Folder, {name}"),
                                Role::RadioButton,
                                Control::AutomationFilter(id),
                                Some(selected),
                            );
                        }
                        for row in s.visible_automations() {
                            if let (Some(id), Some(title)) =
                                (row["automationId"].as_str(), row["title"].as_str())
                            {
                                let selected = s.data["details"]["automationId"] == id;
                                let enabled = row["health"] == "enabled";
                                add(
                                    title.into(),
                                    Role::RadioButton,
                                    Control::AutomationSelect(id.into()),
                                    Some(selected),
                                );
                                if selected {
                                    add(
                                        "Edit with AmpleFile Agent".into(),
                                        Role::Button,
                                        Control::AutomationEdit,
                                        None,
                                    );
                                    let detail = automations_page::detail::inspect(
                                        &s.data["details"],
                                        &s.data["history"],
                                        &s.data["connectedFolders"],
                                    );
                                    for (index, line) in detail
                                        .into_iter()
                                        .flat_map(|section| {
                                            section
                                                .title
                                                .into_iter()
                                                .map(str::to_owned)
                                                .chain(section.lines)
                                        })
                                        .enumerate()
                                    {
                                        add(
                                            line,
                                            Role::Label,
                                            Control::AutomationWatchText(index),
                                            None,
                                        );
                                    }
                                    if let Some(activity) = s.run_activity() {
                                        add(
                                            activity,
                                            Role::Label,
                                            Control::AutomationHistoryText("active".into(), 0),
                                            None,
                                        );
                                    }
                                    let runs =
                                        s.data["history"]["runs"].as_array().into_iter().flatten();
                                    for run in runs {
                                        if let Some(key) = run["runId"].as_str() {
                                            let open = s.automation_expanded.contains(key);
                                            add(
                                                automations_page::progress::title(run),
                                                Role::Button,
                                                Control::AutomationHistory(key.into()),
                                                Some(open),
                                            );
                                            if open {
                                                for (n, line) in automations_page::progress::lines(
                                                    run,
                                                    &s.data["connectedFolders"],
                                                )
                                                .into_iter()
                                                .enumerate()
                                                {
                                                    add(
                                                        line,
                                                        Role::Label,
                                                        Control::AutomationHistoryText(
                                                            key.into(),
                                                            n,
                                                        ),
                                                        None,
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    if matches!(
                                        row["health"].as_str(),
                                        Some("enabled" | "disabled" | "suspended")
                                    ) {
                                        add(
                                            format!(
                                                "{} {title}",
                                                if enabled { "Turn Off" } else { "Turn On" }
                                            ),
                                            Role::Button,
                                            Control::AutomationToggle(id.into(), !enabled),
                                            None,
                                        );
                                    }
                                    if row["activeRunId"].is_string() {
                                        add(
                                            format!("Stop {title}"),
                                            Role::Button,
                                            Control::AutomationRun(id.into(), true),
                                            None,
                                        );
                                    } else if enabled {
                                        add(
                                            format!("Run {title}"),
                                            Role::Button,
                                            Control::AutomationRun(id.into(), false),
                                            None,
                                        );
                                    } else if matches!(
                                        row["health"].as_str(),
                                        Some("completed" | "disabled" | "suspended")
                                    ) {
                                        add(
                                            format!("Delete {title}"),
                                            Role::Button,
                                            Control::AutomationDelete(id.into(), title.into()),
                                            None,
                                        );
                                    }
                                }
                            }
                        }
                        add(
                            "Limits".into(),
                            Role::Button,
                            Control::Limits,
                            Some(s.limits_open),
                        );
                        if s.limits_open {
                            for (group, limits) in super::limits_page::groups() {
                                for (label, value) in limits {
                                    add(
                                        format!("{label}, {value}"),
                                        Role::Label,
                                        Control::LimitText(format!("{group}:{label}")),
                                        None,
                                    );
                                }
                            }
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
                        for (i, row) in s.model_rows.iter().enumerate() {
                            add(
                                row.label.clone(),
                                Role::ComboBox,
                                Control::Scope(i),
                                Some(s.model_row == Some(i)),
                            );
                            if row.overridden {
                                add(
                                    format!("Use Default for {}", row.label),
                                    Role::Button,
                                    Control::DefaultModel(i),
                                    None,
                                );
                            }
                        }
                        add(
                            "Image Model".into(),
                            Role::ComboBox,
                            Control::ImageMenu,
                            Some(s.model_row == Some(s.model_rows.len())),
                        );
                        if !s.catalog.iter().any(HarnessModels::ready)
                            || s.image_choices().len() <= 1
                            || s.data["selectedAvailable"] == false
                        {
                            add(
                                "Open AI Providers".into(),
                                Role::Button,
                                Control::OpenProviders,
                                None,
                            );
                        }
                        if s.error.is_some() {
                            add("Try Again".into(), Role::Button, Control::Refresh, None);
                        }
                        if let Some(i) = s.model_row {
                            add(
                                "Search Models".into(),
                                Role::TextInput,
                                Control::Filter,
                                None,
                            );
                            let query = s.filter.read(cx).value().to_lowercase();
                            if let Some(row) = s.model_rows.get(i) {
                                for provider in &s.catalog {
                                    for model in provider
                                        .models
                                        .iter()
                                        .filter(|m| models::matches(provider, m, &query))
                                    {
                                        let h = provider.status.harness;
                                        add(
                                            format!("{}, {}", h.label(), model.name),
                                            Role::RadioButton,
                                            Control::Model(h, model.id.clone()),
                                            Some(
                                                row.choice.as_ref().is_some_and(|c| {
                                                    c.id == h && c.model == model.id
                                                }),
                                            ),
                                        );
                                    }
                                }
                                if let Some(c) = &row.choice
                                    && let Some(r) =
                                        models::visible_reasoning(&s.catalog, c, &query)
                                {
                                    for level in &r.levels {
                                        add(
                                            format!("Reasoning, {level}"),
                                            Role::RadioButton,
                                            Control::Reasoning(level.clone()),
                                            Some(
                                                c.thinking.as_ref().or(r.initial.as_ref())
                                                    == Some(level),
                                            ),
                                        );
                                    }
                                }
                            } else {
                                for (name, choice, selected) in s.image_choices() {
                                    if name.to_lowercase().contains(&query) {
                                        add(
                                            format!("Image Model, {name}"),
                                            Role::RadioButton,
                                            Control::ImageModel(choice),
                                            Some(selected),
                                        );
                                    }
                                }
                            }
                        }
                    }
                    Page::CommandLine if s.data.is_object() => {
                        if s.data["installed"] == true || s.data["legacyLink"].is_string() {
                            add(
                                "Remove Terminal Command".into(),
                                Role::Button,
                                Control::RemoveCommand(None),
                                None,
                            );
                        } else if !s.data["packagedCommand"].is_string()
                            && s.data["binary"].is_string()
                        {
                            add(
                                "Add to Terminal".into(),
                                Role::Button,
                                Control::InstallCommand(None),
                                None,
                            );
                        }
                        for (id, name) in [("claude", "Claude Code"), ("codex", "Codex")] {
                            let installed = s.data["skills"][id]["installed"].as_str();
                            if s.data["skills"][id]["available"] == false {
                                add(
                                    "Not Installed".into(),
                                    Role::Label,
                                    Control::CopyNotice(name.into()),
                                    None,
                                );
                            }
                            if matches!(installed, Some("current" | "outdated")) {
                                add(
                                    format!("Remove {name} Skill"),
                                    Role::Button,
                                    Control::RemoveCommand(Some(id.into())),
                                    None,
                                );
                            }
                            if !matches!(installed, Some("current" | "occupied"))
                                && s.data["skillText"].is_string()
                                && s.data["skills"][id]["available"] == true
                            {
                                add(
                                    format!(
                                        "{} {name} Skill",
                                        if installed == Some("outdated") {
                                            "Update"
                                        } else {
                                            "Add"
                                        }
                                    ),
                                    Role::Button,
                                    Control::InstallCommand(Some(id.into())),
                                    None,
                                );
                            }
                        }
                        if let Some(text) = s.data["skillText"].as_str() {
                            add(
                                if s.show_outside_skill {
                                    "Hide Skill"
                                } else {
                                    "Show Skill"
                                }
                                .into(),
                                Role::Button,
                                Control::ShowSkill,
                                None,
                            );
                            add("Copy Skill".into(), Role::Button, Control::CopySkill, None);
                            if s.show_outside_skill {
                                add(
                                    text.to_owned(),
                                    Role::Label,
                                    Control::CopyNotice("outside".into()),
                                    None,
                                );
                            }
                        }
                    }
                    #[cfg(target_os = "linux")]
                    Page::FileManager if s.data.is_object() => {
                        for (i, row) in crate::linux_integration::ROWS.iter().enumerate() {
                            let enabled = s.data[row.key] == true;
                            add(
                                row.label.into(),
                                Role::Switch,
                                Control::FileManagerSetting(i, !enabled),
                                Some(enabled),
                            );
                        }
                    }
                    Page::RecentlyDeleted if s.data.is_object() => {
                        add(
                            "Keep Deleted Items".into(),
                            Role::TextInput,
                            Control::Retention,
                            None,
                        );
                        add(
                            "Save Retention".into(),
                            Role::Button,
                            Control::SaveRetention,
                            None,
                        );
                        for item in s.data["entries"].as_array().into_iter().flatten() {
                            if let (Some(id), Some(name)) =
                                (item["id"].as_str(), item["name"].as_str())
                            {
                                add(
                                    name.to_string(),
                                    Role::Label,
                                    Control::CopyNotice(id.into()),
                                    None,
                                );
                                if item["managedTransferRetry"] == true {
                                    add(
                                        format!("Try Again · {name}"),
                                        Role::Button,
                                        Control::RetryManagedTransfer(id.into()),
                                        None,
                                    );
                                } else if item["restorable"] == "in-place" {
                                    add(
                                        format!("Restore {name}"),
                                        Role::Button,
                                        Control::RestoreItem(id.into()),
                                        None,
                                    );
                                }
                                if item["held"].is_null() {
                                    add(
                                        format!("Delete {name} Now"),
                                        Role::Button,
                                        Control::DeleteItem(id.into()),
                                        None,
                                    );
                                }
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
                                Role::Switch,
                                Control::SearchMaster(!enabled),
                                Some(enabled),
                            );
                            if enabled {
                                for (label, action) in super::search_page::page_actions(s) {
                                    add(
                                        label.into(),
                                        Role::Button,
                                        Control::SearchFolder(None, action),
                                        None,
                                    );
                                }
                                for folder in super::search_page::folder_rows(s) {
                                    let name = &folder.name;
                                    let description =
                                        folder.details.as_deref().unwrap_or(&folder.status);
                                    let label = format!("{name}, {description}");
                                    add(
                                        label.clone(),
                                        Role::Label,
                                        Control::CopyNotice(label),
                                        None,
                                    );
                                    for (path, reason, action) in folder.files {
                                        add(
                                            format!("{path} · {reason}"),
                                            Role::Button,
                                            Control::SearchFolder(Some(folder.id.clone()), action),
                                            None,
                                        );
                                    }
                                    for (label, action) in folder.actions {
                                        add(
                                            format!("{label}, {name}"),
                                            Role::Button,
                                            Control::SearchFolder(Some(folder.id.clone()), action),
                                            None,
                                        );
                                    }
                                }
                            }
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
                #[cfg(target_os = "linux")]
                if let Some((index, message)) = &s.file_manager_feedback.error
                    && s.page == Page::FileManager
                {
                    let key = platform::id(&("file-manager-error", index));
                    let mut error = Node::new(Role::Alert);
                    error.set_label(message.clone());
                    error.set_live(accesskit::Live::Assertive);
                    nodes.push((key, error));
                    window.push_child(key);
                }
                if let Some(message) = &s.notice {
                    let key = NodeId(3);
                    let mut status = Node::new(Role::Status);
                    status.set_label(message.clone());
                    status.set_live(accesskit::Live::Polite);
                    nodes.push((key, status));
                    window.push_child(key);
                }
                let authority_error = (s.page == Page::Automations)
                    .then(|| s.data["authorityError"].as_str())
                    .flatten();
                if let Some(message) = s.error.as_deref().or(authority_error) {
                    let key = NodeId(2);
                    let mut error = Node::new(Role::Alert);
                    error.set_label(message.to_owned());
                    error.set_live(accesskit::Live::Assertive);
                    nodes.push((key, error));
                    window.push_child(key);
                }
                let mut tabs = Node::new(Role::TabList);
                tabs.set_label("Settings Pages");
                let mut panel = Node::new(Role::TabPanel);
                panel.set_label(s.page.label());
                let close = platform::id(&Control::Close);
                for key in window
                    .children()
                    .iter()
                    .copied()
                    .filter(|key| *key != close)
                {
                    if actions
                        .get(&key)
                        .is_some_and(|act| matches!(act, Control::Page(_)))
                    {
                        tabs.push_child(key);
                    } else {
                        panel.push_child(key);
                    }
                }
                let tabs_id = platform::id("settings-pages");
                let panel_id = platform::id("settings-page-content");
                window.set_children(vec![close, tabs_id, panel_id]);
                nodes.push((tabs_id, tabs));
                nodes.push((panel_id, panel));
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
