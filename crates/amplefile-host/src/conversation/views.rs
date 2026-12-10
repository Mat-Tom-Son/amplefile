//! Wire projections for Chat replies, task status and request inspection.
use amplefile_core::ChatMessage;
use amplefile_engine::{
    EngineChild, Field, Job, LimitHit, Question, RequestRecord, RequestUsage, ResultRecord,
    TurnRecord,
};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MessageView<'a> {
    id: &'a str,
    role: &'a str,
    content: &'a str,
    created_at: &'a str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    interrupted: bool,
}

pub(super) fn message(m: &ChatMessage) -> MessageView<'_> {
    MessageView {
        id: &m.id,
        role: &m.role,
        content: &m.content,
        created_at: &m.created_at,
        interrupted: m.details.get("interruption").is_some_and(|i| !i.is_null()),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RequestRef {
    id: Field<String>,
    root_id: Field<String>,
    kind: Field<String>,
    state: Field<String>,
    depth: Field<u64>,
    connected_folder_id: Field<String>,
    connected_folder_name: Field<String>,
    conversation_id: Field<String>,
    deadline: Field<String>,
    pub(super) open_questions: usize,
    children: usize,
    results: usize,
}

pub(super) fn request_ref(r: &RequestRecord, scope: Option<&str>) -> RequestRef {
    let root_id = if let Some(folder) = scope
        && r.root_id.as_deref() != r.request_id.as_deref()
    {
        format!(
            "parent-{:x}",
            Sha256::digest(serde_json::to_vec(&(folder, &r.root_id)).unwrap_or_default())
        )
        .into()
    } else {
        r.root_id.clone()
    };
    RequestRef {
        id: r.request_id.clone(),
        root_id,
        kind: r.kind.clone(),
        state: r.state.clone(),
        depth: r.depth.clone(),
        connected_folder_id: r.owner().connected_folder_id.clone(),
        connected_folder_name: r.owner().connected_folder_name.clone(),
        conversation_id: r.owner().conversation_id.clone(),
        deadline: r.deadline.clone(),
        open_questions: 0,
        children: r.child_request_ids.iter().len(),
        results: r.results.iter().len(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RequestSummary {
    #[serde(flatten)]
    pub(super) request: RequestRef,
    surface: Field<String>,
    created_at: Field<String>,
    updated_at: Field<String>,
    settled_at: Field<String>,
    continuation_count: Field<u64>,
    limit_hit: Field<LimitHit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    engine_child: Option<EngineChild>,
    task_id: Option<String>,
}

pub(super) fn summary(r: &RequestRecord, scope: Option<&str>) -> RequestSummary {
    RequestSummary {
        request: request_ref(r, scope),
        surface: r.surface.clone(),
        created_at: r.created_at.clone(),
        updated_at: r.updated_at.clone(),
        settled_at: r.settled_at.clone(),
        continuation_count: r.continuation_count.clone(),
        limit_hit: r.limit_hit.clone(),
        engine_child: r.engine_child.as_ref().cloned(),
        task_id: r
            .turns
            .iter()
            .last()
            .and_then(|turn| turn.task_id.as_ref())
            .cloned(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RequestTree {
    #[serde(flatten)]
    pub(super) summary: RequestSummary,
    pub(super) parent_request_id: Field<String>,
    pub(super) parent_task_id: Field<String>,
    pub(super) content: Field<String>,
    pub(super) usage: Field<RequestUsage>,
    pub(super) stop_requested_at: Field<String>,
    pub(super) reconciled_at: Field<String>,
    pub(super) turns: Vec<RequestTurnView>,
    pub(super) jobs: Field<Vec<Job>>,
    pub(super) questions: Vec<Question>,
    pub(super) result_records: Vec<ResultRecord>,
    pub(super) child_requests: Vec<RequestTree>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RequestTurnView {
    pub(super) task_id: Field<String>,
    pub(super) role: Field<String>,
    pub(super) state: Field<String>,
    pub(super) accepted_at: Field<String>,
    pub(super) settled_at: Field<String>,
    pub(super) error: Field<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct QuestionRef<'a> {
    question_id: &'a Field<String>,
    request_id: &'a Field<String>,
    task_id: &'a Field<String>,
    respondent: &'a Field<String>,
    text: &'a Field<String>,
    state: &'a Field<String>,
    asked_at: &'a Field<String>,
    expires_at: &'a Field<String>,
    answer: &'a Field<String>,
    answered_at: &'a Field<String>,
    continuation_task_id: &'a Field<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    asynchronous: bool,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    options: &'a [String],
}

pub(super) fn question_ref(q: &Question) -> QuestionRef<'_> {
    QuestionRef {
        question_id: &q.question_id,
        request_id: &q.request_id,
        task_id: &q.task_id,
        respondent: &q.respondent,
        text: &q.text,
        state: &q.state,
        asked_at: &q.asked_at,
        expires_at: &q.expires_at,
        answer: &q.answer,
        answered_at: &q.answered_at,
        continuation_task_id: &q.continuation_task_id,
        asynchronous: q.asynchronous.as_ref() == Some(&true),
        options: q.options.as_deref().unwrap_or_default(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WaitingRef {
    question_id: Field<String>,
    request_id: Field<String>,
    respondent: Field<String>,
    question: Field<String>,
    asked_at: Field<String>,
    expires_at: Field<String>,
}

pub(super) fn waiting_ref(questions: &[&Question]) -> Option<WaitingRef> {
    let q = questions.iter().min_by_key(|q| q.asked_at.as_deref())?;
    Some(WaitingRef {
        question_id: q.question_id.clone(),
        request_id: q.request_id.clone(),
        respondent: q.respondent.clone(),
        question: q.text.clone(),
        asked_at: q.asked_at.clone(),
        expires_at: q.expires_at.clone(),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SentTurn<'a> {
    task_id: Uuid,
    conversation_id: &'a str,
    message_id: String,
}

pub(super) fn sent(r: &TurnRecord) -> SentTurn<'_> {
    SentTurn {
        task_id: r.request.id,
        conversation_id: &r.request.chat_id,
        message_id: r.user_message_id(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TaskView {
    pub(super) task_id: String,
    pub(super) state: String,
    pub(super) conversation_id: Value,
    pub(super) message_id: Value,
    pub(super) error: Value,
    pub(super) ended_at: Value,
}

#[derive(Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum WaitState {
    Waiting,
    Running,
    #[default]
    Settled,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TaskStatus {
    pub(super) task: TaskView,
    pub(super) request: Option<RequestRef>,
    pub(super) waiting: Option<WaitingRef>,
    pub(super) wait_state: WaitState,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub(super) agent: Option<super::placements::AgentPlacements>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) waiting_for_runtime_answer: bool,
}

impl TaskStatus {
    pub(super) fn unknown(task: &str) -> Self {
        Self {
            task: TaskView {
                task_id: task.into(),
                state: "unknown".into(),
                conversation_id: Value::Null,
                message_id: Value::Null,
                error: Value::Null,
                ended_at: Value::Null,
            },
            request: None,
            waiting: None,
            wait_state: WaitState::Settled,
            agent: None,
            waiting_for_runtime_answer: false,
        }
    }
}

#[derive(serde::Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CopyReply {
    #[serde(default, skip_serializing_if = "Field::is_missing")]
    pub(super) conversation: Field<CopiedConversation>,
    #[serde(skip_deserializing)]
    pub(super) copied_from_conversation_id: String,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub(super) task_id: Option<Uuid>,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub(super) request: Option<RequestRef>,
    #[serde(flatten)]
    pub(super) fields: std::collections::BTreeMap<String, Value>,
}

#[derive(serde::Deserialize, Serialize)]
pub(super) struct CopiedConversation {
    #[serde(default, skip_serializing_if = "Field::is_missing")]
    pub(super) id: Field<Value>,
    #[serde(flatten)]
    fields: std::collections::BTreeMap<String, Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_unknown_task_keeps_nullable_fields_and_omits_optional_status_sections() {
        assert_eq!(
            serde_json::to_value(TaskStatus::unknown("turn-unknown")).unwrap(),
            json!({
                "task": {
                    "taskId": "turn-unknown", "state": "unknown",
                    "conversationId": null, "messageId": null, "error": null, "endedAt": null
                },
                "waitState": "settled", "request": null, "waiting": null
            })
        );
    }
}
