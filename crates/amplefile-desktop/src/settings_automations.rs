use super::*;
use crate::semantics::{self, Description};
use accesskit::Role;
use gpui_component::Selectable;
#[path = "settings_automation_detail.rs"]
pub(super) mod detail;
#[path = "automation_progress.rs"]
pub(super) mod progress;
impl Settings {
    pub(super) fn automations(&self, width: gpui::Pixels, cx: &Context<Self>) -> Div {
        let mut body = col();
        if self.busy && !self.data.is_object() {
            return body.child("Loading Automations…");
        }
        if let Some(error) = self.data["authorityError"].as_str() {
            return body
                .child(
                    settings_card()
                        .p(SPACE_12)
                        .gap(SPACE_8)
                        .child(
                            Description::new("automation-read-error", Role::Alert, error)
                                .properties(|node| node.set_live(accesskit::Live::Assertive))
                                .wrap(
                                    note(format!(
                                        "{error} Nothing will run until they are recovered."
                                    ))
                                    .text_color(rgb(crate::appearance::theme::Color::DangerText)),
                                ),
                        )
                        .child(
                            row().child(
                                Button::new("retry-automation-read")
                                    .design(ButtonSize::Compact)
                                    .small()
                                    .label("Try Again")
                                    .accessible()
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.load(Page::Automations, true, cx)
                                    })),
                            ),
                        ),
                )
                .child(self.limits(cx));
        }
        let proposals = self.data["proposals"]["items"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if !proposals.is_empty() {
            let ready = proposals
                .iter()
                .any(|proposal| proposal["digest"].is_string() && proposal["problem"].is_null());
            let title = if ready {
                "Ready to Turn On"
            } else {
                "Automation Files"
            };
            body = body.child(
                Description::new("automation-proposals", Role::Heading, title)
                    .wrap(settings_heading(title)),
            );
            let mut card = settings_card().p(SPACE_12).gap(SPACE_8);
            for (i, proposal) in proposals.iter().enumerate() {
                let Some(file) = proposal["fileName"].as_str() else {
                    continue;
                };
                if let Some(reason) = proposal["problem"].as_str() {
                    let problem = if reason.trim().is_empty() {
                        "Can’t Be Turned On"
                    } else {
                        reason
                    };
                    card = card.child(
                        col()
                            .gap(SPACE_4)
                            .child(settings_heading(file.to_owned()))
                            .child(semantics::text(
                                ("proposal-problem", i),
                                problem,
                                note(problem.to_owned()),
                            )),
                    );
                    continue;
                }
                if let Some(digest) = proposal["digest"].as_str() {
                    let name = proposal["title"].as_str().unwrap_or(file).to_owned();
                    let file = file.to_owned();
                    let digest = digest.to_owned();
                    let action = self
                        .automation_change
                        .as_ref()
                        .and_then(|change| change.proposal_label(&file))
                        .unwrap_or("Turn On");
                    card = card.child(
                        row().child(div().min_w_0().flex_1().child(name)).child(
                            Button::new(("enable-proposal", i))
                                .design(ButtonSize::Compact)
                                .small()
                                .label(action)
                                .accessible()
                                .disabled(self.busy)
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.act(
                                        ManagementAct::EnableListedAutomation {
                                            file: file.clone(),
                                            digest: digest.clone(),
                                        },
                                        cx,
                                    )
                                })),
                        ),
                    );
                } else {
                    card = card.child(
                        col()
                            .gap(SPACE_4)
                            .child(settings_heading(file.to_owned()))
                            .child(semantics::text(
                                ("proposal-problem", i),
                                "Can’t Be Turned On",
                                note("Can’t Be Turned On"),
                            )),
                    );
                }
            }
            if self.data["proposals"]["truncated"] == true {
                card = card.child(note("Showing the first 1,000 proposal files."));
            }
            body = body.child(card);
        }
        let rows = self.data["automations"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if rows.is_empty() {
            return body.child(settings_card().p(SPACE_12).child(note("No automations yet. To set one up, open View → AmpleFile Agent and ask it. Say what should happen, when, and in which Connected Folders."))).child(self.limits(cx));
        }
        let details = &self.data["details"];
        if let Some(problem) = details["modelProblem"].as_str() {
            body = body.child(settings_card().p(SPACE_12).child(note(problem.to_owned())));
        }
        let selected = details["automationId"].as_str();
        let filters = self.automation_filters();
        if !filters.is_empty() {
            let ui = crate::appearance::ui();
            let mut chips = SegmentedControl::layout(ui).flex_wrap();
            for (i, (id, name)) in filters.into_iter().enumerate() {
                chips = chips.child(
                    SegmentedControl::segment(
                        ui,
                        Button::new(("automation-filter", i)).ghost(),
                        self.automation_folder == id,
                    )
                    .accessible_as(Role::Button, name.clone())
                    .accessible_properties({
                        let selected = self.automation_folder == id;
                        move |node| node.set_toggled(selected.into())
                    })
                    .label(name)
                    .selected(self.automation_folder == id)
                    .on_click(cx.listener(move |s, _, _, cx| s.filter_automations(id.clone(), cx))),
                );
            }
            body = body.child(settings_heading("Connected Folders")).child(
                Description::new("automation-filters", Role::Group, "Connected Folder").wrap(chips),
            );
        }
        let ui = crate::appearance::ui();
        let list_width = SettingsPane::automation_rail_width(width);
        let stacked = width < SETTINGS_AUTOMATION_SPLIT;
        // Keep the inspector within reach even with a long list of Automations.
        let mut choices = col()
            .id("automation-choices")
            .w(list_width)
            .max_h(if stacked {
                SETTINGS_AUTOMATION_STACKED_LIST_HEIGHT
            } else {
                SETTINGS_AUTOMATION_LIST_HEIGHT
            })
            .overflow_y_scroll()
            .track_scroll(&self.automation_list_scroll)
            .gap(SPACE_4)
            .flex_shrink_0()
            .track_focus(&self.automation_list_focus.clone().tab_stop(true))
            .on_key_down(cx.listener(|s, event: &gpui::KeyDownEvent, _, cx| {
                let key = event.keystroke.key.as_ref();
                if !matches!(key, "up" | "down" | "home" | "end") {
                    return;
                }
                let rows = s
                    .visible_automations()
                    .filter_map(|r| r["automationId"].as_str())
                    .collect::<Vec<_>>();
                let selected = rows
                    .iter()
                    .position(|id| Some(*id) == s.automation_selected.as_deref());
                if let Some(index) = automation_index(selected, rows.len(), key) {
                    let id = rows[index].to_owned();
                    s.select_automation(id, cx);
                }
                cx.stop_propagation();
            }));
        for (i, r) in self.visible_automations().enumerate() {
            if let Some(id) = r["automationId"].as_str() {
                let id = id.to_owned();
                let title = r["title"].as_str().unwrap_or(&id).to_owned();
                let status = if r["modelProblem"].is_string() {
                    "Choose a Model"
                } else if r["activeRunId"].is_string() {
                    "Running"
                } else {
                    match r["health"].as_str() {
                        Some("enabled") => "On",
                        Some("disabled") => "Off",
                        Some("suspended") => "Suspended",
                        Some("completed") => "Done",
                        _ => "Unavailable",
                    }
                };
                let timing = if r["activeRunId"].is_string() {
                    "Running now".into()
                } else if r["nextScheduledAt"].is_string() {
                    format!("Next {}", progress::list_date(&r["nextScheduledAt"]))
                } else if r["lastRun"].is_object() {
                    progress::title(&r["lastRun"])
                } else if r["health"] == "completed" {
                    "Completed".into()
                } else {
                    "Not Run Yet".into()
                };
                let description = format!("{status}, {timing}");
                choices = choices.child(
                    Button::new(("automation-choice", i))
                        .ghost()
                        .justify_start()
                        .w_full()
                        .h(ui.metrics.automation_tile())
                        .flex_shrink_0()
                        .selected(selected == Some(id.as_str()))
                        .accessible_as(Role::ListBoxOption, title.clone())
                        .accessible_properties(move |node| node.set_description(description))
                        .child(
                            col()
                                .w(list_width - SPACE_24)
                                .min_w_0()
                                .gap(gpui::Pixels::ZERO)
                                .child(
                                    row()
                                        .justify_between()
                                        .gap(SPACE_8)
                                        .child(div().min_w_0().flex_1().truncate().child(title))
                                        .child(note(status).flex_shrink_0()),
                                )
                                .child(note(progress::trigger(&r["trigger"])).truncate())
                                .child(note(timing).truncate()),
                        )
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.automation_list_focus.focus(w);
                            s.select_automation(id.clone(), cx);
                        })),
                );
            }
        }
        let mut inspector = col().min_w_0().flex_1();
        if let Some(id) = selected
            && let Some(row_data) = rows.iter().find(|r| r["automationId"] == id)
        {
            let title = details["title"].as_str().unwrap_or(id).to_owned();
            let running = row_data["activeRunId"].is_string();
            let health = details["health"].as_str().unwrap_or("unavailable");
            let enabled = health == "enabled";

            let mut panel = settings_card()
                .p(SPACE_12)
                .gap(SPACE_8)
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                .child(note(format!(
                    "{} · {}",
                    if details["modelProblem"].is_string() {
                        "Choose a Model"
                    } else if running {
                        "Running"
                    } else {
                        match health {
                            "enabled" => "On",
                            "disabled" => "Off",
                            "suspended" => "Suspended",
                            "completed" => "Done",
                            _ => "Unavailable",
                        }
                    },
                    progress::trigger(&details["trigger"])
                )));
            if let Some(problem) = details["modelProblem"].as_str() {
                panel = panel.child(note(problem.to_owned()));
            }
            let inspection = detail::inspect(
                details,
                &self.data["history"],
                &self.data["connectedFolders"],
            );
            for (index, section) in inspection.into_iter().enumerate() {
                if let Some(title) = section.title {
                    panel = panel.child(
                        Description::new(("automation-section", index), Role::Heading, title)
                            .wrap(settings_heading(title)),
                    );
                }
                for (row, line) in section.lines.into_iter().enumerate() {
                    panel = panel.child(semantics::text(
                        ("automation-detail", index * 1000 + row),
                        line.clone(),
                        note(line),
                    ));
                }
            }
            let mut actions = row().flex_wrap().child(
                Button::new("edit-with-agent")
                    .design(ButtonSize::Settings)
                    .label("Edit with AmpleFile Agent")
                    .accessible()
                    .on_click(cx.listener(|s, _, _, cx| s.edit_automation(cx))),
            );
            if let Some(progress) = self.run_activity() {
                panel = panel.child(
                    Description::new("automation-run-progress", Role::Status, progress.clone())
                        .properties(|node| node.set_live(accesskit::Live::Polite))
                        .wrap(note(progress)),
                );
            }

            if running {
                let id = id.to_owned();
                actions = actions.child(
                    Button::new("stop-automation")
                        .accessible()
                        .disabled(self.busy)
                        .label(if self.automation_stopping == Some(true) {
                            "Stopping…"
                        } else {
                            "Stop"
                        })
                        .on_click(
                            cx.listener(move |s, _, _, cx| s.run_or_stop(id.clone(), true, cx)),
                        ),
                );
            } else if enabled {
                let id = id.to_owned();
                actions = actions.child(
                    Button::new("run-automation")
                        .accessible()
                        .disabled(self.busy)
                        .label(if self.automation_stopping == Some(false) {
                            "Starting…"
                        } else {
                            "Run a Copy Now"
                        })
                        .on_click(
                            cx.listener(move |s, _, _, cx| s.run_or_stop(id.clone(), false, cx)),
                        ),
                );
            }
            if matches!(health, "enabled" | "disabled" | "suspended") {
                let id = id.to_owned();
                let action = self
                    .automation_change
                    .as_ref()
                    .and_then(|change| change.toggle_label(&id))
                    .unwrap_or(if enabled { "Turn Off" } else { "Turn On" });
                actions = actions.child(
                    Button::new("enable-automation")
                        .design(ButtonSize::Settings)
                        .label(action)
                        .accessible()
                        .disabled(self.busy)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.act(
                                ManagementAct::SetAutomationEnabled {
                                    id: id.clone(),
                                    enabled: !enabled,
                                },
                                cx,
                            )
                        })),
                );
            }
            if !running && matches!(health, "disabled" | "suspended" | "completed") {
                let id = id.to_owned();
                let action = self
                    .automation_change
                    .as_ref()
                    .and_then(|change| change.delete_label(&id))
                    .unwrap_or("Delete");
                actions = actions.child(
                    Button::new("delete-automation")
                        .design(ButtonSize::Settings)
                        .label(action)
                        .accessible()
                        .disabled(self.busy)
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.confirm_delete_automation(id.clone(), title.clone(), w, cx)
                        })),
                );
            }
            inspector = inspector
                .child(
                    panel.child(
                        Description::new("automation-actions", Role::Group, "Automation actions")
                            .wrap(actions),
                    ),
                )
                .child(settings_heading("Recent Runs"));
            let mut history = settings_card().p(SPACE_12).gap(SPACE_8);
            if self.data["history"]["damagedLineCount"]
                .as_u64()
                .unwrap_or(0)
                > 0
            {
                history = history.child(note("Some older run records could not be read."));
            }
            if self.data["history"]["truncated"] == true {
                history = history.child(note("Newest shown"));
            }
            let runs = self.data["history"]["runs"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            if runs.is_empty() {
                history = history.child(note("No runs yet."));
            }
            for (i, run) in runs.iter().enumerate() {
                let Some(id) = run["runId"].as_str() else {
                    continue;
                };
                let open = self.automation_expanded.contains(id);
                let id = id.to_owned();
                let title = progress::title(run);
                let disclosure = crate::controls::Disclosure::new(
                    SharedString::from(format!("automation-run-{id}")),
                    title,
                    open,
                    cx.listener(move |s, _, _, cx| s.expand_automation_run(&id, cx)),
                )
                .reveal_in(&self.navigation.body);
                history = history.child(disclosure.when(open, |disclosure| {
                    disclosure.body(
                        col().gap(SPACE_8).children(
                            progress::lines(run, &self.data["connectedFolders"])
                                .into_iter()
                                .enumerate()
                                .map(|(row, line)| {
                                    semantics::text(
                                        (SharedString::from(format!("run-detail-{i}")), row),
                                        line.clone(),
                                        note(line),
                                    )
                                }),
                        ),
                    )
                }));
            }
            inspector = inspector.child(history);
        }
        let list = div()
            .relative()
            .flex_shrink_0()
            .child(
                Description::new("automation-list", Role::ListBox, "Automations")
                    .focused_with(self.automation_list_focus.clone())
                    .wrap(choices),
            )
            .child(crate::controls::scrollbar(
                "automation-list-scrollbar",
                &self.automation_list_scroll,
                self.automation_list_focus.clone(),
            ));
        let workbench = row()
            .items_start()
            .gap(SPACE_14)
            .when(stacked, |view| view.flex_col())
            .child(list)
            .child(inspector);
        body.child(workbench).child(self.limits(cx))
    }
    // A user selection or a filter change should reveal the active row.
    // Background run updates must leave the person's scroll position alone.
    pub(super) fn reveal_selected_automation(&self) {
        if let Some(id) = self.automation_selected.as_deref()
            && let Some(index) = self
                .visible_automations()
                .position(|r| r["automationId"] == id)
        {
            self.automation_list_scroll.scroll_to_item(index);
        }
    }
    pub(super) fn accept_automation_selection(&mut self, data: &Value) {
        self.automation_selected = data["details"]["automationId"].as_str().map(str::to_owned);
        self.automation_folder = data["folderFilter"].as_str().map(str::to_owned);
        self.automation_expanded.retain(|id| {
            data["history"]["runs"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|r| r["runId"] == id.as_str())
        });
    }
    pub(super) fn visible_automations(&self) -> impl Iterator<Item = &Value> {
        self.data["automations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| {
                self.automation_folder.as_ref().is_none_or(|id| {
                    r["referencedConnectedFolderIds"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|v| v == id.as_str())
                })
            })
    }
    pub(super) fn automation_filters(&self) -> Vec<(Option<String>, String)> {
        let mut folders = self.data["connectedFolders"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                Some((
                    Some(v["id"].as_str()?.to_owned()),
                    v["name"].as_str()?.to_owned(),
                ))
            })
            .collect::<Vec<_>>();
        if folders.len() < 2 || self.data["automations"].as_array().map_or(0, Vec::len) < 2 {
            return vec![];
        }
        let collator = crate::places::collator();
        folders.sort_by(|a, b| collator.compare(&a.1, &b.1));
        folders.insert(0, (None, "All".into()));
        folders
    }
    pub(super) fn filter_automations(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.automation_folder == id {
            return;
        }
        self.automation_folder = id;
        self.load(Page::Automations, false, cx)
    }
    pub(super) fn run_or_stop(&mut self, id: String, stop: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.automation_stopping = Some(stop);
        self.act(
            if stop {
                ManagementAct::StopAutomation { id }
            } else {
                ManagementAct::RunAutomation { id }
            },
            cx,
        );
    }
    pub(super) fn run_activity(&self) -> Option<String> {
        if let Some(stop) = self.automation_stopping {
            return Some(if stop { "Stopping…" } else { "Starting…" }.into());
        }
        let selected = &self.data["details"];
        let id = self
            .visible_automations()
            .find(|r| r["automationId"] == selected["automationId"])?["activeRunId"]
            .as_str()?;
        let run = self.data["history"]["runs"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["runId"] == id);
        Some(
            run.map(|r| {
                progress::activity(r, selected["stepCount"].as_u64().unwrap_or(0) as usize)
            })
            .unwrap_or_else(|| "Starting…".into()),
        )
    }
    pub(super) fn expand_automation_run(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.automation_expanded.remove(id) {
            self.automation_expanded.insert(id.into());
        }
        cx.notify();
    }
    pub(super) fn edit_automation(&mut self, cx: &mut Context<Self>) {
        let details = &self.data["details"];
        let (Some(id), Some(title)) = (details["automationId"].as_str(), details["title"].as_str())
        else {
            return;
        };
        let trigger = progress::trigger(&details["trigger"]);
        let draft = format!(
            "Review the automation “{title}” (id: {id}). Its current trigger is: {trigger}. Preserve it until I give a clear instruction to change it."
        );
        if let Err(e) = crate::agent::open_draft(self.state.clone(), draft, cx) {
            self.error = Some(e.to_string());
            cx.notify();
        }
    }
    pub(super) fn observe_automations(&self, version: u64, cx: &mut Context<Self>) {
        let state = self.state.clone();
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1500))
                    .await;
                let Ok(Some((id, folder, busy))) = view.read_with(cx, |s, _| {
                    (s.version == version && s.page == Page::Automations).then(|| {
                        (
                            s.automation_selected.clone(),
                            s.automation_folder.clone(),
                            s.busy,
                        )
                    })
                }) else {
                    break;
                };
                if busy {
                    continue;
                }
                let path = state.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        HostClient::connect(&path)?.automation_settings(id, folder, false)
                    })
                    .await;
                if let Ok(mut data) = result {
                    let _ = view.update(cx, |s, cx| {
                        if s.version != version || s.busy || s.data.is_null() {
                            return;
                        }
                        data["proposals"] = s.data["proposals"].clone();
                        if s.data != data {
                            s.accept_automation_selection(&data);
                            s.data = data;
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();
    }
    pub(super) fn select_automation(&mut self, id: String, cx: &mut Context<Self>) {
        self.automation_selected = Some(id);
        self.load(Page::Automations, false, cx)
    }
    pub(super) fn confirm_delete_automation(
        &mut self,
        id: String,
        title: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        crate::dialog::FileDialog::message(
            format!("Delete “{title}”?"),
            "This cannot be undone. Its run history will remain.",
        )
        .confirm(
            "Delete Automation",
            gpui_component::button::ButtonVariant::Danger,
            move |_, cx| {
                let _ = view.update(cx, |s, cx| {
                    s.act(ManagementAct::DeleteAutomation { id: id.clone() }, cx)
                });
                true
            },
        )
        .show(w, cx);
    }
}

fn automation_index(selected: Option<usize>, count: usize, key: &str) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let current = selected.unwrap_or(0);
    match key {
        "up" => Some(current.saturating_sub(1)),
        "down" => Some((current + 1).min(count - 1)),
        "home" => Some(0),
        "end" => Some(count - 1),
        _ => None,
    }
}
