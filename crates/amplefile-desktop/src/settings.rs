#[path = "harness_setup.rs"]
mod harness_setup;
use super::*;
use crate::appearance::rgb;
use amplefile_engine::{HarnessModels, HarnessReadiness, ModelChoice};
use amplefile_host::{HostClient, ManagementAct, Surface};
use gpui::{Div, FontWeight, div};
use gpui_component::Disableable;
use gpui_component::{
    button::Button,
    input::{Input, InputEvent, InputState},
};
use serde_json::Value;
actions!(settings, [OpenSettings, ShowShortcuts, AboutAmpleFile]);
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum Page {
    Search,
    Appearance,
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
    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Search => "Search",
            Self::Models => "AI Models",
            Self::Automations => "Automations",
            Self::CommandLine => "Command Line",
            #[cfg(target_os = "linux")]
            Self::FileManager => "File Manager",
            Self::RecentlyDeleted => "Recently Deleted",
            Self::Shortcuts => "Shortcut Keys",
            Self::About => "About",
        }
    }
}
pub(super) struct Settings {
    setup: harness_setup::Controls,
    focus: FocusHandle,
    state: PathBuf,
    folder: Option<ConnectedFolder>,
    page: Page,
    agent: bool,
    filter: Entity<InputState>,
    catalog: Vec<HarnessModels>,
    choice: Option<ModelChoice>,
    pub(super) data: Value,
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
    pub(super) fn load(&mut self, page: Page, refresh: bool, cx: &mut Context<Self>) {
        self.page = page;
        self.version += 1;
        let version = self.version;
        self.error = None;
        self.data = Value::Null;
        self.busy = matches!(
            page,
            Page::Search
                | Page::Models
                | Page::CommandLine
                | Page::Automations
                | Page::RecentlyDeleted
        );
        #[cfg(target_os = "linux")]
        let linux = crate::linux_integration::service(cx);
        #[cfg(target_os = "linux")]
        if page == Page::FileManager {
            self.busy = true;
        }
        cx.notify();
        if page == Page::Models {
            self.read_setup_states(cx);
            self.read_updates(false,cx);
        }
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
                Page::Search => crate::settings_search::read(&state)?,
                Page::Models => {
                    catalog = client.model_catalog(refresh)?;
                    choice = client.resolve_model(Some(&scope), None).ok();
                    Value::Null
                }
                #[cfg(target_os = "linux")]
                Page::FileManager => serde_json::to_value(linux?.status()?)?,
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
    pub(super) fn change(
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
                row().child(Button::new("refresh-models")
                    .label("Refresh Models")
                    .on_click(cx.listener(|this, _, _, cx| this.load(Page::Models, true, cx)))).child(self.update_button(cx)),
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
            root = root.child(self.setup_controls(h, cx));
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
                    .child(if skill["installed"].as_str() == Some("current") {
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
    fn appearance(&self, cx: &Context<Self>) -> Div {
        use crate::appearance::{Density, Mode, TextSize};
        let current = crate::appearance::settings();
        let mut body = col();
        let mut modes = row().child("Window Theme");
        for (i, (value, label)) in [
            (Mode::System, "System"),
            (Mode::Light, "Light"),
            (Mode::Dark, "Dark"),
        ]
        .into_iter()
        .enumerate()
        {
            modes = modes.child(
                Button::new(("mode", i))
                    .compact()
                    .label(label)
                    .when(current.mode == value, |b| b.bg(rgb(0x3d546b)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.save_appearance(
                            crate::appearance::Appearance {
                                mode: value,
                                ..current
                            },
                            cx,
                        )
                    })),
            );
        }
        body = body.child(modes);
        let mut sizes = row().child("Text Size");
        for (i, (value, label)) in [
            (TextSize::Compact, "Compact"),
            (TextSize::Standard, "Standard"),
            (TextSize::Comfortable, "Comfortable"),
            (TextSize::Large, "Large"),
        ]
        .into_iter()
        .enumerate()
        {
            sizes = sizes.child(
                Button::new(("text-size", i))
                    .compact()
                    .label(label)
                    .when(current.text == value, |b| b.bg(rgb(0x3d546b)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.save_appearance(
                            crate::appearance::Appearance {
                                text: value,
                                ..current
                            },
                            cx,
                        )
                    })),
            );
        }
        body = body.child(sizes);
        let mut spacing = row().child("List Spacing");
        for (i, (value, label)) in [
            (Density::Compact, "Compact"),
            (Density::Standard, "Standard"),
            (Density::Spacious, "Spacious"),
        ]
        .into_iter()
        .enumerate()
        {
            spacing = spacing.child(
                Button::new(("density", i))
                    .compact()
                    .label(label)
                    .when(current.density == value, |b| b.bg(rgb(0x3d546b)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.save_appearance(
                            crate::appearance::Appearance {
                                density: value,
                                ..current
                            },
                            cx,
                        )
                    })),
            );
        }
        body.child(spacing)
    }
    fn save_appearance(&mut self, pref: crate::appearance::Appearance, cx: &mut Context<Self>) {
        if let Err(e) = crate::appearance::save(&self.state, pref, cx) {
            self.error = Some(e.to_string())
        }
        cx.notify()
    }
    fn recently_deleted(&self, cx: &Context<Self>) -> Div {
        if self.busy {
            return col().child("Loading…");
        }
        let days = self.data["retentionDays"].as_u64().unwrap_or(30);
        let mut choices = row().child("Keep for");
        for count in [7, 30, 60, 90, 365] {
            choices = choices.child(
                Button::new(("retention", count as usize))
                    .compact()
                    .label(format!("{count} days"))
                    .when(days == count, |b| b.bg(rgb(0x3d546b)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act(ManagementAct::SetRetention { days: count }, cx)
                    })),
            );
        }
        let mut body = col().child(choices);
        let entries = self.data["entries"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if entries.is_empty() {
            return body.child(note("Recently Deleted is empty"));
        }
        for (i, entry) in entries.iter().enumerate() {
            let Some(id) = entry["id"].as_str().map(str::to_owned) else {
                continue;
            };
            let label = entry["name"]
                .as_str()
                .or_else(|| entry["originalPath"].as_str())
                .unwrap_or(&id)
                .to_string();
            body = body.child(
                row().child(div().flex_1().truncate().child(label)).child(
                    Button::new(("restore", i))
                        .compact()
                        .label("Restore")
                        .disabled(entry["restorable"] == "blocked")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.act(ManagementAct::RestoreRecentlyDeleted { id: id.clone() }, cx)
                        })),
                ),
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
            let Some(id) = r["automationId"].as_str().map(str::to_owned) else {
                continue;
            };
            found = true;
            let enabled = r["health"] == "enabled";
            let run = id.clone();
            let name = r["title"]
                .as_str()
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
            #[cfg(target_os = "linux")]
            Page::FileManager,
            Page::RecentlyDeleted,
            Page::Shortcuts,
            Page::Appearance,
            Page::Search,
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
            Page::Appearance => self.appearance(cx),
            Page::Search => crate::settings_search::render(self, cx),
            Page::CommandLine => self.command_line(cx),
            Page::Automations => self.automations(cx),
            #[cfg(target_os = "linux")]
            Page::FileManager => crate::linux_integration::render(self, cx),
            Page::RecentlyDeleted => self.recently_deleted(cx),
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
            .track_focus(&self.focus)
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
            let focus = cx.focus_handle();
            focus.focus(w);
            let mut view = Settings {
                setup: harness_setup::Controls::new(w, cx),
                focus,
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
