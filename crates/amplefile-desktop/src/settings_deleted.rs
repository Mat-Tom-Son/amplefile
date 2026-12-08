use super::*;
use chrono::{DateTime, Local};
fn date(value: &Value) -> String {
    value
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Local).format("%b %-d, %Y").to_string())
        .unwrap_or_default()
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
            Some("directory") => "Folder",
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
        let (v, unit) = if bytes >= 1 << 30 {
            (bytes as f64 / (1u64 << 30) as f64, "GB")
        } else if bytes >= 1 << 20 {
            (bytes as f64 / (1u64 << 20) as f64, "MB")
        } else if bytes >= 1024 {
            (bytes as f64 / 1024., "KB")
        } else {
            (bytes as f64, "bytes")
        };
        let estimate = if e["sizeApproximate"] == true {
            "at least "
        } else {
            ""
        };
        line.push_str(&format!(" · {estimate}{v:.1} {unit}"));
    }
    lines.push(line);
    if !e["deletedAt"].is_null() {
        let mut line = format!("Deleted {}", date(&e["deletedAt"]));
        if e["held"].is_null() && !e["restoreBy"].is_null() {
            line.push_str(&format!(" · Kept until {}", date(&e["restoreBy"])))
        }
        lines.push(line);
    }
    if let Some(skipped) = e["uncovered"].as_array().filter(|a| !a.is_empty()) {
        let names = skipped
            .iter()
            .take(3)
            .filter_map(|f| f["path"].as_str())
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!(
            "History could not keep {} {}. {names}",
            skipped.len(),
            if skipped.len() == 1 { "file" } else { "files" }
        ));
    }
    if let Some(n) = e["note"].as_str() {
        lines.push(n.to_owned())
    }
    if !e["held"].is_null() {
        lines.push("Held: AmpleFile could not read all of it. Cannot be deleted here.".into())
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
        let mut body = settings_card().p(px(14.)).gap(px(9.)).child(
            row()
                .flex_wrap()
                .child("Keep Deleted Items For")
                .child(
                    div()
                        .relative()
                        .w(px(52.))
                        .child(Input::new(&self.retention_field))
                        .child(self.access.input_bounds(&self.retention_field, cx)),
                )
                .child("days")
                .child(
                    settings_action("save-retention", "Save")
                        .min_w(px(44.))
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
            body = body.child(note(format!(
                "Some recovery records could not be read. {ids}"
            )));
        }
        let entries = self.data["entries"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if entries.is_empty() {
            return body.child(note("Nothing here."));
        }
        for (i, e) in entries.iter().enumerate() {
            let Some(id) = e["id"].as_str().map(str::to_owned) else {
                continue;
            };
            let name = e["name"].as_str().unwrap_or(&id).to_owned();
            let mut actions = row().child(div().flex_1().truncate().child(name));
            if e["restorable"] == "in-place" {
                let key = id.clone();
                actions = actions.child(
                    Button::new(("restore", i))
                        .compact()
                        .label("Restore")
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
                    .compact()
                    .label("Delete Now")
                    .disabled(self.busy || !e["held"].is_null())
                    .on_click(cx.listener(move |s, _, w, cx| s.review_delete(id.clone(), w, cx))),
            );
            let mut panel = col().mt_2().gap_1().child(actions);
            for detail in details(e) {
                panel = panel.child(note(detail));
            }
            body = body.child(panel);
        }
        body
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
    pub(super) fn review_delete(&mut self, id: String, w: &Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let state = self.state.clone();
        let version = self.version;
        let work = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.management(
                Uuid::new_v4(),
                ManagementAct::ReviewDeletedItem { id },
                Surface::MainWindow,
            )
        });
        self.busy = true;
        cx.notify();
        cx.spawn_in(w,async move |this,w|{
            let outcome=work.await;
            let choice=this.update_in(w,|s,w,cx|{
                if s.version!=version{return None}
                s.busy=false;cx.notify();
                let item=match outcome{Ok(item)=>item,Err(e)=>{s.error=Some(e.to_string());return None}};
                let id=item["id"].as_str()?.to_owned();let review=item["review"].as_str()?.to_owned();
                let question=format!("Delete “{}” for Good?",item["name"].as_str()?);
                let result=w.prompt(gpui::PromptLevel::Critical,&question,Some("This permanently removes the item from Recently Deleted. This cannot be undone."),&["Cancel","Delete Now"],cx);
                Some((id,review,result))
            });
            if let Ok(Some((id,review,answer)))=choice && answer.await==Ok(1){
                let _=this.update(w,|s,cx|s.act(ManagementAct::DeleteReviewedItem{id,review},cx));
            }
        }).detach()
    }
}
