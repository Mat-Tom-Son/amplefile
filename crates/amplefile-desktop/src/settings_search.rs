//! Search settings are machine-local. Each row pins its Connected Folder id.
use super::*;
use crate::appearance::rgb;
use crate::settings::{Page, Settings};
use amplefile_core::{Registry, SmartSearchMode, smart_search_master_enabled, smart_search_status};
use amplefile_host::{FolderAct, Surface, WindowAction};
use gpui::{Div, div};
use gpui_component::button::Button;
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
                Ok(status) => row["status"] = json!(status),
                Err(e) => row["error"] = json!(e.to_string()),
            }
            rows.push(row);
        }
    }
    Ok(json!({"enabled":enabled,"folders":rows}))
}
fn row() -> Div {
    div().flex().items_center().gap(px(6.))
}
fn col() -> Div {
    div().flex().flex_col().gap(px(6.))
}
fn configure(
    this: &mut Settings,
    ids: Vec<String>,
    mode: Option<SmartSearchMode>,
    pictures: Option<bool>,
    cx: &mut Context<Settings>,
) {
    this.change(
        move |host| {
            for folder in ids {
                host.window_action(WindowAction::ConfigureSmartSearch {
                    folder,
                    mode,
                    pictures,
                })?;
            }
            Ok(())
        },
        cx,
    )
}
pub fn render(this: &Settings, cx: &Context<Settings>) -> Div {
    let Some(enabled) = this.data["enabled"].as_bool() else {
        return col().child("Reading Search Settings…");
    };
    let action = Button::new("smart-search-master")
        .label(if enabled { "Turn Off" } else { "Turn On" })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.change(
                move |host| {
                    host.window_action(WindowAction::SetSmartSearchMaster { enabled: !enabled })
                        .map(|_| ())
                },
                cx,
            )
        }));
    let mut body = col()
        .child(
            row()
                .child(div().flex_1().child("Smart Search"))
                .child(action),
        )
        .child(div().text_color(rgb(0xaaaab4)).child(if enabled {
            "Turning this off deletes this computer’s search indexes."
        } else {
            "Name and text search are available."
        }));
    if !enabled {
        return body;
    }
    let folders = this.data["folders"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if folders.is_empty() {
        return body.child("No Connected Folders");
    }
    let mut tools = row()
        .child(div().flex_1().child("Connected Folders"))
        .child(
            Button::new("search-settings-refresh")
                .compact()
                .label("Refresh")
                .on_click(cx.listener(|this, _, _, cx| this.load(Page::Search, false, cx))),
        );
    for (i, (from, mode, title)) in [
        ("on", SmartSearchMode::Paused, "Pause All"),
        ("paused", SmartSearchMode::On, "Resume All"),
    ]
    .into_iter()
    .enumerate()
    {
        let ids: Vec<_> = folders
            .iter()
            .filter(|f| f["status"]["mode"] == from)
            .filter_map(|f| f["id"].as_str().map(str::to_owned))
            .collect();
        if !ids.is_empty() {
            tools = tools.child(
                Button::new(("all-indexes", i))
                    .compact()
                    .label(title)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        configure(this, ids.clone(), Some(mode), None, cx)
                    })),
            );
        }
    }
    body = body.child(tools);
    for (i, folder) in folders.iter().enumerate() {
        let Some(id) = folder["id"].as_str().map(str::to_owned) else {
            continue;
        };
        let status = &folder["status"];
        let mode = status["mode"].as_str().unwrap_or("off");
        let mut box_ = col()
            .p(px(8.))
            .bg(rgb(0x29292d))
            .rounded_md()
            .child(folder["name"].as_str().unwrap_or(&id).to_owned());
        if let Some(e) = folder["error"].as_str() {
            body = body.child(box_.child(e.to_owned()));
            continue;
        }
        let state = match mode {
            "on" => "On",
            "paused" => "Paused",
            _ => "Off",
        };
        let summary = if let Some(n) = status["files"].as_u64() {
            format!(
                "{state} · {n} indexed {}",
                if n == 1 { "file" } else { "files" }
            )
        } else {
            state.to_owned()
        };
        let mut line = row().flex_wrap().child(div().flex_1().child(summary));
        for (j, (key, choice, title)) in [
            ("on", SmartSearchMode::On, "Turn On"),
            ("paused", SmartSearchMode::Paused, "Pause"),
            ("off", SmartSearchMode::Off, "Turn Off"),
        ]
        .into_iter()
        .enumerate()
        {
            if key == mode || (key == "paused" && mode == "off") {
                continue;
            }
            let id = id.clone();
            line = line.child(
                Button::new(("set-folder-index", i * 3 + j))
                    .compact()
                    .label(if key == "on" && mode == "paused" {
                        "Resume"
                    } else {
                        title
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        configure(this, vec![id.clone()], Some(choice), None, cx)
                    })),
            );
        }
        box_ = box_.child(line);
        if mode == "on" {
            let pics = status["pictures"].as_bool().unwrap_or(true);
            let folder = id.clone();
            box_ = box_.child(
                row()
                    .child(
                        Button::new(("search-pictures", i))
                            .compact()
                            .label(if pics {
                                "Search Pictures · On"
                            } else {
                                "Search Pictures · Off"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                configure(this, vec![folder.clone()], None, Some(!pics), cx)
                            })),
                    )
                    .child(
                        Button::new(("update-index", i))
                            .compact()
                            .label("Update Index")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let id = id.clone();
                                this.change(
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
                            })),
                    ),
            );
        }
        body = body.child(box_);
    }
    body
}
