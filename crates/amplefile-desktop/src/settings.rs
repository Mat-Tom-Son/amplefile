use super::*;
use amplefile_engine::{HarnessModels, HarnessReadiness, ModelChoice};
use amplefile_host::{HostClient, ManagementAct, Surface};
use gpui::{Div, FontWeight, div, rgb};
use gpui_component::{
    button::Button,
    input::{Input, InputEvent, InputState},
};
use serde_json::Value;
actions!(settings, [OpenSettings, ShowShortcuts, AboutAmpleFile]);
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum Page {
    Models,
    Automations,
    CommandLine,
    Shortcuts,
    About,
}
impl Page {
    fn label(self) -> &'static str {
        match self {
            Self::Models => "AI Models",
            Self::Automations => "Automations",
            Self::CommandLine => "Command Line",
            Self::Shortcuts => "Shortcut Keys",
            Self::About => "About",
        }
    }
}
struct Settings {
    state: PathBuf,
    folder: Option<ConnectedFolder>,
    page: Page,
    agent: bool,
    filter: Entity<InputState>,
    catalog: Vec<HarnessModels>,
    choice: Option<ModelChoice>,
    data: Value,
    busy: bool,
    version: u64,
    error: Option<String>,
}
fn col() -> Div {
    div().flex().flex_col().gap(px(9.))
}
fn row() -> Div {
    div().flex().items_center().gap(px(7.))
}
fn note(s: impl Into<gpui::SharedString>) -> Div {
    div().text_color(rgb(0xaaaab2)).child(s.into())
}
impl Settings {
    fn scope(&self) -> String {
        if self.agent {
            "amplefile-agent".into()
        } else {
            self.folder
                .as_ref()
                .map_or_else(|| "amplefile-agent".into(), |f| f.id.clone())
        }
    }
    fn load(&mut self, page: Page, refresh: bool, cx: &mut Context<Self>) {
        self.page = page;
        self.version += 1;
        let version = self.version;
        self.error = None;
        self.data = Value::Null;
        self.busy = matches!(page, Page::Models | Page::CommandLine | Page::Automations);
        cx.notify();
        if !self.busy {
            return;
        }
        let state = self.state.clone();
        let scope = self.scope();
        let read = cx.background_executor().spawn(async move {
            let client = HostClient::launch(&state)?;
            let mut catalog = vec![];
            let mut choice = None;
            let data = match page {
                Page::Models => {
                    catalog = client.model_catalog(refresh)?;
                    choice = Some(client.resolve_model(Some(&scope), None)?);
                    Value::Null
                }
                Page::CommandLine => client.management(
                    Uuid::new_v4(),
                    ManagementAct::CommandLineStatus,
                    Surface::MainWindow,
                )?,
                Page::Automations => client.management(
                    Uuid::new_v4(),
                    ManagementAct::ListAutomations,
                    Surface::MainWindow,
                )?,
                _ => Value::Null,
            };
            Ok::<_, std::io::Error>((data, catalog, choice))
        });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.version != version {
                    return;
                }
                this.busy = false;
                match result {
                    Ok((data, catalog, choice)) => {
                        this.data = data;
                        this.catalog = catalog;
                        this.choice = choice
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn change(
        &mut self,
        operation: impl FnOnce(HostClient) -> std::io::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let version = self.version;
        let state = self.state.clone();
        self.busy = true;
        self.error = None;
        let work = cx
            .background_executor()
            .spawn(async move { operation(HostClient::launch(&state)?) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.version != version {
                    return;
                }
                this.busy = false;
                match result {
                    Ok(()) => this.load(this.page, false, cx),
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
        self.change(
            move |h| {
                h.management(Uuid::new_v4(), act, Surface::MainWindow)
                    .map(|_| ())
            },
            cx,
        )
    }
    fn model(&self, cx: &Context<Self>) -> Div {
        let mut root = col();
        let mut scopes = row();
        if let Some(folder) = &self.folder {
            scopes = scopes.child(
                Button::new("scope-worker")
                    .label(format!("This Worker · {}", folder.name))
                    .when(!self.agent, |b| b.bg(rgb(0x3d546b)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.agent = false;
                        this.load(Page::Models, false, cx)
                    })),
            );
        }
        root = root
            .child(
                scopes.child(
                    Button::new("scope-agent")
                        .label("AmpleFile Agent")
                        .when(self.agent, |b| b.bg(rgb(0x3d546b)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.agent = true;
                            this.load(Page::Models, false, cx)
                        })),
                ),
            )
            .child(Input::new(&self.filter))
            .child(
                Button::new("refresh-models")
                    .label("Refresh Models")
                    .on_click(cx.listener(|this, _, _, cx| this.load(Page::Models, true, cx))),
            );
        if self.busy {
            return root.child(note("Loading Models…"));
        }
        let query = self.filter.read(cx).value().to_lowercase();
        for (hi, h) in self.catalog.iter().enumerate() {
            let status = match h.status.readiness {
                HarnessReadiness::NotInstalled => "Not Installed",
                HarnessReadiness::Unavailable => "Unavailable",
                HarnessReadiness::Connected => "Connected",
                HarnessReadiness::SignInNeeded => "Sign In Needed",
                HarnessReadiness::ProtocolReady => "Protocol Ready",
            };
            let models = h
                .models
                .iter()
                .enumerate()
                .filter(|(_, m)| {
                    query.is_empty()
                        || format!("{} {} {}", h.status.harness.label(), m.name, m.id)
                            .to_lowercase()
                            .contains(&query)
                })
                .collect::<Vec<_>>();
            if models.is_empty() && !query.is_empty() {
                continue;
            }
            root = root.child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(h.status.harness.label()),
                    )
                    .child(note(status)),
            );
            if let Some(detail) = &h.status.detail {
                root = root.child(note(detail.clone()));
            }
            for (mi, m) in models {
                let choice = ModelChoice {
                    id: h.status.harness,
                    model: m.id.clone(),
                    thinking: None,
                };
                let selected = self
                    .choice
                    .as_ref()
                    .is_some_and(|c| c.id == choice.id && c.model == choice.model);
                let scope = self.scope();
                root = root.child(
                    Button::new((gpui::SharedString::from(format!("settings-model-{hi}")), mi))
                        .label(if selected {
                            format!("✓  {}", m.name)
                        } else {
                            m.name.clone()
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let choice = choice.clone();
                            let scope = scope.clone();
                            this.change(
                                move |h| h.choose_model(Some(&scope), None, Some(choice)),
                                cx,
                            )
                        })),
                );
                if selected && let Some(levels) = &m.reasoning {
                    let mut efforts = row().flex_wrap();
                    for (n, level) in levels.levels.iter().enumerate() {
                        let scope = self.scope();
                        let Some(mut choice) = self.choice.clone() else {
                            continue;
                        };
                        choice.thinking = Some(level.clone());
                        efforts = efforts.child(
                            Button::new(("settings-effort", n))
                                .label(level.clone())
                                .when(
                                    self.choice.as_ref().and_then(|c| c.thinking.as_ref())
                                        == Some(level),
                                    |b| b.bg(rgb(0x3d546b)),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let scope = scope.clone();
                                    let choice = choice.clone();
                                    this.change(
                                        move |h| h.choose_model(Some(&scope), None, Some(choice)),
                                        cx,
                                    )
                                })),
                        );
                    }
                    root = root.child(efforts)
                }
            }
        }
        root
    }
    fn command_line(&self, cx: &Context<Self>) -> Div {
        let mut body = col().child(note(
            self.data["commandPath"]
                .as_str()
                .unwrap_or("amplefile")
                .to_owned(),
        ));
        if self.busy {
            return body.child("Loading…");
        }
        let installed = self.data["installed"].as_bool() == Some(true);
        body = body.child(if !installed {
            "Command is not installed"
        } else if self.data["onPath"].as_bool() == Some(true) {
            "Command is available in Terminal"
        } else {
            "Command is installed outside PATH"
        });
        if !installed {
            body = body.child(
                Button::new("install-command")
                    .label("Install Command")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.act(ManagementAct::InstallCommandLine { targets: vec![] }, cx)
                    })),
            );
        }
        for (i, (id, label)) in [("codex", "Codex"), ("claude", "Claude Code")]
            .into_iter()
            .enumerate()
        {
            let skill = &self.data["skills"][id];
            body = body.child(
                row()
                    .justify_between()
                    .child(format!("{label} Skill"))
                    .child(if skill["installed"].as_bool() == Some(true) {
                        note("Installed").into_any_element()
                    } else {
                        Button::new(("install-skill", i))
                            .label("Install")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.act(
                                    ManagementAct::InstallCommandLine {
                                        targets: vec![id.into()],
                                    },
                                    cx,
                                )
                            }))
                            .into_any_element()
                    }),
            );
        }
        body
    }
    fn automations(&self, cx: &Context<Self>) -> Div {
        let mut body = col().child(
            Button::new("import-automation")
                .label("Enable Automation from File…")
                .on_click(cx.listener(|this, _, w, cx| {
                    let prompt = cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some("Enable Automation".into()),
                    });
                    cx.spawn_in(w, async move |this, w| {
                        if let Ok(Ok(Some(paths))) = prompt.await
                            && let Some(path) = paths.into_iter().next()
                        {
                            let _ = this.update(w, |this, cx| {
                                this.act(ManagementAct::EnableAutomation { proposal: path }, cx)
                            });
                        }
                    })
                    .detach();
                    let _ = this;
                })),
        );
        if self.busy {
            return body.child("Loading…");
        }
        let mut found = false;
        for (i, r) in self.data["automations"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let d = &r["declaration"];
            let Some(id) = d["id"].as_str().map(str::to_owned) else {
                continue;
            };
            found = true;
            let enabled = r["enabled"].as_bool().unwrap_or(false);
            let run = id.clone();
            let name = d["title"]
                .as_str()
                .or(d["name"].as_str())
                .unwrap_or(&id)
                .to_string();
            body = body.child(
                row()
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .child(
                        Button::new(("toggle-automation", i))
                            .label(if enabled { "Turn Off" } else { "Turn On" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.act(
                                    ManagementAct::SetAutomationEnabled {
                                        id: id.clone(),
                                        enabled: !enabled,
                                    },
                                    cx,
                                )
                            })),
                    )
                    .when(enabled, |d| {
                        d.child(Button::new(("run-automation", i)).label("Run").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.act(ManagementAct::RunAutomation { id: run.clone() }, cx)
                            }),
                        ))
                    }),
            );
        }
        if found {
            body
        } else {
            body.child(note("No Automations enabled"))
        }
    }
}
impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut nav = col().w(px(150.)).h_full().p(px(9.)).bg(rgb(0x28282d));
        for (i, page) in [
            Page::Models,
            Page::Automations,
            Page::CommandLine,
            Page::Shortcuts,
            Page::About,
        ]
        .into_iter()
        .enumerate()
        {
            nav = nav.child(
                Button::new(("settings-page", i))
                    .label(page.label())
                    .when(page == self.page, |b| b.bg(rgb(0x44444c)))
                    .on_click(cx.listener(move |this, _, _, cx| this.load(page, false, cx))),
            );
        }
        let inner = match self.page {
            Page::Models => self.model(cx),
            Page::CommandLine => self.command_line(cx),
            Page::Automations => self.automations(cx),
            Page::About => col()
                .child("AmpleFile")
                .child(note("Native Rust development build"))
                .child(note(format!("Version {}", env!("CARGO_PKG_VERSION")))),
            Page::Shortcuts => {
                let key = if cfg!(target_os = "macos") {
                    "⌘"
                } else {
                    "Ctrl+"
                };
                let mut c = col();
                for (label, binding) in [
                    ("New Window", format!("{key}N")),
                    ("New Tab", format!("{key}T")),
                    ("Close Tab", format!("{key}W")),
                    ("Open Folder", format!("{key}O")),
                    ("Search", format!("{key}F")),
                    ("Preview", "Space".into()),
                    ("Refresh", format!("{key}R")),
                    ("Settings", format!("{key},")),
                ] {
                    c = c.child(row().justify_between().child(label).child(note(binding)));
                }
                c
            }
        };
        let mut content = col()
            .id("settings-content")
            .flex_1()
            .h_full()
            .min_w_0()
            .overflow_y_scroll()
            .p(px(18.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(18.))
                    .child(self.page.label()),
            )
            .child(inner);
        if let Some(e) = &self.error {
            content = content.child(note(e.clone()));
        }
        div()
            .size_full()
            .flex()
            .bg(rgb(0x202024))
            .text_color(rgb(0xf1f1f3))
            .text_size(px(13.))
            .on_action(|_: &crate::tabs::CloseTab, w, _| w.remove_window())
            .child(nav)
            .child(content)
    }
}
pub fn open(state: PathBuf, folder: Option<ConnectedFolder>, page: Page, cx: &mut App) {
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(720.), px(570.)),
            cx,
        ))),
        ..Default::default()
    };
    if let Err(e) = cx.open_window(opts, move |w, cx| {
        w.set_window_title("Settings — AmpleFile");
        let view = cx.new(|cx| {
            let input = cx.new(|cx| InputState::new(w, cx).placeholder("Search Models"));
            cx.subscribe(&input, |_, _, e, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify()
                }
            })
            .detach();
            let mut view = Settings {
                state,
                agent: folder.is_none(),
                folder,
                page,
                filter: input,
                catalog: vec![],
                choice: None,
                data: Value::Null,
                busy: false,
                version: 0,
                error: None,
            };
            view.load(page, false, cx);
            view
        });
        cx.new(|cx| Root::new(view, w, cx))
    }) {
        eprintln!("Could not open Settings: {e}")
    }
}
