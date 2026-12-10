//! Rank the Engine and host tools together using the released tool search.
use serde_json::{Value, json};

const MAX_RESULTS: usize = 10;
const PROXY_BUDGET: usize = 8_000;
const ENGINE_TOOLS: &[&str] = &[
    "orchestrator_capabilities",
    "delegate_task",
    "task_status",
    "task_cancel",
    "amplefile_engine_background_wait",
    "amplefile_engine_thread_read",
    "amplefile_engine_thread_send",
    "amplefile_engine_thread_wait",
    "amplefile_engine_pending_request",
];

fn within_budget(preceding: &[Value], candidate: &Value) -> crate::EngineResult<bool> {
    // JSON arrays add one byte per comma between results.
    let initial = r#"{"tools":[]}"#.len() + preceding.len();
    let used = preceding.iter().try_fold(initial, |size, tool| {
        serde_json::to_vec(tool).map(|bytes| size + bytes.len())
    })?;
    Ok(used + serde_json::to_vec(candidate)?.len() <= PROXY_BUDGET)
}

pub(super) fn search(tools: Vec<Value>, query: &str, proxy: bool) -> crate::EngineResult<Value> {
    let normalized = query.to_lowercase();
    let terms = normalized
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|term| !term.is_empty())
        .collect::<Vec<_>>();
    let mut ranked = tools
        .into_iter()
        .filter_map(|tool| {
            let name = tool["name"].as_str()?.to_lowercase();
            if matches!(name.as_str(), "tool_search" | "tool_call") {
                return None;
            }
            let description = tool["description"].as_str()?.to_lowercase();
            let score = terms
                .iter()
                .map(|term| {
                    if *term == name {
                        100
                    } else if name.contains(term) {
                        3
                    } else if description.contains(term) {
                        1
                    } else {
                        0
                    }
                })
                .sum::<u32>();
            let order = ENGINE_TOOLS
                .iter()
                .position(|tool| *tool == name)
                .unwrap_or(ENGINE_TOOLS.len());
            (score > 0).then_some((std::cmp::Reverse(score), order, tool))
        })
        .collect::<Vec<_>>();
    ranked.sort_by_key(|(score, order, _)| (*score, *order));
    let top = ranked
        .into_iter()
        .take(MAX_RESULTS)
        .map(|(_, _, tool)| tool)
        .collect::<Vec<_>>();
    if !proxy {
        return Ok(json!({"tools":top.into_iter().map(|tool| json!({
            "name":tool["name"],"description":tool["description"]
        })).collect::<Vec<_>>()}));
    }
    if let Some(exact) = top.iter().find(|tool| tool["name"] == normalized.trim()) {
        return Ok(json!({"tools":[exact]}));
    }
    let mut result = Vec::new();
    for tool in top {
        if within_budget(&result, &tool)? {
            result.push(tool);
            continue;
        }
        let name = &tool["name"];
        let description: String = tool["description"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect();
        let compact = json!({"name":name,"description":format!(
            "{description} Search the exact tool name {} for its input schema.",
            name.as_str().unwrap_or_default()
        )});
        if within_budget(&result, &compact)? {
            result.push(compact);
            continue;
        }
        break;
    }
    Ok(json!({"tools":result}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_and_host_matches_use_release_scores_and_proxy_schema_budget() -> std::io::Result<()> {
        let tool = |name, description: &str, size| {
            json!({
                "name":name, "description":description, "inputSchema":{"example":"a".repeat(size)}
            })
        };
        let catalog = vec![
            tool("job_output", "Read command results", 700),
            tool("chat_wait", "Read a child task result", 9000),
            tool("task_status", "Read a child task result", 7000),
            tool("tool_call", "Call a tool", 10),
            tool("request_checklist", "Show the task checklist", 40),
        ];
        let search_names = |q, proxy| -> std::io::Result<Vec<String>> {
            let value = search(catalog.clone(), q, proxy)?;
            Ok(value["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["name"].as_str().unwrap().to_owned())
                .collect())
        };
        assert_eq!(
            search_names("chat_wait, task!", false)?,
            ["chat_wait", "task_status", "request_checklist"]
        );
        assert_eq!(search_names("CALL tool", false)?, Vec::<String>::new());
        assert_eq!(search_names(" task_STATUS ", true)?, ["task_status"]);
        let exact = search(catalog.clone(), "  CHAT_WAIT  ", true)?;
        assert_eq!(
            exact["tools"][0]["inputSchema"]["example"]
                .as_str()
                .unwrap()
                .len(),
            9000
        );
        let broad = search(catalog, "task, chat_wait, job", true)?;
        assert!(serde_json::to_vec(&broad)?.len() <= PROXY_BUDGET);
        assert!(broad["tools"][0].get("inputSchema").is_none());
        assert!(
            broad["tools"][0]["description"]
                .as_str()
                .unwrap()
                .ends_with("Search the exact tool name chat_wait for its input schema.")
        );
        Ok(())
    }
}
