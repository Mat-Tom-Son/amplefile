//! On-demand deterministic overview. Headlines contain product labels and
//! public Chat titles. Prompt text, job output and question bodies stay in the
//! records named by the item's references.
use crate::{Engine, TurnStatus, invalid, lock, now, stamp, store};
use amplefile_core::Registry;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::File,
    path::Path,
};

fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn journal(path: &Path, mut f: impl FnMut(Value)) -> crate::EngineResult<()> {
    for row in crate::journal::open_rows(path)? {
        f(row?);
    }
    Ok(())
}
fn clip(t: &str) -> String {
    t.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(180)
        .collect()
}
fn item(
    id: String,
    at: &str,
    kind: &str,
    msg: &str,
    owner: Option<&str>,
    names: &BTreeMap<String, String>,
    mut refs: Value,
) -> Value {
    if let Some(r) = refs.as_object_mut() {
        r.retain(|_, v| !v.is_null());
    }
    let mut i = json!({"id":id,"at":at,"kind":kind,"headline":clip(msg),"ref":refs});
    if let Some(f) = owner {
        i["connectedFolderId"] = f.into();
        i["connectedFolderName"] = names
            .get(f)
            .cloned()
            .unwrap_or_else(|| format!("{f} (removed)"))
            .into();
    }
    i
}
fn key(v: &Value) -> (&str, &str) {
    (field(v, "at"), field(v, "id"))
}
fn cap(mut v: Vec<Value>, max: usize, oldest: bool) -> (Vec<Value>, bool) {
    v.sort_by(|a, b| {
        if oldest {
            key(a).cmp(&key(b))
        } else {
            field(b, "at")
                .cmp(field(a, "at"))
                .then_with(|| field(a, "id").cmp(field(b, "id")))
        }
    });
    let mut seen = HashSet::new();
    v.retain(|r| seen.insert(field(r, "id").to_string()));
    let truncated = v.len() > max;
    v.truncate(max);
    (v, truncated)
}
fn markers(root: &Path) -> Value {
    File::open(root.join("overview-seen.json"))
        .ok()
        .and_then(|f| serde_json::from_reader::<_, Value>(f).ok())
        .filter(|r| r["version"] == 1 && r["surfaces"].is_object())
        .unwrap_or_else(|| json!({"version":1,"surfaces":{}}))
}
impl Engine {
    pub fn mark_overview_seen(&self, surface: &str, cursor: &str) -> crate::EngineResult<Value> {
        if !matches!(surface, "popover" | "main-window")
            || cursor.len() > 720
            || cursor.chars().any(char::is_control)
            || cursor.split_once('/').is_none_or(|(at, id)| {
                chrono::DateTime::parse_from_rfc3339(at).is_err() || id.is_empty()
            })
        {
            return Err(invalid("Invalid overview marker.").into());
        }
        let _guard = lock(&self.inner.choice_writer);
        let root = &self.inner.store.base;
        let mut marks = markers(root);
        let before = marks["surfaces"][surface]["seenThrough"]
            .as_str()
            .unwrap_or("");
        if before >= cursor {
            return Ok(json!({"advanced":false,"seenThrough":before}));
        }
        marks["surfaces"][surface] = json!({"seenThrough":cursor,"updatedAt":stamp(now())});
        store::atomic(
            &root.join("overview-seen.json"),
            &serde_json::to_vec(&marks)?,
        )?;
        Ok(json!({"advanced":true,"seenThrough":cursor}))
    }
    pub fn overview(&self, _since: Option<&str>) -> crate::EngineResult<Value> {
        let root = &self.inner.store.base;
        let ms = now();
        let at = stamp(ms);
        let reg = Registry::load(root)?;
        let names = reg
            .folders()
            .iter()
            .map(|f| (f.id.clone(), f.name.clone()))
            .collect::<BTreeMap<_, _>>();
        let make = |id: String, at: &str, k: &str, msg: &str, owner: Option<&str>, refs: Value| {
            item(id, at, k, msg, owner, &names, refs)
        };
        let mut sections = OverviewSections::default();
        let (requests, questions) = {
            let g = lock(&self.inner.graph);
            (g.list(None), g.open_questions())
        };
        let tasks = match self.list(None) {
            Ok(v) => v,
            Err(_) => {
                sections
                    .unavailable
                    .extend(["kernel-tasks", "settled-turns"]);
                vec![]
            }
        };
        let active = tasks
            .iter()
            .filter(|turn| !turn.status.is_terminal())
            .map(|turn| turn.request.id.to_string())
            .collect();
        let live_chats = tasks
            .iter()
            .filter(|turn| !turn.status.is_terminal())
            .map(|turn| turn.request.chat_id.clone())
            .collect();
        let grouped = sections.add_requests(&make, requests, questions, &active);
        sections.add_turns(&make, &tasks, &grouped);
        sections.add_released_turns(&make, root);
        sections.add_folder_changes(&make, root, &reg, &live_chats);
        sections.add_act_receipts(&make, root);
        sections.add_automation_runs(&make, root);
        sections.finish(root, &at)
    }
}

type MakeItem<'a> = dyn Fn(String, &str, &str, &str, Option<&str>, Value) -> Value + 'a;

#[derive(Default)]
struct OverviewSections {
    running: Vec<Value>,
    needs: Vec<Value>,
    changes: Vec<Value>,
    unavailable: BTreeSet<&'static str>,
}

impl OverviewSections {
    fn add_requests(
        &mut self,
        make: &MakeItem<'_>,
        requests: Vec<crate::requests::RequestRecord>,
        questions: BTreeMap<String, crate::requests::Question>,
        active: &HashSet<String>,
    ) -> HashSet<String> {
        let mut group = HashSet::new();
        let indices = requests
            .iter()
            .map(|r| (r.request_id.as_deref().unwrap_or(""), r))
            .collect::<BTreeMap<_, _>>();
        for r in &requests {
            let rid = r.request_id.as_deref().unwrap_or("");
            let f = r.owner().connected_folder_id.as_deref();
            let chat = &r.owner().conversation_id;
            let first = r.turns.iter().next().map(|t| &t.task_id);
            let refs = json!({"requestId":rid,"taskId":first,"conversationId":chat});
            let top = r.kind.as_deref() == Some("agent")
                || r.child_request_ids.iter().next().is_some()
                || r.question_ids.iter().next().is_some()
                || r.results.iter().next().is_some();
            // A root Worker can finish its turn before a job finishes. Keep
            // its request visible until delivery, without adding another row
            // for a delegated job or making a service keep a request open.
            let job_owner = r.parent_request_id.as_ref().is_none()
                && crate::requests::request_jobs(r).next().is_some();
            if (top || job_owner) && matches!(r.state.as_deref(), Some("working" | "handed_off")) {
                let mut children = 0;
                for v in r.turns.iter().chain(
                    r.child_request_ids
                        .iter()
                        .filter_map(|id| indices.get(id.as_str()))
                        .flat_map(|c| c.turns.iter()),
                ) {
                    let id = v.task_id.as_deref().unwrap_or("");
                    if active.contains(id) {
                        if !r.turns.iter().any(|t| t.task_id.as_deref() == Some(id)) {
                            children += 1;
                        }
                        group.insert(id.to_owned());
                    }
                }
                let mut headline = if r.state.as_deref() == Some("handed_off") {
                    "Handed off"
                } else {
                    "Handling your request"
                }
                .to_owned();
                if children > 0 {
                    headline.push_str(&format!(
                        " — {children} Worker turn{} running",
                        if children == 1 { "" } else { "s" }
                    ));
                }
                self.running.push(make(
                    format!("agent-requests:{rid}"),
                    r.created_at.as_deref().unwrap_or(""),
                    "agent-request",
                    &headline,
                    f,
                    refs.clone(),
                ));
            }
            for q in r.question_ids.iter().filter_map(|id| questions.get(id)) {
                if q.respondent.as_deref() != Some("person") {
                    continue;
                }
                let mut refs = refs.clone();
                refs["questionId"] = json!(q.question_id);
                refs["taskId"] = json!(q.task_id);
                self.needs.push(make(
                    format!(
                        "agent-requests:{rid}:question:{}",
                        q.question_id.as_deref().unwrap_or("")
                    ),
                    q.asked_at.as_deref().unwrap_or(""),
                    "request-question",
                    if f.is_some() {
                        "A Worker is waiting on your answer"
                    } else {
                        "Your request is waiting on your answer"
                    },
                    f,
                    refs,
                ));
            }
            let headline = match r.state.as_deref() {
                Some("done") => "Request done",
                Some("partial") => "Request partly done",
                Some("failed") => "Request failed",
                Some("stopped") => "Request stopped",
                Some("expired") => "Request ran out of time",
                _ => "",
            };
            if top && !headline.is_empty() {
                self.changes.push(make(
                    format!("agent-requests:{rid}"),
                    r.settled_at.as_deref().unwrap_or(""),
                    "request-settled",
                    headline,
                    f,
                    refs,
                ));
            }
        }
        group
    }

    fn add_turns(
        &mut self,
        make: &MakeItem<'_>,
        tasks: &[crate::TurnRecord],
        group: &HashSet<String>,
    ) {
        for t in tasks {
            let id = t.request.id.to_string();
            let f = t.connected_folder_id.as_deref();
            let refs = json!({"taskId":id,"conversationId":t.request.chat_id});
            if let Some(i) = &t.interaction {
                let mut refs = refs.clone();
                refs["questionId"] = json!(i.id);
                self.needs.push(make(
                    format!(
                        "agent-requests:{}:interaction:{}",
                        t.request_id.as_deref().unwrap_or(&id),
                        i.id
                    ),
                    &stamp(t.started_at_ms),
                    "request-question",
                    "A Chat is waiting on your answer",
                    f,
                    refs,
                ));
            }
            if !t.status.is_terminal() {
                if !group.contains(&id) {
                    let (kind, title) = if t.compaction {
                        ("compaction", "Chat compaction running")
                    } else {
                        ("assistant-turn", "Worker turn running")
                    };
                    self.running.push(make(
                        format!("kernel-tasks:{id}"),
                        &stamp(t.started_at_ms),
                        kind,
                        title,
                        f,
                        refs,
                    ));
                }
            } else if !t.compaction {
                let outcome = match t.status {
                    TurnStatus::Succeeded => "succeeded",
                    TurnStatus::Failed => "failed",
                    TurnStatus::Interrupted => "interrupted",
                    TurnStatus::Stopped => "aborted",
                    _ => continue,
                };
                self.changes.push(make(
                    format!("settled-turns:{id}"),
                    &stamp(t.ended_at_ms.unwrap_or(t.started_at_ms)),
                    "turn-settled",
                    &format!("Worker turn {outcome}"),
                    f,
                    refs,
                ));
            }
        }
    }

    fn add_released_turns(&mut self, make: &MakeItem<'_>, root: &Path) {
        let mut old = BTreeMap::new();
        for file in ["turns.1.jsonl", "turns.jsonl"] {
            if journal(&root.join("turns").join(file), |v| {
                if v["schema"] == "amplefile.turn.v1" {
                    old.insert(field(&v, "turnId").to_owned(), v);
                }
            })
            .is_err()
            {
                self.unavailable.insert("settled-turns");
            }
        }
        for (id, t) in old {
            let state = field(&t, "status");
            if matches!(state, "succeeded" | "failed" | "interrupted" | "aborted") {
                self.changes.push(make(
                    format!("settled-turns:{id}"),
                    field(&t, "updatedAt"),
                    "turn-settled",
                    &format!("Worker turn {state}"),
                    t["connectedFolderId"].as_str(),
                    json!({"taskId":id,"conversationId":t["conversationId"]}),
                ));
            }
        }
    }

    fn add_folder_changes(
        &mut self,
        make: &MakeItem<'_>,
        root: &Path,
        reg: &Registry,
        live_chats: &HashSet<String>,
    ) {
        for f in reg.folders() {
            let own = Some(f.id.as_str());
            match amplefile_core::list_checkpoints(root, &f.root) {
                Ok(checkpoints) => {
                    for c in checkpoints {
                        self.changes.push(make(
                            format!("history-checkpoints:{}:{}", f.id, c.checkpoint_id),
                            &c.created_at,
                            "checkpoint-saved",
                            &format!(
                                "Restore point saved — {}",
                                c.label.as_deref().unwrap_or(&c.reason)
                            ),
                            own,
                            json!({"checkpointId":c.checkpoint_id}),
                        ));
                    }
                }
                Err(_) => {
                    self.unavailable.insert("history-checkpoints");
                }
            }
            let chats = match amplefile_core::list_chats(&f.root) {
                Ok(v) => v,
                Err(_) => {
                    self.unavailable.insert("chats");
                    continue;
                }
            };
            for c in chats {
                let refs = json!({"conversationId":c.id});
                let id = &c.id;
                let title = clip(&c.title);
                let messages = match amplefile_core::read_chat(&f.root, id) {
                    Ok(v) => v,
                    Err(_) => {
                        self.unavailable.insert("chats");
                        continue;
                    }
                };
                if c.archived_at.is_none()
                    && !live_chats.contains(id)
                    && let Some(m) = messages
                        .iter()
                        .rev()
                        .find(|m| matches!(m.role.as_str(), "user" | "assistant"))
                    && m.role == "assistant"
                    && m.details.get("landing").is_some_and(|v| {
                        v["followUpPrompt"]
                            .as_str()
                            .is_some_and(|s| !s.trim().is_empty())
                    })
                {
                    self.needs.push(make(
                        format!("chats:{id}:question"),
                        &m.created_at,
                        "chat-question",
                        &format!("\u{22}{title}\u{22} is waiting on your reply"),
                        own,
                        refs.clone(),
                    ));
                }
                for (n, m) in messages.iter().enumerate() {
                    let (kind, title) = match m.kind.as_deref() {
                        Some("conversation_title")
                            if n != 0
                                && m.details
                                    .get("titleSource")
                                    .and_then(Value::as_str)
                                    .is_some_and(|s| matches!(s, "manual" | "generated")) =>
                        {
                            (
                                "chat-renamed",
                                format!("Chat renamed to \u{22}{}\u{22}", clip(&m.content)),
                            )
                        }
                        Some("conversation_lifecycle") => {
                            let Some(archived) = m.details["lifecycle"]["archived"].as_bool()
                            else {
                                continue;
                            };
                            let name = if archived { "archived" } else { "restored" };
                            ("chat-lifecycle", format!("\u{22}{title}\u{22} {name}"))
                        }
                        _ => continue,
                    };
                    self.changes.push(make(
                        format!("chats:{id}:{}", m.id),
                        &m.created_at,
                        kind,
                        &title,
                        own,
                        refs.clone(),
                    ));
                }
            }
        }
    }

    fn add_act_receipts(&mut self, make: &MakeItem<'_>, root: &Path) {
        for base in ["cli/receipts", "native-host"] {
            for file in ["act.1.jsonl", "act.jsonl"] {
                if journal(&root.join(base).join(file), |v| {
                    if !matches!(v["outcome"].as_str(), Some("ok" | "error")) {
                        return;
                    }
                    let command = field(&v, "command");
                    let msg = if v["outcome"] == "ok" {
                        format!(
                            "Performed {command}{}",
                            if v["checkpointId"].is_string() {
                                " — restore point saved"
                            } else {
                                ""
                            }
                        )
                    } else {
                        format!("{command} failed")
                    };
                    self.changes.push(make(
                        format!("act-receipts:{}", field(&v, "requestId")),
                        field(&v, "at"),
                        "act-performed",
                        &msg,
                        v["connectedFolderId"].as_str(),
                        json!({
                            "requestId": v["requestId"],
                            "taskId": v["taskId"],
                            "checkpointId": v["checkpointId"],
                            "conversationId": v["conversationId"]
                        }),
                    ));
                })
                .is_err()
                {
                    self.unavailable.insert("act-receipts");
                }
            }
        }
    }

    fn add_automation_runs(&mut self, make: &MakeItem<'_>, root: &Path) {
        let mut runs = BTreeMap::new();
        let mut hops = BTreeMap::<String, BTreeMap<String, String>>::new();
        for p in ["receipts.1.jsonl", "receipts.jsonl"] {
            if journal(&root.join("automations").join(p), |r| {
                if let Some(id) = r["runId"].as_str() {
                    if r["scope"] == "run" {
                        runs.insert(id.to_owned(), r);
                    } else if r["scope"] == "hop" {
                        hops.entry(id.into())
                            .or_default()
                            .insert(field(&r, "hopId").into(), field(&r, "outcome").into());
                    }
                }
            })
            .is_err()
            {
                self.unavailable.insert("automation-runs");
            }
        }
        for (id, r) in runs {
            let outcome = field(&r, "outcome");
            let refs = json!({"automationId":r["automationId"],"runId":id});
            let name = r["title"]
                .as_str()
                .map(|s| format!("Automation \u{22}{}\u{22}", clip(s)))
                .unwrap_or_else(|| "Automation run".into());
            if outcome == "accepted" {
                self.running.push(make(
                    format!("automation-runs:{id}"),
                    field(&r, "at"),
                    "automation-run",
                    &format!("{name} running"),
                    None,
                    refs,
                ));
            } else {
                let mut msg = format!("{name} {outcome}");
                if let Some(steps) = hops.get(&id) {
                    msg.push_str(&format!(
                        " — {}/{} steps completed",
                        steps.values().filter(|v| v.as_str() == "succeeded").count(),
                        steps.len()
                    ));
                }
                self.changes.push(make(
                    format!("automation-runs:{id}"),
                    field(&r, "at"),
                    "automation-run-settled",
                    &msg,
                    None,
                    refs,
                ));
            }
        }
    }

    fn finish(self, root: &Path, at: &str) -> crate::EngineResult<Value> {
        let Self {
            running,
            needs,
            changes,
            unavailable,
        } = self;
        let (running, rt) = cap(running, 256, true);
        let (needs, nt) = cap(needs, 256, false);
        let mut kinds = BTreeMap::<String, Vec<Value>>::new();
        for v in changes {
            kinds.entry(field(&v, "kind").into()).or_default().push(v);
        }
        let mut changes = vec![];
        let mut overflow = false;
        for (_, items) in kinds {
            let (kept, trunc) = cap(items, 128, false);
            changes.extend(kept);
            overflow |= trunc;
        }
        let (changes, ct) = cap(changes, 512, false);
        let cursor = changes
            .first()
            .map(|i| format!("{}/{}", field(i, "at"), field(i, "id")))
            .unwrap_or_default();
        let marks = markers(root);
        let mut seen = json!({});
        for s in ["popover", "main-window"] {
            if let Some(c) = marks["surfaces"][s]["seenThrough"].as_str() {
                seen[s] = json!(c);
            }
        }
        Ok(json!({
            "kind": "amplefile.overview.experimental",
            "version": 0,
            "composedAt": at,
            "cursor": cursor,
            "running": running,
            "needsYou": needs,
            "changes": changes,
            "seen": seen,
            "truncated": {
                "running": rt,
                "needsYou": nt,
                "changes": ct||overflow
            },
            "unavailable": unavailable
        }))
    }
}
