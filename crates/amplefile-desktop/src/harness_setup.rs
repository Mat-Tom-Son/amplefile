//! Settings and the tour share the harness actions. Each code field is bound to a
//! particular vendor operation. The Engine owns the operation across windows.
use super::*;
use crate::appearance::theme::Color;
use amplefile_engine::{
    Harness, HarnessUpdate, InstallOwner, SetupAction, SetupPhase, SetupRequest, SetupState,
};
use gpui::Window;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
#[derive(Default)]
struct TerminalCommand {
    action: Option<SetupAction>,
    text: Option<String>,
    expanded: bool,
    copied: bool,
    opened: bool,
}
fn uses_terminal(harness: Harness, action: SetupAction) -> bool {
    matches!(
        (harness, action),
        (
            Harness::ClaudeCode,
            SetupAction::Install | SetupAction::SignIn | SetupAction::Update
        ) | (Harness::Pi | Harness::Copilot, SetupAction::SignIn)
    )
}
pub(crate) struct Controls {
    pub(crate) states: HashMap<Harness, SetupState>,
    pub(crate) submitting: HashSet<Harness>,
    pub(crate) codes: HashMap<Harness, Entity<InputState>>,
    window: gpui::AnyWindowHandle,
    poll_generation: u64,
    pub(crate) updates: HashMap<Harness, HarnessUpdate>,
    pub(crate) other_open: bool,
    pub(super) refresh_on_return: bool,
    terminal: HashMap<Harness, TerminalCommand>,
    checking: bool,
    check_generation: u64,
}
impl Controls {
    pub fn new<T: ProviderSurface>(w: &mut Window, cx: &mut Context<T>) -> Self {
        let codes: HashMap<Harness, Entity<InputState>> = Harness::ALL
            .into_iter()
            .map(|h| {
                (
                    h,
                    cx.new(|cx| {
                        InputState::new(w, cx)
                            .placeholder("Sign-in code")
                            .masked(true)
                    }),
                )
            })
            .collect();
        for (h, field) in &codes {
            let h = *h;
            cx.subscribe_in(field, w, move |s, _, event, w, cx| match event {
                InputEvent::PressEnter { secondary: false } => {
                    if let Some(id) = s.provider_controls().states.get(&h).map(|op| op.id) {
                        s.submit_provider_code(h, id, w, cx);
                    }
                }
                InputEvent::Change => cx.notify(),
                _ => (),
            })
            .detach();
        }
        Self {
            codes,
            ..Self::empty(w)
        }
    }

    pub(crate) fn empty(w: &Window) -> Self {
        Self {
            states: HashMap::new(),
            submitting: HashSet::new(),
            codes: HashMap::new(),
            window: w.window_handle(),
            poll_generation: 0,
            updates: HashMap::new(),
            other_open: false,
            refresh_on_return: false,
            terminal: HashMap::new(),
            checking: false,
            check_generation: 0,
        }
    }
}
pub(crate) fn primary_action(models: &HarnessModels) -> Option<(&'static str, SetupAction)> {
    match models.status.readiness {
        HarnessReadiness::NotInstalled => Some(("Install", SetupAction::Install)),
        HarnessReadiness::SignInNeeded => Some(("Sign In", SetupAction::SignIn)),
        HarnessReadiness::Unavailable | HarnessReadiness::ProtocolReady
            if models.models.is_empty() =>
        {
            Some(("Set Up", SetupAction::SignIn))
        }
        _ => None,
    }
}
impl Settings {
    pub(super) fn refresh_returned_accounts(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::Providers
            && self.setup.refresh_on_return
            && !self.busy
            && !self.images.saving
        {
            self.load(Page::Providers, true, cx);
        }
    }
}

pub(crate) trait ProviderSurface: Sized + 'static {
    fn provider_controls(&self) -> &Controls;
    fn provider_controls_mut(&mut self) -> &mut Controls;
    fn provider_state(&self) -> &Path;
    fn provider_error(&mut self, error: Option<String>);
    fn provider_busy(&self) -> bool;
    fn on_provider_surface(&self) -> bool;
    fn refresh_providers(&mut self, cx: &mut Context<Self>);
    fn compact_providers(&self) -> bool {
        false
    }
    fn update_button(&self, cx: &Context<Self>) -> Button {
        Button::new("harness-updates")
            .accessible_as(accesskit::Role::Button, "Check Again")
            .ghost()
            .xsmall()
            .h(px(20.))
            .child(
                note(if self.provider_controls().checking {
                    "Checking…"
                } else {
                    "Check Again"
                })
                .text_size(px(crate::appearance::text_size() - 1.)),
            )
            .disabled(self.provider_controls().checking || self.provider_busy())
            .on_click(cx.listener(|this, _, _, cx| this.check_providers(cx)))
    }
    fn check_providers(&mut self, cx: &mut Context<Self>) {
        if self.provider_busy() || self.provider_controls().checking {
            return;
        }
        self.refresh_providers(cx);
        self.read_updates(true, cx);
    }
    fn read_updates(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if self.provider_controls().checking {
            return;
        }
        self.provider_controls_mut().checking = refresh;
        self.provider_controls_mut().check_generation += 1;
        let generation = self.provider_controls().check_generation;
        let path = self.provider_state().to_owned();
        let call = cx
            .background_executor()
            .spawn(async move { HostClient::connect(&path)?.harness_updates(refresh) });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                if this.provider_controls().check_generation != generation {
                    return;
                }
                this.provider_controls_mut().checking = false;
                match result {
                    Ok(rows) => {
                        this.provider_controls_mut().updates =
                            rows.into_iter().map(|a| (a.harness, a)).collect()
                    }
                    Err(e) if this.on_provider_surface() => {
                        this.provider_error(Some(format!("Couldn’t read update status. {e}")))
                    }
                    _ => (),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn replace_setup_states(
        &mut self,
        states: HashMap<Harness, SetupState>,
        cx: &mut Context<Self>,
    ) {
        let new_code = |s: &SetupState| (s.phase == SetupPhase::Code).then_some(s.id);
        let fields = self
            .provider_controls()
            .codes
            .iter()
            .filter(|(h, _)| {
                self.provider_controls().states.get(h).and_then(new_code)
                    != states.get(h).and_then(new_code)
            })
            .map(|(_, field)| field.clone())
            .collect::<Vec<_>>();
        self.provider_controls_mut().states = states;
        if !fields.is_empty() {
            let window = self.provider_controls().window;
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, w, cx| {
                    for field in fields {
                        field.update(cx, |f, cx| f.set_value("", w, cx));
                    }
                });
            });
        }
    }
    fn read_setup_states(&mut self, cx: &mut Context<Self>) {
        self.provider_controls_mut().poll_generation += 1;
        let generation = self.provider_controls().poll_generation;
        let state = self.provider_state().to_owned();
        cx.spawn(async move |this, cx| {
            loop {
                let path = state.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { HostClient::connect(&path)?.harness_setup_states() })
                    .await;
                let keep = this.update(cx, |this, cx| {
                    if !this.on_provider_surface()
                        || this.provider_controls().poll_generation != generation
                    {
                        return false;
                    }
                    match result {
                        Ok(states) => {
                            let active_before = this
                                .provider_controls()
                                .states
                                .values()
                                .any(|s| s.phase != SetupPhase::Failed);
                            this.replace_setup_states(states.into_iter().collect(), cx);
                            let active = this
                                .provider_controls()
                                .states
                                .values()
                                .any(|s| s.phase != SetupPhase::Failed);
                            if active_before && !active {
                                this.refresh_providers(cx);
                            }
                            cx.notify();
                            active
                        }
                        Err(e) => {
                            this.provider_error(Some(format!("Couldn’t read update status. {e}")));
                            cx.notify();
                            false
                        }
                    }
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
            }
        })
        .detach();
    }
    fn terminal_command(
        &mut self,
        h: Harness,
        action: SetupAction,
        copy: bool,
        cx: &mut Context<Self>,
    ) {
        let terminal = self.provider_controls_mut().terminal.entry(h).or_default();
        if terminal.action != Some(action) {
            *terminal = TerminalCommand {
                action: Some(action),
                ..Default::default()
            };
        }
        if !copy {
            terminal.expanded = !terminal.expanded;
            if !terminal.expanded {
                cx.notify();
                return;
            }
        }
        let state = self.provider_state().to_owned();
        let read = cx
            .background_executor()
            .spawn(async move { HostClient::launch(&state)?.terminal_setup_command(h, action) });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |s, cx| {
                let Some(terminal) = s.provider_controls_mut().terminal.get_mut(&h) else {
                    return;
                };
                if terminal.action != Some(action) {
                    return;
                }
                match result {
                    Ok(text) => {
                        if copy {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                            terminal.copied = true;
                        }
                        terminal.text = Some(text);
                    }
                    Err(error) => s.provider_error(Some(error.to_string())),
                }
                cx.notify();
            });
            if copy {
                cx.background_executor()
                    .timer(Duration::from_millis(1800))
                    .await;
                let _ = this.update(cx, |s, cx| {
                    if let Some(terminal) = s.provider_controls_mut().terminal.get_mut(&h)
                        && terminal.action == Some(action)
                    {
                        terminal.copied = false;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }
    fn request_setup(&mut self, h: Harness, request: SetupRequest, cx: &mut Context<Self>) {
        if !self.provider_controls_mut().submitting.insert(h) {
            return;
        }
        self.provider_error(None);
        let action = match request {
            SetupRequest::Install => Some(SetupAction::Install),
            SetupRequest::SignIn => Some(SetupAction::SignIn),
            SetupRequest::Update { .. } => Some(SetupAction::Update),
            _ => None,
        };
        let state = self.provider_state().to_owned();
        let call = cx
            .background_executor()
            .spawn(async move { HostClient::connect(&state)?.harness_setup(h, request) });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.provider_controls_mut().submitting.remove(&h);
                match result {
                    Ok(Some(s)) => {
                        let mut current = this.provider_controls().states.clone();
                        current.insert(h, s);
                        this.replace_setup_states(current, cx);
                        this.read_setup_states(cx);
                    }
                    Ok(None) => {
                        if let Some(action) = action.filter(|a| uses_terminal(h, *a)) {
                            let terminal =
                                this.provider_controls_mut().terminal.entry(h).or_default();
                            terminal.action = Some(action);
                            terminal.opened = true;
                        }
                        let mut current = this.provider_controls().states.clone();
                        current.remove(&h);
                        this.replace_setup_states(current, cx);
                        if this.on_provider_surface() {
                            this.refresh_providers(cx);
                        }
                    }
                    Err(e) => {
                        this.provider_error(Some(format!("Couldn’t read update status. {e}")))
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    fn toggle_other_apps(&mut self, cx: &mut Context<Self>) {
        self.provider_controls_mut().other_open = !self.provider_controls().other_open;
        cx.notify();
    }

    fn provider_action(
        &self,
        id: impl Into<gpui::ElementId>,
        label: impl Into<gpui::SharedString>,
    ) -> Button {
        let b = settings_action(id, label);
        if self.compact_providers() {
            b.min_w(px(76.)).h(px(27.))
        } else {
            b
        }
    }
    fn setup_controls(&self, models: &HarnessModels, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let h = models.status.harness;
        let current = self.provider_controls().states.get(&h);
        let active = current.filter(|op| op.phase != SetupPhase::Failed);
        let disabled = self.provider_controls().submitting.contains(&h);
        let update = self.provider_controls().updates.get(&h);
        let installed = update.and_then(|u| u.installed_version.as_deref());
        let mut actions = row().gap(px(5.)).flex_shrink_0();
        if let Some(op) = active {
            let id = op.id;
            actions = actions.child(
                self.provider_action(("cancel-setup", h as usize), "Cancel")
                    .disabled(disabled)
                    .accessible_as(accesskit::Role::Button, format!("Cancel {}", h.label()))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.request_setup(h, SetupRequest::Cancel { id }, cx)
                    })),
            );
        } else {
            if let Some((label, what)) = primary_action(models) {
                let retry =
                    current.is_some_and(|op| op.phase == SetupPhase::Failed && op.action == what);
                actions = actions.child(
                    self.provider_action(
                        ("setup-harness", h as usize),
                        if retry { "Try Again" } else { label },
                    )
                    .disabled(disabled)
                    .accessible_as(
                        accesskit::Role::Button,
                        format!("{} {}", if retry { "Try Again" } else { label }, h.label()),
                    )
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.request_setup(
                            h,
                            if what == SetupAction::Install {
                                SetupRequest::Install
                            } else {
                                SetupRequest::SignIn
                            },
                            cx,
                        )
                    })),
                );
            }
            if let Some(version) = update.and_then(|u| u.available_version.clone()) {
                let retry = current.is_some_and(|op| {
                    op.phase == SetupPhase::Failed && op.action == SetupAction::Update
                });
                actions = actions.child(
                    self.provider_action(
                        ("update-harness", h as usize),
                        if retry { "Try Again" } else { "Update" },
                    )
                    .tooltip(format!("Version {version} is available."))
                    .disabled(disabled)
                    .accessible_as(accesskit::Role::Button, format!("Update {}", h.label()))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.request_setup(
                            h,
                            SetupRequest::Update {
                                version: version.clone(),
                            },
                            cx,
                        )
                    })),
                );
            }
        }
        let detail = if h == Harness::Codex
            && (models.status.readiness == HarnessReadiness::SignInNeeded
                || active.is_some_and(|op| op.action == SetupAction::SignIn))
        {
            "OpenAI’s sign-in page lists AmpleFile Engine, which connects Codex to your ChatGPT plan."
        } else {
            account(h)
        };
        let mut result = provider_row_layout(
            h.label(),
            detail,
            self.provider_status(models),
            models.ready() && active.is_none(),
            actions,
            self.compact_providers(),
        );
        if let Some((_, action)) = primary_action(models).filter(|(_, a)| uses_terminal(h, *a)) {
            let terminal = self
                .provider_controls()
                .terminal
                .get(&h)
                .filter(|saved| saved.action == Some(action));
            result = result.child(
                row()
                    .gap_2()
                    .child(
                        Button::new(("copy-terminal-command", h as usize))
                            .compact()
                            .label(if terminal.is_some_and(|saved| saved.copied) {
                                "Copied"
                            } else {
                                "Copy"
                            })
                            .tooltip(format!("Copy {} Command", h.label()))
                            .accessible()
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.terminal_command(h, action, true, cx)
                            })),
                    )
                    .child(
                        Button::new(("show-terminal-command", h as usize))
                            .compact()
                            .ghost()
                            .label(if terminal.is_some_and(|saved| saved.expanded) {
                                "Hide Command"
                            } else {
                                "Show Command"
                            })
                            .accessible()
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.terminal_command(h, action, false, cx)
                            })),
                    ),
            );
            if let Some(terminal) = terminal {
                if terminal.opened {
                    result = result.child(note("Continue in Terminal."));
                }
                if terminal.expanded
                    && let Some(text) = &terminal.text
                {
                    result = result.child(
                        div()
                            .font_family(crate::appearance::code_family())
                            .child(text.clone()),
                    );
                }
            }
        }
        if let Some(op) = active.filter(|op| op.phase == SetupPhase::Code)
            && let Some(code) = self.provider_controls().codes.get(&h)
        {
            let id = op.id;
            result = result.child(
                col()
                    .gap(px(4.))
                    .child(note("Code or full URL from the Antigravity sign-in page"))
                    .child(
                        row()
                            .child(
                                div().flex_1().min_w_0().child(
                                    crate::semantics::input(
                                        ("provider-sign-in-code", h as usize),
                                        format!("Sign-in code for {}", h.label()),
                                        code,
                                        cx,
                                        Input::new(code),
                                    )
                                    .properties(|node| {
                                        node.set_role(accesskit::Role::PasswordInput);
                                        node.clear_value();
                                    }),
                                ),
                            )
                            .child(
                                self.provider_action(("submit-code", h as usize), "Submit Code")
                                    .disabled(disabled || code.read(cx).value().trim().is_empty())
                                    .accessible_as(
                                        accesskit::Role::Button,
                                        format!("Submit Code for {}", h.label()),
                                    )
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.submit_provider_code(h, id, w, cx)
                                    })),
                            ),
                    ),
            );
        }
        if let Some(op) = current.filter(|op| op.phase == SetupPhase::Failed) {
            let message = match op.action {
                SetupAction::Install => "Installation failed. Try again.",
                SetupAction::SignIn => "Sign-in did not complete. Try again.",
                SetupAction::Update => "The update failed. Try again.",
            };
            result = result.child(note(message).text_color(rgb(Color::DangerText)));
        }
        if update.is_some_and(|u| u.error.is_some()) {
            result = result.child(note("Couldn’t check for an update."));
        }
        let result = result.id(("provider-row", h as usize));
        if let Some(version) = installed {
            let detail = if update.is_some_and(|u| u.owner == InstallOwner::External) {
                format!("Version {version} · Updated by its original installer")
            } else {
                format!("Version {version}")
            };
            return result.tooltip(move |w, cx| {
                gpui_component::tooltip::Tooltip::new(detail.clone()).build(w, cx)
            });
        }
        result
    }

    fn provider_status(&self, model: &HarnessModels) -> String {
        if let Some(op) = self
            .provider_controls()
            .states
            .get(&model.status.harness)
            .filter(|op| op.phase != SetupPhase::Failed)
        {
            return match (op.action, op.phase) {
                (SetupAction::Update, SetupPhase::Waiting) => {
                    format!("Waiting to Update {}…", model.status.harness.label())
                }
                (_, SetupPhase::Waiting) => "Waiting for active work".into(),
                (SetupAction::SignIn, _) => "Signing in…".into(),
                (action, _) => {
                    let verb = if action == SetupAction::Update {
                        "Updating…"
                    } else {
                        "Installing…"
                    };
                    op.percent
                        .map_or_else(|| verb.to_string(), |p| format!("{verb} {p}%"))
                }
            };
        }
        if model.ready() {
            return "Ready".into();
        }
        match model.status.readiness {
            HarnessReadiness::SignInNeeded | HarnessReadiness::NotInstalled => {
                harness_status(model.status.readiness).into()
            }
            _ => "Not Ready".into(),
        }
    }

    fn submit_provider_code(
        &mut self,
        h: Harness,
        id: Uuid,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .provider_controls()
            .states
            .get(&h)
            .is_some_and(|op| op.id == id && op.phase == SetupPhase::Code)
        {
            return;
        }
        let Some(input) = self.provider_controls().codes.get(&h) else {
            return;
        };
        let code = input.read(cx).value().trim().to_string();
        if code.is_empty() {
            return;
        }
        input.update(cx, |field, cx| field.set_value("", w, cx));
        self.request_setup(h, SetupRequest::SubmitCode { id, code }, cx);
    }
}

impl ProviderSurface for Settings {
    fn provider_controls(&self) -> &Controls {
        &self.setup
    }
    fn provider_controls_mut(&mut self) -> &mut Controls {
        &mut self.setup
    }
    fn provider_state(&self) -> &Path {
        &self.state
    }
    fn provider_error(&mut self, error: Option<String>) {
        self.error = error;
    }
    fn provider_busy(&self) -> bool {
        self.busy || self.images.saving
    }
    fn on_provider_surface(&self) -> bool {
        self.page == Page::Providers
    }
    fn refresh_providers(&mut self, cx: &mut Context<Self>) {
        self.load(Page::Providers, true, cx);
    }
}

pub(crate) fn other(h: &HarnessModels) -> bool {
    h.status.harness == Harness::Pi && h.status.readiness == HarnessReadiness::NotInstalled
}
pub(super) fn account(h: Harness) -> &'static str {
    match h {
        Harness::ClaudeCode => "Uses a Claude account.",
        Harness::Codex => "Uses a ChatGPT account.",
        Harness::Antigravity => "Uses a Google account.",
        Harness::Copilot => "Uses a GitHub account with Copilot.",
        Harness::Pi => "Uses your model provider’s API key or sign-in.",
    }
}

pub(super) fn provider_row(
    name: impl Into<gpui::SharedString>,
    detail: &str,
    status: String,
    ready: bool,
    actions: Div,
) -> Div {
    provider_row_layout(name, detail, status, ready, actions, false)
}
fn provider_row_layout(
    name: impl Into<gpui::SharedString>,
    detail: &str,
    status: String,
    ready: bool,
    actions: Div,
    compact: bool,
) -> Div {
    let name = name.into();
    let status_id = SharedString::from(format!("provider-status-{name}"));
    let summary = format!("{name}, {status}");
    if compact {
        let short = match name.as_ref() {
            "Claude Code" => "Claude account",
            "Codex" => "ChatGPT account",
            "Antigravity" => "Google account",
            "GitHub Copilot" => "GitHub account",
            "Pi" => "API key or sign-in",
            _ => detail,
        };
        return col()
            .gap_0()
            .border_b_1()
            .border_color(crate::appearance::rgb(Color::Border))
            .child(
                row()
                    .gap(px(7.))
                    .px(px(8.))
                    .min_h(px(37.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(crate::appearance::rgb(Color::TextMuted))
                            .text_size(px(12.))
                            .child(short.to_owned()),
                    )
                    .child(crate::semantics::text(
                        status_id,
                        summary,
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.))
                            .text_color(rgb(if ready {
                                Color::SuccessText
                            } else {
                                Color::TextMuted
                            }))
                            .child(status),
                    ))
                    .child(actions.min_w(px(76.)).justify_end()),
            );
    }
    col()
        .gap(px(6.))
        .px(px(14.))
        .py(px(9.))
        .line_height(px(crate::appearance::text_size() + 4.))
        .border_b_1()
        .border_color(crate::appearance::rgb(Color::Border))
        .child(
            row()
                .gap(px(12.))
                .child(
                    col()
                        .gap(px(1.))
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .text_size(px(crate::appearance::text_size()))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        )
                        .child(
                            note(detail.to_owned())
                                .text_size(px(crate::appearance::text_size() - 1.)),
                        ),
                )
                .child(crate::semantics::text(
                    status_id,
                    summary,
                    note(status)
                        .flex_shrink_0()
                        .text_size(px(crate::appearance::text_size() - 1.))
                        .when(ready, |v| v.text_color(rgb(Color::SuccessText))),
                ))
                .child(actions.min_w(px(96.)).justify_end()),
        )
}
