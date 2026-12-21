//! Account and model discovery runs only when a client asks for models. No
//! helper sends a model prompt. Vendor model IDs and reasoning levels come
//! from the installed binary so the app does not need a release to learn one.
use crate::{Engine, Harness, HarnessReadiness, HarnessStatus, lock, process::Wire, protocol};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    io,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Reasoning {
    pub id: String,
    pub levels: Vec<String>,
    pub initial: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub group: Option<String>,
    pub sees_images: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    pub reasoning: Option<Reasoning>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessModels {
    pub status: HarnessStatus,
    pub models: Vec<ModelInfo>,
}

impl HarnessModels {
    pub fn ready(&self) -> bool {
        !self.models.is_empty()
            && matches!(
                self.status.readiness,
                HarnessReadiness::Connected | HarnessReadiness::ProtocolReady
            )
    }
}
fn model(id: &str, name: Option<&str>) -> ModelInfo {
    ModelInfo {
        id: id.into(),
        name: name.unwrap_or(id).into(),
        aliases: vec![],
        group: None,
        sees_images: None,
        context_window: None,
        reasoning: None,
    }
}

// Electron saved some Claude choices without the CLI's date suffix. Only
// accept a short name if it identifies exactly one advertised version.
fn claude_aliases(models: &mut [ModelInfo]) {
    let mut versions = std::collections::HashMap::<String, Vec<usize>>::new();
    for (index, model) in models.iter().enumerate() {
        if let Some((base, date)) = model.id.rsplit_once('-')
            && base.starts_with("claude-")
            && date.len() == 8
            && date.bytes().all(|b| b.is_ascii_digit())
        {
            versions.entry(base.into()).or_default().push(index);
        }
    }
    for (base, versions) in versions {
        if let [index] = versions.as_slice()
            && !models
                .iter()
                .any(|m| m.id == base || m.aliases.contains(&base))
        {
            models[*index].aliases.push(base);
        }
    }
}
#[cfg(test)]
#[test]
fn only_unique_dated_claude_models_get_a_short_name() {
    let mut catalog = [
        "claude-haiku-4-5-20251001",
        "claude-a-20260101",
        "claude-a-20260102",
        "claude-b-20260101",
        "claude-b",
        "claude-sonnet-4-6",
    ]
    .map(|name| model(name, None));
    claude_aliases(&mut catalog);
    assert_eq!(catalog[0].aliases, ["claude-haiku-4-5"]);
    assert!(catalog[1..].iter().all(|model| model.aliases.is_empty()));
    let choices: crate::ModelChoices = serde_json::from_value(json!({
        "version":1, "default":{"id":"claudeAgent","model":"claude-haiku-4-5"},
        "scopes":{}, "chats":{}, "reasoning":{}
    }))
    .unwrap();
    let models = HarnessModels {
        status: HarnessStatus {
            harness: Harness::ClaudeCode,
            readiness: HarnessReadiness::Connected,
            detail: None,
        },
        models: catalog.into_iter().rev().collect(),
    };
    assert_eq!(
        choices.resolve(None, None, &[models]).unwrap().model,
        "claude-haiku-4-5-20251001"
    );
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
fn reasoning(id: &str, levels: Vec<String>, initial: Option<&str>) -> Option<Reasoning> {
    (levels.len() > 1).then(|| Reasoning {
        id: id.into(),
        levels,
        initial: initial.map(str::to_owned),
    })
}
fn pi_reasoning(model: &Value, active: &Value) -> Option<Reasoning> {
    let mut levels = strings(&model["thinkingLevels"]);
    if levels.is_empty() && model["reasoning"] == true {
        let mapping = &model["thinkingLevelMap"];
        for level in ["off", "minimal", "low", "medium", "high", "xhigh", "max"] {
            match mapping.get(level) {
                Some(Value::Null) => continue,
                None if matches!(level, "xhigh" | "max") => continue,
                _ => levels.push(level.to_owned()),
            }
        }
    }
    let active_level = (active["model"]["id"] == model["id"]
        && active["model"]["provider"] == model["provider"])
        .then(|| active["thinkingLevel"].as_str())
        .flatten();
    let initial = active_level
        .or_else(|| model["defaultThinkingLevel"].as_str())
        .filter(|s| levels.iter().any(|l| l == s))
        .or_else(|| levels.first().map(String::as_str))
        .map(str::to_owned);
    reasoning("thinking", levels, initial.as_deref())
}
fn texts<'a>(list: &'a Value, key: &str) -> Vec<&'a str> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v[key].as_str())
        .collect()
}

impl Engine {
    pub fn model_catalog(&self, refresh: bool) -> Vec<HarnessModels> {
        let mut cache = lock(&self.inner.catalog);
        let stale = self
            .inner
            .catalog_stale
            .swap(false, std::sync::atomic::Ordering::AcqRel);
        if !refresh
            && !stale
            && let Some((saved, list)) = &*cache
            && saved.elapsed() < Duration::from_secs(60)
        {
            return list.clone();
        }
        let list = std::thread::scope(|scope| {
            let workers = Harness::ALL.map(|h| (h, scope.spawn(move || self.harness_models(h))));
            workers
                .into_iter()
                .map(|(harness, worker)| {
                    worker.join().unwrap_or_else(|_| HarnessModels {
                        status: HarnessStatus {
                            harness,
                            readiness: HarnessReadiness::Unavailable,
                            detail: Some("Model discovery exited unexpectedly.".into()),
                        },
                        models: Vec::new(),
                    })
                })
                .collect::<Vec<_>>()
        });
        *cache = Some((Instant::now(), list.clone()));
        list
    }
    fn harness_models(&self, h: Harness) -> HarnessModels {
        let program = self.executable(h);
        // Codex returns account status and the model list through one app-server
        // connection. A successful initialize alone does not establish a login.
        let mut status = if h == Harness::Codex && program.is_some() {
            HarnessStatus {
                harness: h,
                readiness: HarnessReadiness::ProtocolReady,
                detail: None,
            }
        } else {
            self.probe(h)
        };
        let mut models = vec![];
        if matches!(
            status.readiness,
            HarnessReadiness::Connected | HarnessReadiness::ProtocolReady
        ) && let Some(program) = program
        {
            match discover(self, &mut status, &program, &self.inner.store.root) {
                Ok(list) => {
                    // Antigravity supplied these options only after an authenticated ACP session/new.
                    if h == Harness::Antigravity && !list.is_empty() {
                        status.readiness = HarnessReadiness::Connected;
                    }
                    if h == Harness::ClaudeCode {
                        // initialize lists local model options even if the vendor
                        // simultaneously discovered its stored login cannot refresh.
                        status = self.probe(h);
                    }
                    if matches!(
                        status.readiness,
                        HarnessReadiness::Connected | HarnessReadiness::ProtocolReady
                    ) {
                        models = list;
                    }
                }
                Err(e) => {
                    status.readiness = if e.kind() == io::ErrorKind::PermissionDenied {
                        HarnessReadiness::SignInNeeded
                    } else {
                        HarnessReadiness::Unavailable
                    };
                    status.detail = Some(e.to_string());
                }
            }
        }
        HarnessModels { status, models }
    }
}
fn discover(
    engine: &Engine,
    status: &mut HarnessStatus,
    program: &Path,
    cwd: &Path,
) -> crate::EngineResult<Vec<ModelInfo>> {
    let h = status.harness;
    let args: &[&str] = match h {
        Harness::Codex => &["app-server", "--listen", "stdio://"],
        Harness::ClaudeCode => &[
            "--print",
            "--verbose",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--setting-sources",
            "project,local",
            "--strict-mcp-config",
        ],
        Harness::Pi => &[
            "--mode",
            "rpc",
            "--no-session",
            "--no-extensions",
            "--no-skills",
            "--no-prompt-templates",
        ],
        Harness::Antigravity if program.file_name().is_some_and(|n| n == "antigravity-acp") => &[],
        Harness::Antigravity => &["acp"],
        Harness::Copilot => &["--acp", "--stdio"],
    };
    let args = if h == Harness::Antigravity {
        crate::setup::auth::antigravity_args(&engine.inner.store.base, program)
    } else {
        args.iter().map(OsString::from).collect::<Vec<_>>()
    };
    let mut wire = Wire::launch_command(
        engine.external_command(h, program)?,
        &args,
        cwd,
        Arc::new(AtomicBool::new(false)),
    )?;
    // A signed-in Claude CLI may spend over 30 seconds refreshing account
    // capabilities before it answers initialize. No inference occurs here.
    let limit = if h == Harness::ClaudeCode { 75 } else { 30 };
    let timeout = Some(Instant::now() + Duration::from_secs(limit));
    let mut models = vec![];
    match h {
        Harness::Codex => {
            status.readiness = crate::probe::codex_account(&mut wire)?;
            if status.readiness == HarnessReadiness::SignInNeeded {
                return Ok(models);
            }
            let mut cursor = Value::Null;
            for _ in 0..16 {
                let page = wire.call(
                    "model/list",
                    json!({"cursor":cursor,"limit":100,"includeHidden":false}),
                )?;
                for m in page["data"].as_array().into_iter().flatten() {
                    if m["hidden"] == true {
                        continue;
                    }
                    let Some(id) = m["id"].as_str() else { continue };
                    let mut entry = model(id, m["displayName"].as_str());
                    if let Some(alias) = m["model"].as_str().filter(|s| s != &id) {
                        entry.aliases.push(alias.into());
                    }
                    entry.reasoning = reasoning(
                        "reasoningEffort",
                        texts(&m["supportedReasoningEfforts"], "reasoningEffort")
                            .into_iter()
                            .map(str::to_owned)
                            .collect(),
                        m["defaultReasoningEffort"].as_str(),
                    );
                    entry.sees_images = m["inputModalities"]
                        .as_array()
                        .map(|v| v.iter().any(|v| v == "image"));
                    if m["isDefault"] == true {
                        models.insert(0, entry);
                    } else {
                        models.push(entry);
                    }
                }
                cursor = page["nextCursor"].clone();
                if cursor.as_str().is_none_or(str::is_empty) {
                    break;
                }
            }
        }
        Harness::ClaudeCode => {
            wire.send(json!({"type":"control_request","request_id":"models","request":{"subtype":"initialize"}}))?;
            wire.close_input();
            loop {
                let v = wire.next(timeout)?;
                let response = &v["response"];
                if response["request_id"] != "models" {
                    continue;
                }
                if response["subtype"] != "success" {
                    return Err(crate::EngineError::failure(
                        "Claude Code could not list its models.",
                    ));
                }
                for m in response["response"]["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    let Some(alias) = m["value"].as_str() else {
                        continue;
                    };
                    let id = m["resolvedModel"].as_str().unwrap_or(alias);
                    if let Some(existing) = models.iter_mut().find(|e| e.id == id) {
                        if alias != id && !existing.aliases.iter().any(|s| s == alias) {
                            existing.aliases.push(alias.into());
                        }
                        if alias != "default"
                            && let Some(label) = m["displayName"].as_str()
                        {
                            existing.name = label.into();
                        }
                        continue;
                    }
                    let mut entry = model(id, m["displayName"].as_str());
                    if id != alias {
                        entry.aliases.push(alias.into())
                    }
                    entry.reasoning = reasoning(
                        "effort",
                        strings(&m["supportedEffortLevels"]),
                        m["defaultEffortLevel"].as_str(),
                    );
                    models.push(entry);
                }
                claude_aliases(&mut models);
                break;
            }
        }
        Harness::Pi => {
            wire.send(json!({"id":"probe","type":"get_state"}))?;
            wire.send(json!({"id":"models","type":"get_available_models"}))?;
            let mut active = Value::Null;
            loop {
                let v = wire.next(timeout)?;
                if v["id"] == "probe" && v["type"] == "response" && v["success"] == true {
                    active = v["data"].clone();
                    continue;
                }
                if v["id"] != "models" || v["type"] != "response" {
                    continue;
                }
                if v["success"] != true {
                    return Err(crate::EngineError::failure("Pi could not list its models."));
                }
                for m in v["data"]["models"].as_array().into_iter().flatten() {
                    let (Some(id), Some(provider)) = (m["id"].as_str(), m["provider"].as_str())
                    else {
                        continue;
                    };
                    let mut entry = model(&format!("{provider}/{id}"), m["name"].as_str());
                    entry.group = Some(provider.into());
                    entry.sees_images = m["input"]
                        .as_array()
                        .map(|list| list.iter().any(|v| v == "image"));
                    entry.reasoning = pi_reasoning(m, &active);
                    entry.context_window = m["contextWindow"].as_u64().filter(|n| *n > 0);
                    models.push(entry);
                }
                // The default is a moving selection owned by Pi. Only offer
                // it when its active model also appears in this account's list.
                if let (Some(provider), Some(id)) = (
                    active["model"]["provider"].as_str(),
                    active["model"]["id"].as_str(),
                ) {
                    let selected = format!("{provider}/{id}");
                    if let Some(mut default) = models.iter().find(|m| m.id == selected).cloned() {
                        default.id = "default".into();
                        default.name = "Pi default".into();
                        models.push(default);
                    }
                }
                break;
            }
        }
        Harness::Antigravity | Harness::Copilot => {
            let info = protocol::acp_init(&mut wire)?;
            protocol::authenticate_acp(&mut wire, &info, h)?;
            let session = wire.call("session/new", json!({"cwd":cwd,"mcpServers":[]}))?;
            if let Some(options) = session["configOptions"].as_array()
                && let Some(selector) = options
                    .iter()
                    .find(|o| o["category"] == "model" || o["id"] == "model")
            {
                fn flatten(options: &Value, group: Option<&str>, list: &mut Vec<ModelInfo>) {
                    for opt in options.as_array().into_iter().flatten() {
                        if opt["options"].is_array() {
                            flatten(&opt["options"], opt["name"].as_str(), list);
                            continue;
                        }
                        if let Some(id) = opt["value"].as_str() {
                            let mut m = model(id, opt["name"].as_str());
                            m.group = group.map(str::to_owned);
                            list.push(m);
                        }
                    }
                }
                flatten(&selector["options"], None, &mut models);
                if let Some(current) = selector["currentValue"].as_str()
                    && let Some(entry) = models.iter_mut().find(|v| v.id == current)
                    && let Some(opt) = options.iter().find(|o| {
                        o["category"] == "thought_level"
                            || o["id"] == "effort"
                            || o["id"] == "thinking"
                    })
                {
                    entry.reasoning = reasoning(
                        opt["id"].as_str().unwrap_or("thinking"),
                        texts(&opt["options"], "value")
                            .into_iter()
                            .map(str::to_owned)
                            .collect(),
                        opt["currentValue"].as_str(),
                    );
                }
            } else {
                for m in session["models"]["availableModels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    if let Some(id) = m["modelId"].as_str() {
                        models.push(model(id, m["name"].as_str()));
                    }
                }
            }
        }
    }
    Ok(models)
}
