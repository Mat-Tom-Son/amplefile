//! Search settings are machine-local. Each row pins its Connected Folder id.
use super::*;
use amplefile_core::{Registry, SmartSearchMode, smart_search_master_enabled, smart_search_status};
use amplefile_host::{FolderAct, Surface, WindowAction};
use gpui::SharedString;
use crate::controls::Button;
use gpui_component::Disableable;
use serde_json::{Value, json};
use std::io;

pub fn read(state: &Path) -> io::Result<Value> {
    let enabled = smart_search_master_enabled(state)?;
    let mut rows = vec![];
    if enabled {
        let registry = Registry::load(state)?;
        for folder in registry.folders() {
            let mut row = json!({"id":folder.id,"name":folder.name});
            match smart_search_status(state, folder) {
                Ok(status) => {
                    row["active"] = json!(
                        status.indexing_now
                            || (status.mode == "on" && status.last_sync_at.is_none())
                    );
                    row["status"] = json!(status);
                }
                Err(e) => row["error"] = json!(e.to_string()),
            }
            rows.push(row);
        }
    }
    Ok(json!({"enabled":enabled,"folders":rows}))
}
#[derive(Clone, Hash)]
pub(super) enum Action {
    Refresh,
    Details(String),
    Pause(Vec<String>),
    Resume(Vec<String>),
    TurnOff(String),
    Update(String),
}

impl Action {
    pub(super) fn apply(&self, settings: &mut Settings, cx: &mut Context<Settings>) {
        match self {
            Self::Refresh => settings.load(Page::Search, false, cx),
            Self::Details(id) => {
                if !settings.search_details.remove(id) {
                    settings.search_details.insert(id.clone());
                }
                cx.notify();
            }
            Self::Update(id) => {
                let id = id.clone();
                settings.change(
                    move |host| {
                        host.act(
                            Uuid::new_v4(),
                            &id,
                            FolderAct::SmartSearchRefresh,
                            Surface::MainWindow,
                        )
                        .map(|_| ())
                    },
                    cx,
                );
            }
            Self::Pause(ids) => configure(settings, ids.clone(), SmartSearchMode::Paused, cx),
            Self::Resume(ids) => configure(settings, ids.clone(), SmartSearchMode::On, cx),
            Self::TurnOff(id) => configure(settings, vec![id.clone()], SmartSearchMode::Off, cx),
        }
    }
}

fn configure(
    settings: &mut Settings,
    folders: Vec<String>,
    mode: SmartSearchMode,
    cx: &mut Context<Settings>,
) {
    settings.change(
        move |host| {
            for folder in folders {
                host.window_action(WindowAction::ConfigureSmartSearch {
                    folder,
                    mode: Some(mode),
                    pictures: None,
                })?;
            }
            Ok(())
        },
        cx,
    )
}

fn folders(data: &Value) -> impl Iterator<Item = &Value> {
    data["folders"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["error"].is_string() || f["status"]["enabled"] == true)
}
fn summary(folder: &Value) -> &'static str {
    let status = &folder["status"];
    if status["mode"] == "paused" {
        "Paused"
    } else if status["lastSyncAt"].is_null() {
        "Getting Ready for Smart Search"
    } else if has_work(folder) {
        "Reading Files"
    } else if status["pending"].as_u64().is_some_and(|n| n > 0) {
        "Some Files Need Attention"
    } else {
        "Up to Date"
    }
}
fn has_work(folder: &Value) -> bool {
    folder["active"] == true
}
fn detail(status: &Value) -> String {
    let files = status["files"].as_u64();
    let mut lines = vec![match files {
        None => "The first index is being prepared.".into(),
        Some(1) => "1 file is searchable.".into(),
        Some(n) => format!("{n} files are searchable."),
    }];
    if let Some(n) = status["pending"].as_u64().filter(|n| *n > 0) {
        lines.push(format!(
            "{n} {} pending or unreadable.",
            if n == 1 { "file is" } else { "files are" }
        ));
    }
    if files.is_some() {
        lines.push(
            if status["ranking"] == "hybrid" {
                "Matches use words and their meaning."
            } else {
                "Matches use words in the index."
            }
            .into(),
        );
    }
    lines.join(" ")
}

pub(super) fn observe_work(settings: &Settings, cx: &mut Context<Settings>) {
    if !folders(&settings.data).any(has_work) {
        return;
    }
    let version = settings.version;
    let state = settings.state.clone();
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(5))
                .await;
            if !this
                .read_with(cx, |s, _| {
                    s.page == Page::Search && s.version == version && !s.busy
                })
                .unwrap_or(false)
            {
                break;
            }
            let state = state.clone();
            let result = cx
                .background_executor()
                .spawn(async move { read(&state) })
                .await;
            let keep = this
                .update(cx, |s, cx| {
                    if s.version != version || s.busy {
                        return false;
                    }
                    match result {
                        Ok(data) => {
                            let active = folders(&data).any(has_work);
                            if s.data != data {
                                s.data = data;
                                cx.notify();
                            }
                            active
                        }
                        Err(error) => {
                            s.error = Some(error.to_string());
                            s.read_failed = true;
                            cx.notify();
                            false
                        }
                    }
                })
                .unwrap_or(false);
            if !keep {
                break;
            }
        }
    })
    .detach();
}

pub(super) fn page_actions(settings: &Settings) -> Vec<(&'static str, Action)> {
    let rows: Vec<_> = folders(&settings.data).collect();
    if rows.is_empty() {
        return Vec::new();
    }
    let group = |filter: fn(&Value) -> bool| {
        rows.iter()
            .copied()
            .filter(|f| filter(f))
            .filter_map(|f| f["id"].as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    let mut actions = vec![("Refresh", Action::Refresh)];
    let pause = group(has_work);
    let resume = group(|f| f["status"]["mode"] == "paused");
    if !pause.is_empty() {
        actions.push(("Pause All", Action::Pause(pause)));
    }
    if !resume.is_empty() {
        actions.push(("Resume All", Action::Resume(resume)));
    }
    actions
}

pub(super) struct FolderRow {
    pub id: String,
    pub name: String,
    pub status: String,
    pub details: Option<String>,
    pub actions: Vec<(&'static str, Action)>,
}

pub(super) fn folder_rows(settings: &Settings) -> impl Iterator<Item = FolderRow> + '_ {
    folders(&settings.data).filter_map(|f| {
        let id = f["id"].as_str()?;
        let name = f["name"].as_str().unwrap_or(id).to_owned();
        if let Some(error) = f["error"].as_str() {
            return Some(FolderRow {
                id: id.into(),
                name,
                status: error.to_owned(),
                details: None,
                actions: vec![("Try Again", Action::Refresh)],
            });
        }
        let status = &f["status"];
        let expanded = settings.search_details.contains(id);
        let mut actions = Vec::new();
        if status["mode"] == "paused" {
            actions.push(("Resume", Action::Resume(vec![id.into()])));
        } else if has_work(f) {
            actions.push(("Pause", Action::Pause(vec![id.into()])));
        }
        actions.push((
            if expanded { "Hide Details" } else { "Details" },
            Action::Details(id.into()),
        ));
        if expanded {
            if status["mode"] == "on" {
                actions.push(("Update Index", Action::Update(id.into())));
            }
            actions.push(("Turn Off", Action::TurnOff(id.into())));
        }
        Some(FolderRow {
            id: id.into(),
            name,
            status: summary(f).into(),
            details: expanded.then(|| detail(status)),
            actions,
        })
    })
}
fn buttons(
    id: &str,
    actions: Vec<(&'static str, Action)>,
    settings: &Settings,
    cx: &Context<Settings>,
) -> Div {
    let mut controls = row().flex_wrap();
    for (label, action) in actions {
        controls = controls.child(
            Button::new(SharedString::from(format!("{id}-{label}")))
                .compact()
                .label(label)
                .disabled(settings.busy)
                .on_click(cx.listener(move |s, _, _, cx| action.apply(s, cx))),
        );
    }
    controls
}

pub fn render(settings: &Settings, cx: &Context<Settings>) -> Div {
    let Some(enabled) = settings.data["enabled"].as_bool() else {
        return col().child("Reading Search Settings…");
    };
    let switch = crate::controls::toggle_switch("smart-search-master", enabled, settings.busy, cx.listener(move |s, _, _, cx| {
            s.change(
                move |host| {
                    host.window_action(WindowAction::SetSmartSearchMaster { enabled: !enabled })
                        .map(|_| ())
                },
                cx,
            )
        }));
    let card = settings_card()
        .p(px(14.))
        .gap(px(6.))
        .child(
            row()
                .justify_between()
                .child(settings_heading("Smart Search"))
                .child(switch),
        )
        .child(note(if enabled {
            "Turning this off deletes this computer’s search indexes."
        } else {
            "Name and text search are available."
        }));
    let mut body = col().gap(px(18.)).child(card);
    if enabled {
        let actions = page_actions(settings);
        if actions.is_empty() {
            return body.child(note(
                "Turn on Smart Search in a Connected Folder’s Info tab.",
            ));
        }
        body = body.child(
            row()
                .justify_between()
                .flex_wrap()
                .child(settings_heading("Connected Folders"))
                .child(buttons("index-toolbar", actions, settings, cx)),
        );
        for (index, folder) in folder_rows(settings).enumerate() {
            let mut card = settings_card()
                .p(px(14.))
                .gap(px(6.))
                .child(settings_heading(folder.name))
                .child(note(folder.status));
            if let Some(details) = folder.details {
                card = card.child(note(details));
            }
            body = body.child(card.child(buttons(
                &format!("index-folder-{index}"),
                folder.actions,
                settings,
                cx,
            )));
        }
    }
    body
}
