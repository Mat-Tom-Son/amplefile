//! The resident host and the transport validate against the same per-owner tools.
use serde_json::{Value, json};
pub(crate) fn scoped(worker: bool) -> Vec<Value> {
    let text = json!({"type":"string","minLength":1});
    let strings = json!({"type":"array","items":text});
    let number = |max: u64| json!({"type":"integer","minimum":0,"maximum":max});
    let flag = json!({"type":"boolean"});
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}});
    let mut recall = json!({"query":{"type":"string","minLength":1,"maxLength":1000},"kinds":{"type":"array","items":{"enum":["files","chats"]}},"limit":{"type":"integer","minimum":1,"maximum":20}});
    if worker {
        recall["scope"] = json!({"enum":["folder","tree"]});
        recall["exact"] = flag.clone();
        recall["path"] = text.clone()
    } else {
        recall["scope"] = json!({"enum":["everywhere","connected-folder","my-chats"]});
        recall["connectedFolder"] = text.clone();
        recall["includeThisChat"] = flag.clone()
    }
    vec![
        tool(
            "recall",
            "Search this owner's indexed material for bounded excerpts and coverage. Worker tree scope includes nested files. Agent my-chats searches earlier messages.",
            recall,
            &["query"],
        ),
        tool(
            "chat_ask",
            "Ask the person or delegating parent a durable question. An asynchronous question permits independent work.",
            json!({"question":text,"options":strings,"to":{"enum":["person","parent"]},"asynchronous":flag}),
            &["question"],
        ),
        tool(
            "chat_answer",
            "Answer a direct child's question addressed to this Chat.",
            json!({"question":text,"answer":text,"connectedFolder":text}),
            &["question", "answer"],
        ),
        tool(
            "chat_handoff",
            "Assign work to a new or previously delegated Worker Chat. The current Connected Folder is the default.",
            json!({"message":text,"connectedFolder":text,"conversation":text,"files":strings}),
            &["message"],
        ),
        tool(
            "chat_copy",
            "Copy this Worker Chat or one it delegated. An optional message starts work in the copy.",
            json!({"conversation":text,"message":text,"title":text,"connectedFolder":text}),
            &[],
        ),
        tool(
            "chat_wait",
            "Read a direct child's selected results and questions, waiting up to 120 seconds.",
            json!({"task":text,"connectedFolder":text,"seconds":number(120)}),
            &["task"],
        ),
        tool(
            "chat_steer",
            "Redirect a running child Worker after its current step.",
            json!({"task":text,"connectedFolder":text,"message":text}),
            &["task", "message"],
        ),
        tool(
            "chat_stop",
            "Stop a delegated Chat and drain its outstanding tasks and jobs.",
            json!({"conversation":text,"connectedFolder":text}),
            &["conversation"],
        ),
        tool(
            "orchestrator_capabilities",
            "List locally available agent apps and models for a child task.",
            json!({"search":{"type":"string","maxLength":200}}),
            &[],
        ),
        tool(
            "delegate_task",
            "Start a child Chat in this folder with an independent assignment. The child receives only the assignment. Keep the task ID for status or cancellation.",
            json!({"task":text,"target":{"type":"object","properties":{"providerInstanceId":text,"driverKind":text,"model":text},"additionalProperties":false},"title":text,"role":{"enum":["implementation","research","review","design","test","general"]},"mode":{"enum":["async","wait"]},"timeoutMs":number(45000),"clientRequestId":text,"runtimeMode":{"enum":["inherit","full-access"]},"interactionMode":{"enum":["inherit","default"]}}),
            &["task"],
        ),
        tool(
            "task_status",
            "Read the selected result, activity state and any outstanding question for a child you started.",
            json!({"taskId":text}),
            &["taskId"],
        ),
        tool(
            "task_cancel",
            "Stop and drain one child you started and its descendants.",
            json!({"taskId":text,"reason":text,"clientRequestId":text}),
            &["taskId"],
        ),
        tool(
            "amplefile_engine_thread_read",
            "Read this Chat or a directly delegated local Chat, with bounded pages of messages or tool activity.",
            json!({"threadId":text,"view":{"enum":["messages","activity"]},"itemId":text,"textOffset":number(u32::MAX as u64),"afterPosition":{"type":"integer","minimum":-1},"beforePosition":number(u32::MAX as u64),"limit":number(100),"runLimit":number(50),"maxCharsPerItem":number(20000)}),
            &["threadId"],
        ),
        tool(
            "amplefile_engine_thread_send",
            "Send a message to a directly delegated child. Start an idle child or steer its live turn.",
            json!({"threadId":text,"message":text,"mode":{"enum":["auto","steer"]},"clientRequestId":text}),
            &["threadId", "message"],
        ),
        tool(
            "amplefile_engine_thread_wait",
            "Wait for a directly delegated Child for up to 45 seconds, including its dependent work.",
            json!({"threadId":text,"runId":text,"timeoutMs":number(45000),"untilDelegatedWorkSettled":flag}),
            &["threadId"],
        ),
        tool(
            "amplefile_engine_pending_request",
            "List or read eligible live questions. Answer only a directly delegated child's question.",
            json!({"action":{"enum":["list","read","respond"]},"threadId":text,"requestId":text,"answers":{"type":"object"}}),
            &["action"],
        ),
        tool(
            "tool_search",
            "Find product tools by name or purpose and obtain their argument schemas.",
            json!({"query":{"type":"string","maxLength":500}}),
            &["query"],
        ),
        tool(
            "tool_call",
            "Invoke a discovered product tool by exact name.",
            json!({"name":text,"arguments":{"type":"object"}}),
            &["name"],
        ),
        tool(
            "generate_image",
            "Make a picture with the selected image provider or Codex. The Chat keeps it inline. A relative path also saves it to the folder.",
            json!({"prompt":{"type":"string","minLength":1,"maxLength":32000},"path":text,"shape":{"enum":["wide","square","tall"]},"temporary":flag,"references":{"type":"array","maxItems":4,"items":text},"model":{"type":"object","properties":{"provider":text,"id":text},"required":["provider","id"],"additionalProperties":false}}),
            &["prompt"],
        ),
    ]
}
pub(crate) fn validate(schema: &Value, value: &Value) -> std::io::Result<()> {
    let fail = || crate::invalid("The tool arguments do not match its schema.");
    if schema["enum"]
        .as_array()
        .is_some_and(|choices| !choices.contains(value))
    {
        return Err(fail());
    }
    match schema["type"].as_str() {
        Some("object") => {
            let map = value.as_object().ok_or_else(fail)?;
            if schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|k| k.as_str().is_none_or(|key| !map.contains_key(key)))
            {
                return Err(fail());
            }
            for (k, v) in map {
                if let Some(child) = schema["properties"].get(k) {
                    validate(child, v)?
                } else if schema["additionalProperties"] == false {
                    return Err(fail());
                }
            }
        }
        Some("array") => {
            let a = value.as_array().ok_or_else(fail)?;
            if schema["maxItems"]
                .as_u64()
                .is_some_and(|n| a.len() as u64 > n)
            {
                return Err(fail());
            }
            for item in a {
                validate(&schema["items"], item)?
            }
        }
        Some("string") => {
            let n = value.as_str().ok_or_else(fail)?.chars().count() as u64;
            if schema["minLength"].as_u64().is_some_and(|m| n < m)
                || schema["maxLength"].as_u64().is_some_and(|m| n > m)
            {
                return Err(fail());
            }
        }
        Some("integer" | "number") => {
            let n = value.as_f64().ok_or_else(fail)?;
            if schema["type"] == "integer" && !value.is_i64() && !value.is_u64()
                || schema["minimum"].as_f64().is_some_and(|m| n < m)
                || schema["maximum"].as_f64().is_some_and(|m| n > m)
            {
                return Err(fail());
            }
        }
        Some("boolean") if !value.is_boolean() => return Err(fail()),
        _ => {}
    }
    Ok(())
}
