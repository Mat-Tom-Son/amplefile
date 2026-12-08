//! Live harness callbacks are transient. Only the person looking at this
//! exact turn can select its offered response. Answers never enter a journal.
use crate::{Engine, Uuid, invalid, lock, requests::missing};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, io};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolActivity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<crate::ChatToolImage>,
    pub id: String,
    pub name: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractionOption {
    pub id: String,
    pub label: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractionQuestion {
    pub id: String,
    pub prompt: String,
    pub options: Vec<InteractionOption>,
    pub allow_text: bool,
    #[serde(default)]
    pub multiple: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interaction {
    pub id: String,
    pub kind: String,
    pub questions: Vec<InteractionQuestion>,
}

impl Interaction {
    fn validate(&self, answers: &Value) -> io::Result<()> {
        let fields = answers
            .as_object()
            .filter(|m| m.len() == self.questions.len())
            .ok_or_else(|| invalid("Answer each question in this interaction."))?;
        for question in &self.questions {
            let value = fields
                .get(&question.id)
                .ok_or_else(|| invalid("Missing interaction answer."))?;
            let selected = match value {
                Value::String(s) => vec![s.as_str()],
                Value::Array(a) if question.multiple => a
                    .iter()
                    .map(|v| v.as_str().ok_or_else(|| invalid("Invalid answer.")))
                    .collect::<io::Result<Vec<_>>>()?,
                _ => return Err(invalid("Invalid interaction answer.")),
            };
            if selected.is_empty()
                || selected.len() > 64
                || selected.iter().any(|s| {
                    s.is_empty()
                        || s.len() > 32768
                        || (!question.allow_text && !question.options.iter().any(|o| &o.id == s))
                })
            {
                return Err(invalid(
                    "Choose an offered response or enter an allowed answer.",
                ));
            }
        }
        Ok(())
    }
}
impl Engine {
    pub fn answer_interaction(
        &self,
        turn: Uuid,
        interaction: &str,
        answers: Value,
    ) -> io::Result<()> {
        let mut state = lock(&self.inner.state);
        let active = state.active.get_mut(&turn).ok_or_else(missing)?;
        let current = active
            .record
            .interaction
            .as_ref()
            .filter(|i| i.id == interaction)
            .ok_or_else(|| invalid("This interaction is no longer waiting."))?;
        current.validate(&answers)?;
        if active.answer.is_some() {
            return Err(invalid("This interaction was already answered."));
        }
        active.answer = Some(answers);
        Ok(())
    }
    pub(crate) fn take_answer(&self, id: Uuid) -> Option<Value> {
        let mut state = lock(&self.inner.state);
        let active = state.active.get_mut(&id)?;
        let answer = active.answer.take()?;
        active.record.interaction = None;
        active.record.native_question = None;
        Some(answer)
    }
}

enum Callback {
    CodexQuestion,
    CodexApproval,
    CodexElicitation(Value),
    Acp,
    ClaudePermission(Value),
    ClaudeQuestion(Value),
    Pi(&'static str),
}
pub(crate) struct Pending {
    pub view: Interaction,
    req: Value,
    kind: Callback,
}
fn choices(value: &Value, id_key: &str, label_key: &str) -> Vec<InteractionOption> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .take(64)
        .filter_map(|v| {
            let id = v[id_key].as_str()?;
            let label = v[label_key].as_str()?;
            Some(InteractionOption {
                id: id.chars().take(1024).collect(),
                label: label.chars().take(1024).collect(),
            })
        })
        .collect()
}
fn permits(title: &str, opts: Vec<InteractionOption>) -> InteractionQuestion {
    InteractionQuestion {
        id: "decision".into(),
        prompt: title.chars().take(4096).collect(),
        options: opts,
        allow_text: false,
        multiple: false,
    }
}
fn opt(id: &str, label: &str) -> InteractionOption {
    InteractionOption {
        id: id.into(),
        label: label.into(),
    }
}
fn values(v: &Value) -> Vec<&str> {
    match v {
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        Value::String(s) => vec![s],
        _ => vec![],
    }
}
/// Only a one-time consent can be represented by the permission card. A URL
/// flow or a form requiring other data must stay with the service that owns it.
fn elicitation_content(params: &Value) -> Option<Value> {
    if params["mode"] != "form" {
        return None;
    }
    let schema = &params["requestedSchema"];
    if schema["type"] != "object" {
        return None;
    }
    let mut content = serde_json::Map::new();
    for (name, field) in schema["properties"].as_object()? {
        let choices = field["enum"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .chain(
                field["oneOf"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|item| item["const"].as_str()),
            );
        if let Some(once) = choices.into_iter().find(|choice| {
            let normalized = choice.to_ascii_lowercase().replace(['-', '_', ' '], "");
            matches!(
                normalized.as_str(),
                "once"
                    | "accept"
                    | "allow"
                    | "approve"
                    | "allowonce"
                    | "approveonce"
                    | "acceptonce"
            )
        }) {
            content.insert(name.clone(), json!(once));
        } else if name.eq_ignore_ascii_case("persist") && field["type"] == "boolean" {
            content.insert(name.clone(), Value::Bool(false));
        }
    }
    if schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|key| key.as_str().is_none_or(|name| !content.contains_key(name)))
    {
        return None;
    }
    Some(Value::Object(content))
}
impl Pending {
    pub(crate) fn parse(v: &Value) -> Option<Self> {
        let p = &v["params"];
        let (req, kind, questions) = match v["method"].as_str() {
            Some("item/tool/requestUserInput") => {
                let qs = p["questions"]
                    .as_array()?
                    .iter()
                    .take(32)
                    .filter_map(|q| {
                        Some(InteractionQuestion {
                            id: q["id"].as_str()?.into(),
                            prompt: q["question"].as_str()?.into(),
                            options: choices(&q["options"], "label", "label"),
                            allow_text: q["isOther"] == true
                                || q["options"].as_array().is_none_or(Vec::is_empty),
                            multiple: false,
                        })
                    })
                    .collect();
                (v.get("id")?.clone(), Callback::CodexQuestion, qs)
            }
            Some("mcpServer/elicitation/request") => {
                let content = elicitation_content(p)?;
                let title = format!("{}: {}", p["serverName"].as_str()?, p["message"].as_str()?);
                (
                    v.get("id")?.clone(),
                    Callback::CodexElicitation(content),
                    vec![permits(
                        &title,
                        vec![opt("accept", "Allow once"), opt("decline", "Deny")],
                    )],
                )
            }
            Some("item/commandExecution/requestApproval" | "item/fileChange/requestApproval") => {
                let mut options = vec![];
                if let Some(opts) = p["availableDecisions"].as_array() {
                    for val in opts {
                        if let Some(id @ ("accept" | "decline" | "cancel")) = val.as_str() {
                            options.push(opt(id, id));
                        }
                    }
                } else {
                    options = vec![opt("accept", "Allow once"), opt("decline", "Deny")];
                }
                let detail = p["command"]
                    .as_str()
                    .or_else(|| p["reason"].as_str())
                    .unwrap_or("Allow the requested file change?");
                (
                    v.get("id")?.clone(),
                    Callback::CodexApproval,
                    vec![permits(detail, options)],
                )
            }
            Some("session/request_permission") => {
                let choices = choices(&p["options"], "optionId", "name");
                (
                    v.get("id")?.clone(),
                    Callback::Acp,
                    vec![permits(
                        p["toolCall"]["title"]
                            .as_str()
                            .unwrap_or("Allow this tool to run?"),
                        choices,
                    )],
                )
            }
            _ if v["type"] == "control_request" && v["request"]["subtype"] == "can_use_tool" => {
                let r = &v["request"];
                let input = r["input"].clone();
                if r["tool_name"] == "AskUserQuestion" {
                    let qs = input["questions"]
                        .as_array()?
                        .iter()
                        .enumerate()
                        .take(32)
                        .map(|(i, q)| InteractionQuestion {
                            id: format!("question-{i}"),
                            prompt: q["question"].as_str().unwrap_or("Question").into(),
                            options: choices(&q["options"], "label", "label"),
                            allow_text: true,
                            multiple: q["multiSelect"] == true,
                        })
                        .collect();
                    (v["request_id"].clone(), Callback::ClaudeQuestion(input), qs)
                } else {
                    let name = r["tool_name"].as_str().unwrap_or("tool");
                    let detail = input["command"]
                        .as_str()
                        .or_else(|| input["file_path"].as_str())
                        .unwrap_or("");
                    (
                        v["request_id"].clone(),
                        Callback::ClaudePermission(input.clone()),
                        vec![permits(
                            &format!("Allow {name}? {detail}"),
                            vec![opt("allow", "Allow once"), opt("deny", "Deny")],
                        )],
                    )
                }
            }
            _ if v["type"] == "extension_ui_request" => {
                let desc = v["title"]
                    .as_str()
                    .or_else(|| v["message"].as_str())
                    .unwrap_or("Question");
                let (options, allow, kind) = match v["method"].as_str()? {
                    "confirm" => (vec![opt("yes", "Yes"), opt("no", "No")], false, "confirm"),
                    "select" => (
                        v["options"]
                            .as_array()?
                            .iter()
                            .take(64)
                            .filter_map(|o| o.as_str().map(|s| opt(s, s)))
                            .collect(),
                        false,
                        "select",
                    ),
                    "input" | "editor" => (vec![], true, "input"),
                    _ => return None,
                };
                let mut q = permits(desc, options);
                q.allow_text = allow;
                (v["id"].clone(), Callback::Pi(kind), vec![q])
            }
            _ => return None,
        };
        let mut ids = HashSet::new();
        if questions.is_empty()
            || questions.iter().any(|q| {
                q.id.len() > 256
                    || q.prompt.len() > 16384
                    || !ids.insert(&q.id)
                    || (!q.allow_text && q.options.is_empty())
            })
        {
            return None;
        }
        let name = if matches!(
            kind,
            Callback::CodexApproval
                | Callback::CodexElicitation(_)
                | Callback::Acp
                | Callback::ClaudePermission(_)
        ) {
            "permission"
        } else {
            "question"
        };
        Some(Self {
            req,
            kind,
            view: Interaction {
                id: Uuid::new_v4().to_string(),
                kind: name.into(),
                questions,
            },
        })
    }
    pub fn answer(self, v: Value) -> Value {
        match self.kind {
            Callback::CodexQuestion => {
                let answers = v
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(k, v)| (k.clone(), json!({"answers":values(v)})))
                    .collect::<serde_json::Map<_, _>>();
                json!({"jsonrpc":"2.0","id":self.req,"result":{"answers":answers}})
            }
            Callback::CodexElicitation(content) => {
                let result = match v["decision"].as_str() {
                    Some("accept") => json!({"action":"accept","content":content}),
                    Some("decline") => json!({"action":"decline"}),
                    _ => json!({"action":"cancel"}),
                };
                json!({"jsonrpc":"2.0","id":self.req,"result":result})
            }
            Callback::CodexApproval => {
                json!({"jsonrpc":"2.0","id":self.req,"result":{"decision":v["decision"]}})
            }
            Callback::Acp => {
                json!({"jsonrpc":"2.0","id":self.req,"result":{"outcome":{"outcome":"selected","optionId":v["decision"]}}})
            }
            Callback::ClaudePermission(input) => {
                let response = if v["decision"] == "allow" {
                    json!({"behavior":"allow","updatedInput":input})
                } else {
                    json!({"behavior":"deny","message":"The person declined."})
                };
                json!({"type":"control_response","response":{"subtype":"success","request_id":self.req,"response":response}})
            }
            Callback::ClaudeQuestion(mut input) => {
                let answers = self
                    .view
                    .questions
                    .iter()
                    .map(|q| (q.prompt.clone(), json!(values(&v[&q.id]).join(", "))))
                    .collect::<serde_json::Map<_, _>>();
                input["answers"] = Value::Object(answers);
                json!({"type":"control_response","response":{"subtype":"success","request_id":self.req,"response":{"behavior":"allow","updatedInput":input}}})
            }
            Callback::Pi("confirm") => {
                json!({"type":"extension_ui_response","id":self.req,"confirmed":v["decision"]=="yes"})
            }
            Callback::Pi(_) => {
                json!({"type":"extension_ui_response","id":self.req,"value":v["decision"]})
            }
        }
    }
}
