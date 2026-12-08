use super::*;
use gpui_component::Selectable;
#[path = "automation_progress.rs"]
pub(super) mod progress;
impl Settings {
    pub(super) fn automations(&self, cx: &Context<Self>) -> Div {
        let mut body = col();
        if self.busy && !self.data.is_object() {
            return body.child("Reading Automations…");
        }
        let proposals = self.data["proposals"]["items"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if !proposals.is_empty() {
            body = body.child(settings_heading("Pending Proposals"));
            let mut card = settings_card().p_3().gap_2();
            for (i, proposal) in proposals.iter().enumerate() {
                let Some(file) = proposal["fileName"].as_str() else {
                    continue;
                };
                if let Some(reason) = proposal["problem"].as_str() {
                    card = card.child(note(format!("{file} · {reason}")));
                    continue;
                }
                if let Some(digest) = proposal["digest"].as_str() {
                    let name = proposal["title"].as_str().unwrap_or(file).to_owned();
                    let file = file.to_owned();
                    let digest = digest.to_owned();
                    card = card.child(
                        row().child(div().min_w_0().flex_1().child(name)).child(
                            Button::new(("enable-proposal", i))
                                .small()
                                .label("Turn On")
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
            return body.child(settings_card().p_3().child(note("No automations yet. To set one up, open View → AmpleFile Agent and ask it. Say what should happen, when, and in which Connected Folders."))).child(self.limits(cx));
        }
        let details = &self.data["details"];
        let selected = details["automationId"].as_str();
        let filters = self.automation_filters();
        if !filters.is_empty() {
            let mut chips = row().flex_wrap();
            for (i, (id, name)) in filters.into_iter().enumerate() {
                chips = chips.child(
                    Button::new(("automation-filter", i))
                        .small()
                        .label(name)
                        .selected(self.automation_folder == id)
                        .on_click(
                            cx.listener(move |s, _, _, cx| s.filter_automations(id.clone(), cx)),
                        ),
                );
            }
            body = body
                .child(settings_heading("Connected Folders"))
                .child(chips);
        }
        let mut choices = row().flex_wrap();
        for (i, r) in self.visible_automations().enumerate() {
            if let Some(id) = r["automationId"].as_str() {
                let id = id.to_owned();
                let action = id.clone();
                choices = choices.child(
                    Button::new(("automation-choice", i))
                        .label(r["title"].as_str().unwrap_or(&id).to_owned())
                        .selected(selected == Some(id.as_str()))
                        .on_click(
                            cx.listener(move |s, _, _, cx| s.select_automation(action.clone(), cx)),
                        ),
                );
            }
        }
        body = body.child(choices);
        if let Some(id) = selected
            && let Some(row_data) = rows.iter().find(|r| r["automationId"] == id)
        {
            let title = details["title"].as_str().unwrap_or(id).to_owned();
            let running = row_data["activeRunId"].is_string();
            let health = details["health"].as_str().unwrap_or("unavailable");
            let enabled = health == "enabled";

            let mut panel = settings_card()
                .p_3()
                .gap_2()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                .child(note(format!(
                    "{} · {}",
                    if running {
                        "Running"
                    } else {
                        match health {
                            "enabled" => "On",
                            "disabled" => "Off",
                            "suspended" => "Suspended",
                            "completed" => "Completed",
                            _ => "Unavailable",
                        }
                    },
                    progress::trigger(&details["trigger"])
                )));
            if let Some(lines) = watched_folder_lines(details) {
                panel = panel.child(settings_heading("Watched Folder"));
                for line in lines {
                    panel = panel.child(note(line));
                }
            }
            if let Some(steps) = details["steps"].as_array() {
                for (i, step) in steps.iter().enumerate() {
                    let kind = step["kind"].as_str().unwrap_or("step");
                    let folder = step
                        .get("connectedFolderName")
                        .or_else(|| step.get("toConnectedFolderName"))
                        .and_then(Value::as_str);
                    let caption = match kind {
                        "chat" => "Message Worker",
                        "agent" => "Message AmpleFile Agent",
                        "files" => "Copy Files",
                        other => other,
                    };
                    let mut text = format!("{}. {caption}", i + 1);
                    if let Some(folder) = folder {
                        text.push_str(&format!(" · {folder}"));
                    }
                    panel = panel.child(note(text));
                }
            }
            let mut actions = row().flex_wrap().child(
                Button::new("edit-with-agent")
                    .label("Edit with AmpleFile Agent")
                    .on_click(cx.listener(|s, _, _, cx| s.edit_automation(cx))),
            );
            if let Some(progress) = self.run_activity() {
                panel = panel.child(note(progress));
            }

            if running {
                let id = id.to_owned();
                actions = actions.child(
                    Button::new("stop-automation")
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
                actions = actions.child(
                    Button::new("enable-automation")
                        .label(if enabled { "Turn Off" } else { "Turn On" })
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
                actions = actions.child(
                    Button::new("delete-automation")
                        .label("Delete Automation…")
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.confirm_delete_automation(id.clone(), title.clone(), w, cx)
                        })),
                );
            }
            body = body
                .child(panel.child(actions))
                .child(settings_heading("Recent Runs"));
            let mut history = settings_card().p_3().gap_2();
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
                history = history.child(
                    Button::new(("automation-run-history", i))
                        .label(format!("{} {title}", if open { "▾" } else { "▸" }))
                        .on_click(cx.listener(move |s, _, _, cx| s.expand_automation_run(&id, cx))),
                );
                if open {
                    for line in progress::lines(run, &self.data["connectedFolders"]) {
                        history = history.child(note(line));
                    }
                }
            }
            body = body.child(history);
        }
        body.child(self.limits(cx))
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
        let confirmation = w.prompt(
            gpui::PromptLevel::Critical,
            &format!("Delete “{title}”?"),
            Some("The Automation will be removed. Its run history will remain."),
            &["Cancel", "Delete Automation"],
            cx,
        );
        cx.spawn(async move |s, cx| {
            if confirmation.await == Ok(1) {
                let _ = s.update(cx, |s, cx| {
                    s.act(ManagementAct::DeleteAutomation { id }, cx)
                });
            }
        })
        .detach()
    }
}

pub(super) fn watched_folder_lines(detail: &Value) -> Option<Vec<String>> {
    let trigger = &detail["trigger"];
    if trigger["kind"] != "files-changed" {
        return None;
    }

    let watch = &trigger["watch"];
    let path = watch["path"]
        .as_str()
        .filter(|path| !path.is_empty())
        .unwrap_or("Top level of the Connected Folder");
    let descendants = if watch["recursive"] == true {
        " and subfolders"
    } else {
        ""
    };
    let extensions = watch["extensions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let status = &detail["fileWatch"];
    let state = match status["state"].as_str() {
        Some("watching") => "Watching for changes",
        Some("starting") => "Starting to watch",
        Some("paused") => "Paused while an Automation runs",
        Some("error") => "Can't watch this folder",
        _ => "Not watching",
    };
    let state = status["detail"]
        .as_str()
        .map_or_else(|| state.to_owned(), |reason| format!("{state} · {reason}"));
    let mut lines = vec![format!("{path}{descendants} · {extensions}"), state];
    if let Some(count) = status["followingUp"]["count"].as_u64() {
        let files = if count == 1 { "file" } else { "files" };
        lines.push(format!(
            "Following up on {count} new {files} that arrived while an Automation was running."
        ));
    }
    lines.push(if trigger["ifMissed"] == "run" {
        "New files that arrive during a run can start one follow-up run. Edits and renames during the run are skipped."
    } else {
        "New files that arrive during a run can start one follow-up run. AmpleFile skips edits and renames during a run and changes during sleep or restart."
    }.into());
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn watched_folder_details_use_release_copy_for_each_watch_state() {
        let mut detail = json!({
            "trigger": {"kind":"files-changed","watch":{"path":"Inbox","recursive":true,"extensions":[".pdf",".md"]}},
            "fileWatch": {"followingUp":{"count":1}}
        });
        for (state, expected) in [
            (Value::Null, "Not watching"),
            (json!("starting"), "Starting to watch"),
            (json!("watching"), "Watching for changes"),
            (json!("paused"), "Paused while an Automation runs"),
            (json!("error"), "Can't watch this folder"),
        ] {
            detail["fileWatch"]["state"] = state;
            let lines = watched_folder_lines(&detail).unwrap();
            assert_eq!(lines[0], "Inbox and subfolders · .pdf, .md");
            assert_eq!(lines[1], expected);
            assert_eq!(
                lines[2],
                "Following up on 1 new file that arrived while an Automation was running."
            );
            assert!(lines[3].ends_with("changes during sleep or restart."));
        }
        detail["trigger"]["watch"]["path"] = json!("");
        detail["trigger"]["watch"]["recursive"] = json!(false);
        detail["fileWatch"]["detail"] = json!("Access denied");
        let lines = watched_folder_lines(&detail).unwrap();
        assert_eq!(lines[0], "Top level of the Connected Folder · .pdf, .md");
        assert_eq!(lines[1], "Can't watch this folder · Access denied");
        assert!(watched_folder_lines(&json!({"trigger":{"kind":"manual"}})).is_none());
    }
}
