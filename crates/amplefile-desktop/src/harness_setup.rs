//! These controls belong to Settings and each code field is bound to a
//! particular vendor operation. The Engine owns the operation across windows.
use super::*;
use amplefile_engine::{
    Harness, HarnessUpdate, InstallOwner, SetupAction, SetupPhase, SetupRequest, SetupState,
};
use gpui::Window;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
pub(super) struct Controls {
    pub(super) states: HashMap<Harness, SetupState>,
    pub(super) submitting: HashSet<Harness>,
    pub(super) codes: HashMap<Harness, Entity<InputState>>,
    poll_generation: u64,
    pub(super) updates: HashMap<Harness, HarnessUpdate>,
    checking: bool,
    check_generation: u64,
}
impl Controls {
    pub fn new(w: &mut Window, cx: &mut Context<Settings>) -> Self {
        let codes = Harness::ALL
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
        Self {
            states: HashMap::new(),
            submitting: HashSet::new(),
            codes,
            poll_generation: 0,
            updates: HashMap::new(),
            checking: false,
            check_generation: 0,
        }
    }
}
pub(super) fn primary_action(models: &HarnessModels) -> Option<(&'static str, SetupAction)> {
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
    pub(super) fn update_button(&self, cx: &Context<Self>) -> Button {
        Button::new("harness-updates")
            .label(if self.setup.checking {
                "Checking for Updates…"
            } else {
                "Check for Updates"
            })
            .disabled(self.setup.checking)
            .on_click(cx.listener(|this, _, _, cx| this.read_updates(true, cx)))
    }
    pub(super) fn read_updates(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if self.setup.checking {
            return;
        }
        self.setup.checking = refresh;
        self.setup.check_generation += 1;
        let generation = self.setup.check_generation;
        let path = self.state.clone();
        let call = cx
            .background_executor()
            .spawn(async move { HostClient::connect(&path)?.harness_updates(refresh) });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                if this.setup.check_generation != generation {
                    return;
                }
                this.setup.checking = false;
                match result {
                    Ok(rows) => {
                        this.setup.updates = rows.into_iter().map(|a| (a.harness, a)).collect()
                    }
                    Err(e) if this.page == Page::Providers => this.error = Some(e.to_string()),
                    _ => (),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn read_setup_states(&mut self, cx: &mut Context<Self>) {
        self.setup.poll_generation += 1;
        let generation = self.setup.poll_generation;
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            loop {
                let path = state.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { HostClient::connect(&path)?.harness_setup_states() })
                    .await;
                let keep = this.update(cx, |this, cx| {
                    if this.page != Page::Providers || this.setup.poll_generation != generation {
                        return false;
                    }
                    match result {
                        Ok(states) => {
                            let active_before = this
                                .setup
                                .states
                                .values()
                                .any(|s| s.phase != SetupPhase::Failed);
                            this.setup.states = states.into_iter().collect();
                            let active = this
                                .setup
                                .states
                                .values()
                                .any(|s| s.phase != SetupPhase::Failed);
                            if active_before && !active {
                                this.load(Page::Providers, true, cx);
                            }
                            cx.notify();
                            active
                        }
                        Err(e) => {
                            this.error = Some(e.to_string());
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
    pub(super) fn request_setup(
        &mut self,
        h: Harness,
        request: SetupRequest,
        cx: &mut Context<Self>,
    ) {
        if !self.setup.submitting.insert(h) {
            return;
        }
        self.error = None;
        let state = self.state.clone();
        let call = cx
            .background_executor()
            .spawn(async move { HostClient::connect(&state)?.harness_setup(h, request) });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.setup.submitting.remove(&h);
                match result {
                    Ok(Some(s)) => {
                        this.setup.states.insert(h, s);
                        this.read_setup_states(cx);
                    }
                    Ok(None) => {
                        this.setup.states.remove(&h);
                        this.load(Page::Providers, true, cx);
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn setup_controls(&self, models: &HarnessModels, cx: &Context<Self>) -> Div {
        let h = models.status.harness;
        let code = self
            .setup
            .codes
            .get(&h)
            .expect("one code field per harness");
        let mut buttons = row();
        if let Some(s) = self
            .setup
            .states
            .get(&h)
            .filter(|s| s.phase != SetupPhase::Failed)
        {
            let id = s.id;
            let text = match (s.action, s.phase) {
                (_, SetupPhase::Waiting) => "Waiting for active work".into(),
                (_, SetupPhase::Code) => "Enter the code from the sign-in page".into(),
                (SetupAction::SignIn, _) => "Waiting for sign-in".into(),
                (SetupAction::Install | SetupAction::Update, _) => s.percent.map_or_else(
                    || "Installing…".to_string(),
                    |p| format!("Installing… {p}%"),
                ),
            };
            let mut content = col().child(note(text));
            if s.phase == SetupPhase::Code {
                let input = code.clone();
                content = content.child(
                    row().child(Input::new(code)).child(
                        Button::new(("submit-code", h as usize))
                            .label("Continue")
                            .on_click(cx.listener(move |this, _, w, cx| {
                                let value = input.read(cx).value().to_string();
                                if value.trim().is_empty() {
                                    return;
                                }
                                input.update(cx, |input, cx| input.set_value("", w, cx));
                                this.request_setup(
                                    h,
                                    SetupRequest::SubmitCode { id, code: value },
                                    cx,
                                );
                            })),
                    ),
                );
            }
            return content.child(
                Button::new(("cancel-setup", h as usize))
                    .compact()
                    .label("Cancel")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.request_setup(h, SetupRequest::Cancel { id }, cx)
                    })),
            );
        }
        let mut area = col();
        if let Some(failed) = self.setup.states.get(&h).and_then(|s| s.error.as_ref()) {
            area = area.child(note(failed.clone()));
        }
        let setup = primary_action(models);
        if let Some((label, what)) = setup {
            buttons = buttons.child(
                Button::new(("setup-harness", h as usize))
                    .compact()
                    .label(label)
                    .disabled(self.setup.submitting.contains(&h))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.request_setup(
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
        if models.status.readiness != HarnessReadiness::NotInstalled
            && let Some(check) = self.setup.updates.get(&h)
        {
            if let Some(version) = check.available_version.clone() {
                buttons = buttons.child(
                    Button::new(("update-harness", h as usize))
                        .compact()
                        .label(format!("Update to {version}"))
                        .disabled(self.setup.submitting.contains(&h))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.request_setup(
                                h,
                                SetupRequest::Update {
                                    version: version.clone(),
                                },
                                cx,
                            )
                        })),
                );
            }
            if let Some(error) = &check.error {
                area = area.child(note(error.clone()));
            } else if let Some(installed) = &check.installed_version {
                let detail = if check.owner == InstallOwner::External {
                    format!("Version {installed} · Updated by its original installer")
                } else if check.available_version.is_none() {
                    format!("Version {installed} · Up to date")
                } else {
                    format!("Installed version {installed}")
                };
                area = area.child(note(detail));
            }
        }
        area.child(buttons)
    }
}
