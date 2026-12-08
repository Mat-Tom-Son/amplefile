#[path = "settings_appearance.rs"]
mod appearance_page;
#[path = "settings_automations.rs"]
mod automations_page;
#[path = "settings_command_line.rs"]
mod command_page;
#[path = "settings_deleted.rs"]
mod deleted_page;
#[path = "harness_setup.rs"]
pub(crate) mod harness_setup;
use crate::appearance::theme::Color;
use crate::controls::Button;
use crate::semantics::{self, Description};
use accesskit::Role;
use harness_setup::ProviderSurface;
#[path = "settings_images.rs"]
mod images;
#[path = "settings_limits.rs"]
mod limits_page;
#[path = "settings_models.rs"]
mod model_page;
#[path = "settings_search.rs"]
pub(super) mod search_page;
#[path = "settings_shell.rs"]
mod shell;
use super::*;
use crate::appearance::{rgb, theme};
use amplefile_engine::{HarnessModels, HarnessReadiness, ModelChoice};
use amplefile_host::{ComputerControlAction, HostClient, ManagementAct, Surface};
#[path = "settings_connect_ai.rs"]
mod connect_ai;
pub(super) use connect_ai::open as connect_your_ai;
#[path = "settings_computer.rs"]
mod computer;
use gpui::{Div, FontWeight, SharedString, div};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{Disableable, Sizable};
use serde_json::Value;
actions!(settings, [OpenSettings, ShowShortcuts, AboutAmpleFile]);
#[derive(Copy, Clone, Eq, PartialEq, Hash)]
pub enum Page {
    Search,
    Appearance,
    ComputerControl,
    Providers,
    Models,
    Automations,
    CommandLine,
    #[cfg(target_os = "linux")]
    FileManager,
    RecentlyDeleted,
    Shortcuts,
    About,
}
impl Page {
    const ALL: &'static [Self] = &[
        Self::Appearance,
        Self::Providers,
        Self::Models,
        Self::ComputerControl,
        Self::Search,
        Self::Automations,
        Self::CommandLine,
        #[cfg(target_os = "linux")]
        Self::FileManager,
        Self::RecentlyDeleted,
        Self::Shortcuts,
        Self::About,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Search => "Search",
            Self::Models => "AI Models",
            Self::ComputerControl => "Computer Control",
            Self::Providers => "AI Providers",
            Self::Automations => "Automations",
            Self::CommandLine => "Command Line",
            #[cfg(target_os = "linux")]
            Self::FileManager => "File Manager",
            Self::RecentlyDeleted => "Recently Deleted",
            Self::Shortcuts => "Shortcut Keys",
            Self::About => "About",
        }
    }

    fn read_failure(self) -> &'static str {
        match self {
            Self::Appearance => "Couldn’t read Appearance settings.",
            Self::Search => "Couldn’t read Search settings.",
            Self::Models => "Couldn’t read AI Models.",
            Self::ComputerControl => "Couldn’t read Computer Control status.",
            Self::Providers => "Couldn’t read AI Agent Apps.",
            Self::Automations => "Couldn’t load Automations.",
            Self::CommandLine => "Couldn’t read Command Line status.",
            #[cfg(target_os = "linux")]
            Self::FileManager => "AmpleFile couldn't read the file manager settings.",
            Self::RecentlyDeleted => "Couldn’t load Recently Deleted.",
            Self::About => "Couldn’t read update status.",
            Self::Shortcuts => "Couldn’t read Shortcut Keys.",
        }
    }
}
pub(crate) struct Settings {
    setup: harness_setup::Controls,
    navigation: shell::Navigation,
    icon_credits: bool,
    limits_open: bool,
    sharing_action: Option<ComputerControlAction>,
    automation_selected: Option<String>,
    automation_list_focus: FocusHandle,
    automation_folder: Option<String>,
    automation_stopping: Option<bool>,
    automation_change: Option<AutomationChange>,
    automation_expanded: std::collections::HashSet<String>,
    show_outside_skill: bool,
    retention_field: Entity<InputState>,
    retention_loaded: Option<u64>,
    images: images::Controls,
    style: appearance_page::Controls,
    focus: FocusHandle,
    pub(super) state: PathBuf,
    #[cfg(target_os = "linux")]
    pub(super) file_manager_feedback: crate::linux_integration::Feedback,
    folder: Option<ConnectedFolder>,
    pub(super) page: Page,
    model_row: Option<usize>,
    model_destination: Option<String>,
    model_destination_focused: bool,
    model_destination_focus: FocusHandle,
    model_rows: Vec<model_page::ModelRow>,
    filter: Entity<InputState>,
    catalog: Vec<HarnessModels>,
    pub(super) data: Value,
    pub(super) busy: bool,
    pub(super) version: u64,
    pub(super) error: Option<String>,
    pub(super) notice: Option<String>,
    pub(super) read_failed: bool,
    pub(super) search_details: std::collections::BTreeSet<String>,
    search_attention: std::collections::HashMap<String, search_page::Attention>,
    search_technical: std::collections::BTreeSet<String>,
}
fn page_panel_id() -> accesskit::NodeId {
    crate::accessibility::id("settings-page-content")
}

fn col() -> Div {
    div().flex().flex_col().gap(px(9.))
}
fn row() -> Div {
    div().flex().items_center().gap(px(7.))
}
pub(super) fn settings_card() -> Div {
    col()
        .gap_0()
        .w_full()
        .rounded(px(9.))
        .border_1()
        .border_color(rgb(Color::CardBorder))
        .bg(rgb(Color::Card))
}
pub(super) fn settings_action(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
) -> Button {
    let label = label.into();
    Button::new(id)
        .accessible_as(accesskit::Role::Button, label.clone())
        .xsmall()
        .min_w(px(96.))
        .h(px(27.))
        .rounded(theme::CONTROL_RADIUS)
        .bg(rgb(Color::Button))
        .border_1()
        .border_color(rgb(Color::Border))
        .child(
            div()
                .line_height(px(16.))
                .text_size(px(crate::appearance::text_size()))
                .child(label),
        )
}
enum AutomationChange {
    EnableProposal(String),
    Enable(String),
    Disable(String),
    Delete(String),
}

impl AutomationChange {
    fn from_act(act: &ManagementAct) -> Option<Self> {
        match act {
            ManagementAct::EnableListedAutomation { file, .. } => {
                Some(Self::EnableProposal(file.clone()))
            }
            ManagementAct::SetAutomationEnabled { id, enabled: true } => {
                Some(Self::Enable(id.clone()))
            }
            ManagementAct::SetAutomationEnabled { id, enabled: false } => {
                Some(Self::Disable(id.clone()))
            }
            ManagementAct::DeleteAutomation { id } => Some(Self::Delete(id.clone())),
            _ => None,
        }
    }

    fn proposal_label(&self, file: &str) -> Option<&'static str> {
        match self {
            Self::EnableProposal(pending) if pending == file => Some("Turning On…"),
            _ => None,
        }
    }

    fn toggle_label(&self, id: &str) -> Option<&'static str> {
        match self {
            Self::Enable(pending) if pending == id => Some("Turning On…"),
            Self::Disable(pending) if pending == id => Some("Turning Off…"),
            _ => None,
        }
    }

    fn delete_label(&self, id: &str) -> Option<&'static str> {
        match self {
            Self::Delete(pending) if pending == id => Some("Deleting…"),
            _ => None,
        }
    }
}

pub(super) fn settings_heading(label: impl Into<gpui::SharedString>) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(crate::appearance::text_size()))
        .child(label.into())
}
pub(super) fn note(s: impl Into<gpui::SharedString>) -> Div {
    div().text_color(rgb(Color::TextMuted)).child(s.into())
}
fn harness_status(readiness: HarnessReadiness) -> &'static str {
    match readiness {
        HarnessReadiness::NotInstalled => "Not Installed",
        HarnessReadiness::Unavailable => "Unavailable",
        HarnessReadiness::Connected => "Connected",
        HarnessReadiness::SignInNeeded => "Sign In Needed",
        HarnessReadiness::ProtocolReady => "Protocol Ready",
    }
}
fn automation_already_on(result: &Value, request: Uuid) -> bool {
    result["alreadyEnabled"] == true
        || result["grants"]
            .as_array()
            .and_then(|rows| rows.last())
            .and_then(|grant| grant["requestId"].as_str())
            .and_then(|id| id.parse::<Uuid>().ok())
            .is_some_and(|id| id != request)
}

fn management_feedback(act: &ManagementAct) -> Option<String> {
    let message = match act {
        ManagementAct::EnableListedAutomation { .. }
        | ManagementAct::SetAutomationEnabled { enabled: true, .. } => "Automation turned on",
        ManagementAct::SetAutomationEnabled { enabled: false, .. } => "Automation turned off",
        ManagementAct::DeleteAutomation { .. } => "Automation deleted",
        ManagementAct::RunAutomation { .. } => "Run Requested",
        ManagementAct::StopAutomation { .. } => "Stopping run",
        ManagementAct::SetRetention { .. } | ManagementAct::SetContinuations { .. } => "Saved",
        ManagementAct::InstallCommandLine { targets } => {
            let command = amplefile_core::identity::CLI_COMMAND;
            let product = "AmpleFile";
            return Some(targets.first().map_or_else(
                || format!("{command} is in Terminal. Open a new window to use it."),
                |id| {
                    let name = if id == "claude" {
                        "Claude Code"
                    } else {
                        "Codex"
                    };
                    format!("{name} can use {product} now.")
                },
            ));
        }
        ManagementAct::RemoveCommandLine { target } => {
            let command = amplefile_core::identity::CLI_COMMAND;
            return Some(target.as_deref().map_or_else(
                || format!("{command} was removed from Terminal."),
                |id| {
                    let name = if id == "claude" {
                        "Claude Code"
                    } else {
                        "Codex"
                    };
                    format!("The {command} skill was removed from {name}.")
                },
            ));
        }
        _ => return None,
    };
    Some(message.into())
}

impl Settings {
    pub(super) fn load(&mut self, page: Page, refresh: bool, cx: &mut Context<Self>) {
        self.automation_stopping = None;
        self.automation_change = None;
        let keep_data = self.page == page;
        if refresh || page != Page::Providers {
            self.setup.refresh_on_return = false;
        }
        self.sharing_action = None;
        self.model_row = None;
        if page != Page::Models {
            self.model_destination = None;
        }
        if self.page != page {
            self.notice = None;
            self.navigation.body.set_offset(gpui::Point::default());
            self.search_details.clear();
            self.search_attention.clear();
            self.search_technical.clear();
        }
        self.read_failed = false;
        self.retention_loaded = None;
        self.page = page;
        self.version += 1;
        let version = self.version;
        self.error = None;
        if !keep_data {
            self.data = Value::Null;
        }
        self.busy = matches!(
            page,
            Page::Search
                | Page::Models
                | Page::Providers
                | Page::ComputerControl
                | Page::CommandLine
                | Page::Automations
                | Page::RecentlyDeleted
        );
        #[cfg(target_os = "linux")]
        let linux = crate::linux_integration::service(cx);
        #[cfg(target_os = "linux")]
        if page == Page::FileManager {
            self.busy = true;
            crate::linux_integration::observe(version, cx);
        }
        cx.notify();
        if page == Page::ComputerControl {
            self.observe_computer(version, cx);
        }
        if page == Page::Providers {
            self.read_setup_states(cx);
            self.read_updates(false, cx);
        }
        if !self.busy {
            return;
        }
        let state = self.state.clone();
        let selected_automation = self.automation_selected.clone();
        let automation_folder = self.automation_folder.clone();
        if page == Page::Automations {
            self.observe_automations(version, cx);
        }
        let read = cx.background_executor().spawn(async move {
            if page == Page::Search {
                return Ok((search_page::read(&state)?, vec![], vec![]));
            }
            #[cfg(target_os = "linux")]
            if page == Page::FileManager {
                return Ok((serde_json::to_value(linux?.status()?)?, vec![], vec![]));
            }
            let client = HostClient::launch(&state)?;
            let mut catalog = vec![];
            let mut model_rows = vec![];
            let data = match page {
                Page::ComputerControl => client.computer_control(ComputerControlAction::Status)?,
                Page::Providers => {
                    catalog = client.model_catalog(refresh)?;
                    images::read(&client)
                }
                Page::Models => {
                    catalog = client.model_catalog(refresh)?;
                    model_rows = model_page::read_rows(&client, &state, &catalog)?;
                    images::read(&client)
                }
                Page::CommandLine => client.management(
                    Uuid::new_v4(),
                    ManagementAct::CommandLineStatus,
                    Surface::MainWindow,
                )?,
                Page::RecentlyDeleted => client.management(
                    Uuid::new_v4(),
                    ManagementAct::ListRecentlyDeleted,
                    Surface::MainWindow,
                )?,
                Page::Automations => {
                    client.automation_settings(selected_automation, automation_folder, true)?
                }
                _ => Value::Null,
            };
            Ok::<_, std::io::Error>((data, catalog, model_rows))
        });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.version != version {
                    return;
                }
                this.busy = false;
                match result {
                    Ok((mut data, catalog, model_rows)) => {
                        if this.page == Page::Automations {
                            this.accept_automation_selection(&data);
                        }
                        if page == Page::Search {
                            search_page::retain_folder_rows(&this.data, &mut data);
                        }
                        if matches!(page, Page::Providers | Page::Models)
                            && data["error"].is_string()
                            && this.data.is_object()
                        {
                            let error = std::mem::take(&mut data["error"]);
                            data = this.data.clone();
                            data["error"] = error;
                        }
                        this.data = data;
                        this.catalog = catalog;
                        this.model_rows = model_rows;
                        if page == Page::Search {
                            search_page::observe_work(this, cx);
                        }
                    }
                    Err(e) => {
                        this.read_failed = true;
                        this.error = Some(format!("{} {e}", page.read_failure()));
                    }
                }
                this.refresh_returned_accounts(cx);
                cx.notify()
            });
        })
        .detach()
    }
    pub(super) fn change(
        &mut self,
        operation: impl FnOnce(HostClient) -> std::io::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.change_with_feedback(move |host| operation(host).map(|_| None), cx);
    }

    fn change_with_feedback(
        &mut self,
        operation: impl FnOnce(HostClient) -> std::io::Result<Option<String>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let version = self.version;
        let state = self.state.clone();
        self.busy = true;
        self.error = None;
        self.notice = None;
        let search_changed = self.page == Page::Search;
        let model_changed = matches!(self.page, Page::Models | Page::Providers);
        let recovery_changed = self.page == Page::RecentlyDeleted;
        let work = cx.background_executor().spawn(async move {
            let notice = operation(HostClient::launch(&state)?)?;
            let registry = if recovery_changed {
                amplefile_core::Registry::load(&state).ok()
            } else {
                None
            };
            Ok::<_, std::io::Error>((notice, registry))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            if model_changed && result.is_ok() {
                let _ = cx.update(crate::models::changed);
            }
            if search_changed && result.is_ok() {
                let _ = cx.update(crate::smart_search::changed);
            }
            if let Ok((_, Some(registry))) = &result {
                let _ = cx
                    .update(|cx| crate::window_book::registrations_changed(registry.folders(), cx));
            }
            let _ = this.update(cx, |this, cx| {
                if this.version != version {
                    return;
                }
                this.sharing_action = None;
                this.busy = false;
                this.automation_stopping = None;
                this.automation_change = None;
                match result {
                    Ok((notice, _)) => {
                        this.notice = notice;
                        this.load(this.page, false, cx);
                    }
                    Err(e) => {
                        this.error = Some(e.to_string());
                        cx.notify()
                    }
                }
            });
        })
        .detach();
        cx.notify()
    }
    fn act(&mut self, act: ManagementAct, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.automation_change = AutomationChange::from_act(&act);
        self.change_with_feedback(
            move |host| {
                let request = Uuid::new_v4();
                let enable = matches!(
                    act,
                    ManagementAct::EnableListedAutomation { .. }
                        | ManagementAct::SetAutomationEnabled { enabled: true, .. }
                );
                let feedback = management_feedback(&act);
                let result = host.management(request, act, Surface::MainWindow)?;
                Ok(if enable && automation_already_on(&result, request) {
                    Some("Automation is already on".into())
                } else {
                    feedback
                })
            },
            cx,
        );
    }
    fn providers(&self, cx: &Context<Self>) -> Div {
        let mut section = col().gap(px(8.)).child(
            row()
                .justify_between()
                .child(
                    Description::new("agent-apps-heading", Role::Heading, "AI Agent Apps")
                        .wrap(settings_heading("AI Agent Apps")),
                )
                .child(self.update_button(cx)),
        );
        if self.catalog.is_empty() {
            section = section.child(note(if self.busy {
                "Checking AI Agent Apps…"
            } else {
                "No AI agent apps found."
            }));
        } else {
            let mut list = settings_card().overflow_hidden();
            for h in self.catalog.iter().filter(|h| !harness_setup::other(h)) {
                list = list.child(self.setup_controls(h, cx));
            }
            if let Some(pi) = self.catalog.iter().find(|h| harness_setup::other(h)) {
                list = list.child(
                    Button::new("other-agent-apps")
                        .ghost()
                        .xsmall()
                        .h(px(34.))
                        .px(px(14.))
                        .justify_start()
                        .accessible_as(Role::Button, "Other AI Agent Apps")
                        .accessible_properties({
                            let open = self.setup.other_open;
                            move |node| node.set_expanded(open)
                        })
                        .child(div().text_size(px(13.)).child(if self.setup.other_open {
                            "⌄   Other AI Agent Apps"
                        } else {
                            "›   Other AI Agent Apps"
                        }))
                        .on_click(cx.listener(|s, _, _, cx| s.toggle_other_apps(cx))),
                );
                if self.setup.other_open {
                    list = list.child(self.setup_controls(pi, cx));
                }
            }
            section = section.child(list);
        }
        col()
            .gap(px(20.))
            .child(section)
            .child(self.image_providers(cx))
    }
}
impl Render for Settings {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.page == Page::Appearance
            && self.style.preset_revision != crate::appearance::preset_revision()
        {
            self.reload_presets();
        }
        let width = (f32::from(w.viewport_size().width) - 48.).min(theme::SETTINGS_WIDTH);
        let narrow = width < 700.;
        self.update_navigation_layout(w, cx);
        let nav = self.navigation(narrow, cx);
        let inner = match self.page {
            Page::Models => self.model(width - if narrow { 48. } else { 244. }, cx),
            Page::Providers => self.providers(cx),
            Page::ComputerControl => self.computer(cx),
            Page::Appearance => self.appearance(cx),
            Page::Search => search_page::render(self, cx),
            Page::CommandLine => self.command_line(cx),
            Page::Automations => self.automations(width - if narrow { 48. } else { 244. }, cx),
            #[cfg(target_os = "linux")]
            Page::FileManager => crate::linux_integration::render(self, cx),
            Page::RecentlyDeleted => self.recently_deleted(w, cx),
            Page::About => self.about(cx),
            Page::Shortcuts => self.shortcuts(cx),
        };
        use gpui::AnimationExt;
        let inner = if crate::appearance::reduce_motion() {
            inner.into_any_element()
        } else {
            inner
                .with_animation(
                    ("settings-page-enter", self.page as usize),
                    crate::motion::settings_page(),
                    |page, progress| {
                        page.relative()
                            .top(px(4. * (1. - progress)))
                            .opacity(progress)
                    },
                )
                .into_any_element()
        };
        let content = self.content(narrow, inner, cx);
        div()
            .size_full()
            .flex()
            .when(narrow, |d| d.flex_col())
            .bg(rgb(Color::Panel))
            .rounded(theme::DIALOG_RADIUS)
            .text_color(rgb(Color::Text))
            .text_size(px(crate::appearance::text_size()))
            .font_family(crate::appearance::interface_family())
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|s, event: &gpui::KeyDownEvent, w, cx| {
                if event.keystroke.key == "escape" {
                    if s.model_row.take().is_some() {
                        s.focus.focus(w);
                        cx.notify();
                    } else {
                        crate::dialog::close(w, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .on_action(|_: &crate::tabs::CloseTab, w, cx| crate::dialog::close(w, cx))
            .child(nav)
            .child(content)
    }
}
pub fn open(state: PathBuf, folder: Option<ConnectedFolder>, page: Page, cx: &mut App) {
    open_destination(state, folder, page, None, cx);
}

pub fn open_destination(
    state: PathBuf,
    folder: Option<ConnectedFolder>,
    page: Page,
    model_scope: Option<String>,
    cx: &mut App,
) {
    let active = cx.active_window();
    open_from(active, state, folder, page, model_scope, cx);
}

#[derive(Debug, PartialEq, Eq)]
enum SettingsWindow<H> {
    File(H),
    Restore,
}

fn settings_window<H>(requesting: Option<H>, front: Option<H>) -> SettingsWindow<H> {
    requesting
        .or(front)
        .map_or(SettingsWindow::Restore, SettingsWindow::File)
}

pub(super) fn open_from(
    active: Option<gpui::AnyWindowHandle>,
    state: PathBuf,
    folder: Option<ConnectedFolder>,
    page: Page,
    model_scope: Option<String>,
    cx: &mut App,
) {
    with_file_window(active, cx, move |w, cx| {
        open_in(state, folder, page, model_scope, w, cx);
    });
}

pub(super) fn connect_from_agent(w: &Window, cx: &mut App) {
    with_file_window(Some(w.window_handle()), cx, |w, cx| {
        if let Ok(tabs) = Root::read(w, cx)
            .view()
            .clone()
            .downcast::<crate::tabs::FileTabs>()
            && let Some(view) = tabs.read(cx).front_view()
        {
            view.update(cx, |owner, cx| connect_your_ai(owner, w, cx));
        }
    });
}

fn with_file_window(
    active: Option<gpui::AnyWindowHandle>,
    cx: &mut App,
    open: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    // Dispatch after the originating control finishes updating its view.
    cx.defer(move |cx| {
        let requesting_file_window = active.filter(|handle| {
            handle
                .update(cx, |_, w, cx| crate::dialog::can_show(w, cx))
                .unwrap_or(false)
        });
        let target =
            match settings_window(requesting_file_window, crate::window_book::front_window(cx)) {
                SettingsWindow::File(window) => Some(window),
                SettingsWindow::Restore => crate::window_book::ensure_front_window(cx),
            };
        if let Some(window) = target {
            let opened = window
                .update(cx, |_, w, cx| {
                    if crate::dialog::can_show(w, cx) {
                        w.activate_window();
                        open(w, cx);
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if opened && let Some(origin) = active.filter(|origin| *origin != window) {
                crate::agent::dismiss(origin, cx);
            }
        }
    });
}

fn open_in(
    state: PathBuf,
    folder: Option<ConnectedFolder>,
    page: Page,
    model_scope: Option<String>,
    w: &mut Window,
    cx: &mut App,
) {
    if let Some(view) = crate::dialog::settings(w, cx) {
        view.update(cx, |s, cx| {
            s.folder = folder;
            s.select_page(page, w, cx);
            s.model_destination = model_scope;
            s.model_destination_focused = false;
        });
        return;
    }
    let view = cx.new(|cx| {
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("Search Models"));
        cx.subscribe(&input, |_, _, e, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify()
            }
        })
        .detach();
        let retention_field = cx.new(|cx| InputState::new(w, cx).placeholder("1–365"));
        cx.subscribe(&retention_field, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify()
            }
        })
        .detach();
        let focus = cx.focus_handle();
        let view = Settings {
            navigation: shell::Navigation::new(cx),
            icon_credits: false,
            setup: harness_setup::Controls::new(w, cx),
            limits_open: false,
            sharing_action: None,
            automation_selected: None,
            automation_list_focus: cx.focus_handle(),
            automation_folder: None,
            automation_stopping: None,
            automation_change: None,
            automation_expanded: Default::default(),
            show_outside_skill: false,
            retention_field,
            retention_loaded: None,
            images: images::Controls::new(w, cx),
            style: appearance_page::Controls::new(&state, w, cx),
            focus,
            state,
            model_row: None,
            model_destination: None,
            model_destination_focused: false,
            model_destination_focus: cx.focus_handle(),
            model_rows: vec![],
            #[cfg(target_os = "linux")]
            file_manager_feedback: Default::default(),
            folder,
            page,
            filter: input,
            catalog: vec![],
            data: Value::Null,
            busy: false,
            version: 0,
            error: None,
            notice: None,
            read_failed: false,
            search_details: Default::default(),
            search_attention: Default::default(),
            search_technical: Default::default(),
        };
        cx.observe_global::<crate::smart_search::SearchPreferencesChanged>(
            |s: &mut Settings, cx| {
                if s.page == Page::Search && !s.busy {
                    s.load(Page::Search, false, cx);
                }
            },
        )
        .detach();
        cx.observe_window_activation(w, |settings, w, cx| {
            if w.is_window_active() {
                crate::appearance::refresh_saved(&settings.state, cx);
                #[cfg(target_os = "macos")]
                crate::appearance::refresh_device(cx);
                if settings.page == Page::Providers {
                    settings.setup.refresh_on_return = true;
                    settings.refresh_returned_accounts(cx);
                }
            }
        })
        .detach();
        view
    });
    crate::dialog::FileDialog::new("Settings", {
        let view = view.clone();
        move || view.clone()
    })
    .surface(theme::SETTINGS_WIDTH, theme::SETTINGS_HEIGHT)
    .settings(view.clone())
    .show(w, cx);
    w.defer(cx, move |w, cx| {
        view.update(cx, |s, cx| {
            s.select_page(page, w, cx);
            s.model_destination = model_scope;
            s.model_destination_focused = false;
        });
    });
}

#[cfg(test)]
#[path = "settings_string_contract.rs"]
mod string_contract;

#[cfg(test)]
mod window_tests {
    use super::{AutomationChange, ManagementAct, SettingsWindow, settings_window};

    #[test]
    fn a_pending_proposal_does_not_change_another_proposal_or_the_inspector_button() {
        let act = ManagementAct::EnableListedAutomation {
            file: "inbox.json".into(),
            digest: "fixture".into(),
        };
        let pending = AutomationChange::from_act(&act).expect("the proposal is pending");
        assert_eq!(pending.proposal_label("inbox.json"), Some("Turning On…"));
        assert_eq!(pending.proposal_label("archive.json"), None);
        assert_eq!(pending.toggle_label("inbox.json"), None);
    }

    #[test]
    fn settings_prefers_its_file_window_then_the_front_or_restored_file_window() {
        assert_eq!(settings_window(Some(1), Some(2)), SettingsWindow::File(1));
        assert_eq!(settings_window(None, Some(2)), SettingsWindow::File(2));
        assert_eq!(settings_window::<u8>(None, None), SettingsWindow::Restore);
    }
}
