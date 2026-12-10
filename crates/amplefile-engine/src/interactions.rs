//! Live harness callbacks are transient. Only the person looking at this
//! exact turn can answer. Accepted answers are recorded with the turn and
//! callbacks are sent only to the live harness.
use crate::{Engine, Uuid, invalid, lock, requests::missing};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    io,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolActivity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<crate::ChatToolImage>,
    pub id: String,
    pub name: String,
    pub status: ToolActivityStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum ToolActivityStatus {
    Running,
    Succeeded,
    Failed,
    Interrupted,
    Other(String),
}

impl ToolActivityStatus {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
            Self::Other(value) => value,
        }
    }
}

impl From<&str> for ToolActivityStatus {
    fn from(status: &str) -> Self {
        Self::from(status.to_owned())
    }
}

impl From<String> for ToolActivityStatus {
    fn from(status: String) -> Self {
        match status.as_str() {
            "running" => Self::Running,
            "succeeded" => Self::Succeeded,
            "failed" => Self::Failed,
            "interrupted" => Self::Interrupted,
            _ => Self::Other(status),
        }
    }
}

impl From<ToolActivityStatus> for String {
    fn from(status: ToolActivityStatus) -> Self {
        match status {
            ToolActivityStatus::Other(value) => value,
            known => known.as_str().into(),
        }
    }
}

impl PartialEq<&str> for ToolActivityStatus {
    fn eq(&self, status: &&str) -> bool {
        self.as_str() == *status
    }
}

impl std::ops::Deref for ToolActivityStatus {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractionOption {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractionQuestion {
    pub id: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    pub options: Vec<InteractionOption>,
    pub allow_text: bool,
    #[serde(default)]
    pub multiple: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_selections: Option<usize>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interaction {
    pub id: String,
    pub kind: String,
    pub questions: Vec<InteractionQuestion>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InteractionAnswer {
    interaction_id: String,
    answers: Value,
    #[serde(default)]
    question_text_by_id: BTreeMap<String, String>,
}

impl Interaction {
    fn validate(&self, answers: &Value) -> crate::EngineResult<()> {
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
                _ => return Err(invalid("Invalid interaction answer.").into()),
            };
            let distinct = selected.iter().copied().collect::<HashSet<_>>().len();
            if distinct < question.min_selections.unwrap_or(1)
                || selected.len() > 64
                || selected.iter().any(|s| {
                    s.trim().is_empty()
                        || s.len() > 32768
                        || (!question.allow_text && !question.options.iter().any(|o| &o.id == s))
                })
            {
                return Err(
                    invalid("Choose an offered response or enter an allowed answer.").into(),
                );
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
    ) -> crate::EngineResult<()> {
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
            return Err(invalid("This interaction was already answered.").into());
        }
        active.record.interaction_answers.push(InteractionAnswer {
            interaction_id: interaction.to_owned(),
            answers: answers.clone(),
            question_text_by_id: current
                .questions
                .iter()
                .map(|question| (question.id.clone(), question.prompt.clone()))
                .collect(),
        });
        if let Err(error) = self.inner.store.save(&active.record) {
            active.record.interaction_answers.pop();
            return Err(error);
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
    ClaudeQuestion(Value),
    Pi(&'static str),
}
pub(crate) struct Pending {
    pub view: Interaction,
    req: Value,
    kind: Callback,
}
fn nonempty_text(value: &Value, key: &str, limit: usize) -> Option<String> {
    value[key]
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .map(|text| text[..text.floor_char_boundary(limit)].to_owned())
}

fn min_selections(question: &Value) -> Option<usize> {
    question["minSelections"]
        .as_u64()
        .filter(|n| question["multiSelect"] == true && (1..=64).contains(n))
        .map(|n| n as usize)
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
                description: nonempty_text(v, "description", 1024),
                preview: nonempty_text(v, "preview", 2048),
            })
        })
        .collect()
}
fn permits(title: &str, opts: Vec<InteractionOption>) -> InteractionQuestion {
    InteractionQuestion {
        id: "decision".into(),
        prompt: title.chars().take(4096).collect(),
        header: None,
        options: opts,
        allow_text: false,
        multiple: false,
        min_selections: None,
    }
}
fn opt(id: &str, label: &str) -> InteractionOption {
    InteractionOption {
        id: id.into(),
        label: label.into(),
        description: None,
        preview: None,
    }
}
fn values(v: &Value) -> Vec<&str> {
    match v {
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        Value::String(s) => vec![s],
        _ => vec![],
    }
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
                        let minimum = min_selections(q);
                        Some(InteractionQuestion {
                            id: q["id"].as_str()?.into(),
                            prompt: q["question"].as_str()?.into(),
                            header: nonempty_text(q, "header", 1024),
                            options: choices(&q["options"], "label", "label"),
                            allow_text: minimum.is_none_or(|n| n < 2)
                                && (q["isOther"] == true
                                    || q["options"].as_array().is_none_or(Vec::is_empty)),
                            multiple: q["multiSelect"] == true,
                            min_selections: minimum,
                        })
                    })
                    .collect();
                (v.get("id")?.clone(), Callback::CodexQuestion, qs)
            }
            _ if v["type"] == "control_request" && v["request"]["subtype"] == "can_use_tool" => {
                let r = &v["request"];
                if r["tool_name"] != "AskUserQuestion" {
                    return None;
                }
                let input = r["input"].clone();
                let qs = input["questions"]
                    .as_array()?
                    .iter()
                    .enumerate()
                    .take(32)
                    .map(|(i, q)| {
                        let minimum = min_selections(q);
                        InteractionQuestion {
                            id: format!("question-{i}"),
                            prompt: q["question"].as_str().unwrap_or("Question").into(),
                            header: nonempty_text(q, "header", 1024),
                            options: choices(&q["options"], "label", "label"),
                            allow_text: minimum.is_none_or(|n| n < 2),
                            multiple: q["multiSelect"] == true,
                            min_selections: minimum,
                        }
                    })
                    .collect();
                (v["request_id"].clone(), Callback::ClaudeQuestion(input), qs)
            }
            _ if v["type"] == "extension_ui_request" => {
                let title = v["title"].as_str().unwrap_or("Question");
                let detail = nonempty_text(v, "message", 4096)
                    .or_else(|| nonempty_text(v, "placeholder", 4096));
                let (options, allow, kind) = match v["method"].as_str()? {
                    "confirm" => (vec![opt("yes", "Yes"), opt("no", "No")], false, "confirm"),
                    "select" => (
                        v["options"]
                            .as_array()?
                            .iter()
                            .take(64)
                            .filter_map(|o| {
                                let value = o.as_str()?;
                                let mut option = opt(value, value);
                                option.description = Some(value.to_owned());
                                Some(option)
                            })
                            .collect(),
                        true,
                        "select",
                    ),
                    "input" | "editor" => (vec![], true, "input"),
                    _ => return None,
                };
                let prompt = if kind == "confirm" {
                    v["title"].as_str().or(detail.as_deref()).unwrap_or(title)
                } else {
                    detail.as_deref().unwrap_or(title)
                };
                let mut q = permits(prompt, options);
                q.allow_text = allow;
                if kind != "confirm" {
                    q.header = Some(detail.map_or_else(|| "Question".into(), |_| title.to_owned()));
                }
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
        Some(Self {
            req,
            kind,
            view: Interaction {
                id: Uuid::new_v4().to_string(),
                kind: "question".into(),
                questions,
            },
        })
    }
    pub fn answer(self, v: Value) -> Value {
        match self.kind {
            Callback::CodexQuestion => {
                let answers = v
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(k, v)| (k.clone(), json!({"answers":values(v)})))
                    .collect::<serde_json::Map<_, _>>();
                json!({"jsonrpc":"2.0","id":self.req,"result":{"answers":answers}})
            }
            Callback::ClaudeQuestion(mut input) => {
                let answers = self
                    .view
                    .questions
                    .iter()
                    .map(|q| (q.prompt.clone(), json!(values(&v[&q.id]).join(", "))))
                    .collect::<serde_json::Map<_, _>>();
                input["answers"] = Value::Object(answers);
                json!({
                    "type": "control_response",
                    "response": {
                        "subtype": "success",
                        "request_id": self.req,
                        "response": {
                            "behavior": "allow",
                            "updatedInput": input
                        }
                    }
                })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_questions_require_the_minimum_number_of_distinct_offered_choices() {
        let field = json!({
            "id": "sources", "question": "Which sources?",
            "multiSelect": true, "minSelections": 2, "isOther": true,
            "options": [{"label": "Annual report"}, {"label": "Workshop notes"}]
        });
        for (event, id) in [
            (
                json!({"id": 1, "method": "item/tool/requestUserInput", "params":{"questions":[field.clone()]}}),
                "sources",
            ),
            (
                json!({"type":"control_request", "request_id":"ask", "request":{
                "subtype":"can_use_tool", "tool_name":"AskUserQuestion", "input":{"questions":[field]}}}),
                "question-0",
            ),
        ] {
            let view = Pending::parse(&event).expect("structured question").view;
            for response in [
                json!("Annual report"),
                json!(["Annual report", "Annual report"]),
                json!(["Annual report", "Unlisted"]),
            ] {
                assert!(view.validate(&json!({id: response})).is_err(), "{response}");
            }
            assert!(
                view.validate(&json!({id: ["Annual report", "Workshop notes"]}))
                    .is_ok()
            );
        }
    }
}
