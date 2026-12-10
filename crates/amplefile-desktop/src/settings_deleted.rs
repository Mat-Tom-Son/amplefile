use super::*;
use crate::semantics::{self, Description};
use accesskit::{Action, Role};
use amplefile_desktop::ui::NumberField;
use chrono::{DateTime, Local};
fn date(value: &Value, pattern: &str) -> String {
    value
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Local).format(pattern).to_string())
        .unwrap_or_default()
}
fn deleted_size(bytes: u64) -> String {
    const KB: u64 = 1 << 10;
    const MB: u64 = 1 << 20;
    const GB: u64 = 1 << 30;
    let (unit, label) = match bytes {
        0..1024 => return format!("{bytes} B"),
        KB..MB => (KB, "KB"),
        MB..GB => (MB, "MB"),
        _ => (GB, "GB"),
    };
    if unit == KB && bytes >= 10 * KB {
        format!("{} {label}", (bytes + KB / 2) / KB)
    } else {
        let tenths = (u128::from(bytes) * 10 + u128::from(unit / 2)) / u128::from(unit);
        format!("{}.{} {label}", tenths / 10, tenths % 10)
    }
}
fn details(e: &Value) -> Vec<String> {
    let mut lines = vec![];
    let kind = if matches!(
        e["reason"].as_str(),
        Some("chats.delete" | "agent.chat.delete")
    ) {
        "Chat"
    } else {
        match e["kind"].as_str() {
            Some("connected-folder") => "Connected Folder",
            Some("folder" | "directory") => "Folder",
            Some("symlink") => "Link",
            _ => "File",
        }
    };
    let origin = e["connectedFolderName"]
        .as_str()
        .or(e["connectedFolderId"].as_str())
        .unwrap_or("this computer");
    let mut line = format!("{kind} from {origin}");
    if let Some(bytes) = e["sizeBytes"].as_u64() {
        let estimate = if e["sizeApproximate"] == true {
            "at least "
        } else {
            ""
        };
        line.push_str(&format!(" · {estimate}{}", deleted_size(bytes)));
    }
    lines.push(line);
    if !e["deletedAt"].is_null() {
        let mut line = format!("Deleted {}", date(&e["deletedAt"], "%b %-d, %-I:%M %p"));
        if e["held"].is_null() && !e["restoreBy"].is_null() {
            line.push_str(&format!(
                " · Kept until {}",
                date(&e["restoreBy"], "%b %-d")
            ))
        }
        lines.push(line);
    }
    if let Some(skipped) = e["uncovered"].as_array().filter(|a| !a.is_empty()) {
        let names = skipped
            .iter()
            .take(3)
            .filter_map(|f| {
                let path = f["path"].as_str()?;
                let reason = match f["reason"].as_str() {
                    Some("too_large") => "too large",
                    Some("symbolic_link") => "a link",
                    Some("excluded") => "kept out of History",
                    Some("not_downloaded") => "not downloaded",
                    _ => "unreadable",
                };
                Some(format!("{path} ({reason})"))
            })
            .collect::<Vec<_>>()
            .join(", ");
        let more = if skipped.len() > 3 {
            format!(", and {} more", skipped.len() - 3)
        } else {
            String::new()
        };
        lines.push(format!(
            "History could not keep a copy of {} {}: {names}{more}.",
            skipped.len(),
            if skipped.len() == 1 { "file" } else { "files" }
        ));
    }
    if let Some(n) = e["note"].as_str() {
        lines.push(n.to_owned())
    }
    if !e["held"].is_null() {
        let explanation = match e["held"]["reason"].as_str() {
            Some("managed-transfer-pending" | "managed-transfer-active") => {
                "AmpleFile is keeping this item until the transfer is resolved."
            }
            Some("original-retained") => "AmpleFile is keeping the remaining original material.",
            Some("unreadable") => {
                "Held: AmpleFile could not read all of it. Cannot be deleted here."
            }
            _ => "This item is held in Recently Deleted.",
        };
        lines.push(explanation.into());
    }
    lines
}
impl Settings {
    pub(super) fn recently_deleted(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.data.is_object() {
            return col().child(if self.busy {
                "Loading Deleted Items…"
            } else {
                "Recently Deleted is unavailable."
            });
        }
        let days = self.data["retentionDays"].as_u64().unwrap_or(30);
        if self.retention_loaded != Some(days) {
            self.retention_field
                .update(cx, |field, cx| field.set_value(days.to_string(), w, cx));
            self.retention_loaded = Some(days);
        }
        let changed = self.retention_field.read(cx).value().trim() != days.to_string();
        let ui = crate::appearance::ui();
        let input = semantics::input(
            "deleted-retention",
            "Keep Deleted Items",
            &self.retention_field,
            cx,
            NumberField::input(ui, Input::new(&self.retention_field).disabled(self.busy)),
        )
        .properties(|node| {
            node.set_role(Role::SpinButton);
            node.set_min_numeric_value(1.);
            node.set_max_numeric_value(365.);
            node.set_numeric_value_step(1.);
            if let Ok(value) = self.retention_field.read(cx).value().parse::<u32>() {
                node.set_numeric_value(f64::from(value));
            }
            if self.busy {
                node.set_disabled();
                node.set_read_only();
                node.remove_action(Action::SetValue);
            }
        });
        let field = NumberField::render(
            ui,
            input,
            self.busy,
            cx.listener(|settings, step, w, cx| settings.step_retention(*step, w, cx)),
        );
        let mut body = settings_card().p(SPACE_14).gap(SPACE_14).child(
            ui.metrics
                .text(row(), Text::Compact)
                .gap(SPACE_8)
                .flex_wrap()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Keep Deleted Items"),
                )
                .child(field)
                .child(note("days"))
                .child(
                    settings_action("save-retention", "Save")
                        .min_w(RETENTION_SAVE_MIN_WIDTH)
                        .disabled(self.busy || !changed)
                        .on_click(cx.listener(|s, _, _, cx| s.save_retention(cx))),
                ),
        );
        if let Some(damaged) = self.data["damaged"].as_array().filter(|a| !a.is_empty()) {
            let ids = damaged
                .iter()
                .filter_map(|d| d["id"].as_str())
                .collect::<Vec<_>>()
                .join(", ");
            body = body.child(note(format!("Some items could not be read. ({ids})")));
        }
        let entries = self.data["entries"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if entries.is_empty() {
            return body.child(note("No recently deleted items."));
        }
        for (i, e) in entries.iter().enumerate() {
            let Some(id) = e["id"].as_str().map(str::to_owned) else {
                continue;
            };
            let name = e["name"].as_str().unwrap_or(&id).to_owned();
            let mut actions = row().child(div().flex_1().truncate().child(name.clone()));
            if e["managedTransferRetry"] == true {
                let key = id.clone();
                actions = actions.child(
                    Button::new(("retry-transfer", i))
                        .design(ButtonSize::Compact)
                        .compact()
                        .label("Try Again")
                        .accessible_as(Role::Button, format!("Try Again · {name}"))
                        .disabled(self.busy)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.act(ManagementAct::RetryManagedTransfer { id: key.clone() }, cx);
                        })),
                );
            } else if e["restorable"] == "in-place" {
                let key = id.clone();
                actions = actions.child(
                    Button::new(("restore", i))
                        .design(ButtonSize::Compact)
                        .compact()
                        .label("Restore")
                        .accessible_as(Role::Button, format!("Restore {name}"))
                        .disabled(self.busy)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.act(
                                ManagementAct::RestoreRecentlyDeleted { id: key.clone() },
                                cx,
                            )
                        })),
                );
            }
            actions = actions.child(
                Button::new(("delete-now", i))
                    .design(ButtonSize::Compact)
                    .compact()
                    .label("Delete Now")
                    .accessible_as(Role::Button, format!("Delete {name} Now"))
                    .disabled(self.busy || !e["held"].is_null())
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.confirm_deleted_item(id.clone(), w, cx)),
                    ),
            );
            let mut panel = col().mt(SPACE_8).gap(SPACE_4).child(actions);
            for (index, detail) in details(e).into_iter().enumerate() {
                panel = panel.child(semantics::text(
                    (
                        gpui::ElementId::from(("deleted-detail", i)),
                        index.to_string(),
                    ),
                    detail.clone(),
                    note(detail),
                ));
            }
            body =
                body.child(Description::new(("deleted-entry", i), Role::Group, name).wrap(panel));
        }
        body
    }
    fn step_retention(&mut self, step: i64, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.page != Page::RecentlyDeleted {
            return;
        }
        let current = self
            .retention_field
            .read(cx)
            .value()
            .trim()
            .parse::<i64>()
            .ok()
            .or_else(|| self.data["retentionDays"].as_i64())
            .unwrap_or(30);
        let next = current.saturating_add(step).clamp(1, 365);
        self.retention_field.update(cx, |field, cx| {
            field.focus(w, cx);
            field.set_value(next.to_string(), w, cx);
        });
    }

    pub(super) fn save_retention(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let draft = self.retention_field.read(cx).value().trim().parse::<u64>();
        match draft {
            Ok(days @ 1..=365) => self.act(ManagementAct::SetRetention { days }, cx),
            _ => {
                self.error = Some("Choose between 1 and 365 days.".into());
                cx.notify()
            }
        }
    }
    pub(super) fn confirm_deleted_item(
        &mut self,
        id: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let Some(item) = self.data["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| item["id"] == id && item["held"].is_null())
        else {
            return;
        };
        let name = item["name"].as_str().unwrap_or(id.as_str());
        let view = cx.weak_entity();
        crate::dialog::FileDialog::message(
            format!("Delete “{name}” for Good?"),
            "This permanently removes the item from Recently Deleted. This cannot be undone.",
        )
        .confirm(
            "Delete Now",
            gpui_component::button::ButtonVariant::Danger,
            move |_, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.act(ManagementAct::DeleteRecentlyDeleted { id: id.clone() }, cx);
                });
                true
            },
        )
        .show(w, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_metadata_for_a_deleted_folder_preserves_units_time_and_origin() {
        use chrono::TimeZone;
        let removed = Local
            .with_ymd_and_hms(2025, 11, 17, 13, 5, 0)
            .single()
            .unwrap();
        let data = serde_json::json!({
            "kind": "folder", "connectedFolderName": "Examples",
            "sizeBytes": 10500, "sizeApproximate": true,
            "deletedAt": removed.to_rfc3339(), "restoreBy": removed.to_rfc3339(),
            "uncovered": [{"path":"readme.txt","reason":"excluded"}],
        });
        let lines = details(&data);
        assert_eq!(lines[0], "Folder from Examples · at least 10 KB");
        assert_eq!(lines[1], "Deleted Nov 17, 1:05 PM · Kept until Nov 17");
        assert_eq!(
            lines[2],
            "History could not keep a copy of 1 file: readme.txt (kept out of History)."
        );
        assert_eq!(deleted_size(38), "38 B");
        assert_eq!(deleted_size(1536), "1.5 KB");
        assert_eq!(deleted_size(1280), "1.3 KB");
        assert_eq!(deleted_size(12800), "13 KB");
        assert_eq!(deleted_size(1 << 30), "1.0 GB");
    }
}
