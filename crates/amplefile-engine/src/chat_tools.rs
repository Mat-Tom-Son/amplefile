use crate::{
    Engine, QuestionInput, TurnRecord, TurnRequest, Uuid,
    child_tools::{field, strings},
    invalid,
    requests::missing,
};
use amplefile_core::Registry;
use serde_json::{Value, json};
use std::{io, time::Duration};

impl Engine {
    pub(super) fn chat_tool(
        &self,
        r: &TurnRecord,
        id: Uuid,
        name: &str,
        a: &Value,
    ) -> io::Result<Value> {
        let scope = r.connected_folder_id.as_deref();
        let task = r.request.id;
        let registry = Registry::load(&self.inner.store.base)?;
        let named = a["connectedFolder"]
            .as_str()
            .map(|s| registry.select(s))
            .transpose()?;
        match name {
            "chat_ask" => self.ask_with_options(
                id,
                scope,
                task,
                QuestionInput {
                    text: field(a, "question")?,
                    options: &strings(a, "options")?,
                    respondent: a["to"].as_str().unwrap_or("parent"),
                    asynchronous: a["asynchronous"] == true,
                },
            ),
            "chat_report" => self.report(id, scope, task, a.clone()),
            "chat_answer" => {
                let question = field(a, "question")?;
                let (q, child) = self.answered_question(scope, question)?;
                if q["respondent"] != "parent"
                    || child["parentRequestId"].as_str() != r.request_id.as_deref()
                    || named.is_some_and(|f| child["owner"]["connectedFolderId"] != f.id)
                {
                    return Err(invalid("Choose a child's question addressed to this task."));
                }
                let next = self.answer_or_queue(id, scope, question, field(a, "answer")?)?;
                Ok(
                    json!({"questionId":question,"continuationTaskId":next.map(|t|t.request.id),"accepted":true}),
                )
            }
            "chat_handoff" => {
                let to = named
                    .map(|f| f.id.as_str())
                    .or(scope)
                    .ok_or_else(|| invalid("Choose a destination Connected Folder."))?;
                let (child, copied, checkpoint) = self.handoff_files(
                    id,
                    scope,
                    task,
                    to,
                    a["conversation"].as_str(),
                    field(a, "message")?,
                    &strings(a, "files")?,
                )?;
                Ok(
                    json!({
                        "taskId": child.request.id,
                        "conversationId": child.request.chat_id,
                        "connectedFolderId": to,
                        "requestId": child.request_id,
                        "copied": copied,
                        "checkpointId": checkpoint
                    }),
                )
            }
            "chat_wait" | "chat_steer" | "chat_stop" => {
                let by_chat = name == "chat_stop";
                let child = self.child_for(
                    r,
                    if by_chat { "conversationId" } else { "taskId" },
                    field(a, if by_chat { "conversation" } else { "task" })?,
                )?;
                let child_scope = child["connectedFolderId"].as_str();
                if named.is_some_and(|f| Some(f.id.as_str()) != child_scope) {
                    return Err(missing());
                }
                let key = child["taskId"].as_str().ok_or_else(missing)?;
                if name == "chat_wait" {
                    self.child_status(
                        r,
                        key,
                        Duration::from_secs_f64(
                            a["seconds"].as_f64().unwrap_or(0.0).clamp(0.0, 120.0),
                        ),
                        false,
                    )
                } else if name == "chat_steer" {
                    self.steer(
                        id,
                        child_scope,
                        key.parse().map_err(|_| missing())?,
                        field(a, "message")?,
                    )
                } else {
                    self.stop(key.parse().map_err(|_| missing())?)?;
                    Ok(
                        json!({"conversationId":child["conversationId"],"taskId":key,"aborted":true}),
                    )
                }
            }
            "chat_copy" => {
                let folder = named
                    .map(|f| f.id.as_str())
                    .or(scope)
                    .ok_or_else(|| invalid("Choose a Connected Folder."))?;
                let chat = a["conversation"]
                    .as_str()
                    .or_else(|| (!r.is_agent).then_some(r.request.chat_id.as_str()))
                    .ok_or_else(|| invalid("Choose a child Chat to copy."))?;
                self.authorize_copy(folder, chat, Some(task), None)?;
                let mut result = self.copy_chat(id, folder, chat, a["title"].as_str())?;
                if let Some(prompt) = a["message"].as_str() {
                    let chat = result["conversation"]["id"].as_str().ok_or_else(missing)?;
                    let f = registry.select(folder)?;
                    let selected = self.resolve_model(Some(folder), Some(chat))?;
                    let t = self.start_worker_from(
                        TurnRequest {
                            id,
                            chat_id: chat.into(),
                            cwd: f.root.clone(),
                            harness: selected.id,
                            prompt: prompt.into(),
                            model: Some(selected.model),
                        },
                        folder,
                        "system",
                        Some(task),
                    )?;
                    result["taskId"] = json!(t.request.id);
                }
                Ok(result)
            }
            _ => Err(invalid("Unknown Chat tool.")),
        }
    }
}
