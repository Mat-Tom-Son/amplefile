use super::*;
use std::io::Write;
/// The private model asks real Pi to invoke its own Engine-provided product
/// helper. The benchmark sees ordinary MCP replies and the canonical journal.
pub(in super::super) fn qualify(app: &mut App, seed: &Value, output: &Path) -> Result<()> {
    let peer = Peer::open(&app.root)?;
    let _window = app.open()?;
    let owner = string(seed, "connectedFolderId")?;
    let chat = string(seed, "conversationId")?;
    let label = format!("AFMCP-{}", std::process::id());
    let tmp = tempfile::Builder::new()
        .prefix("af-mcp-")
        .tempdir_in("/tmp")?;
    let request = |id: u64, method: &str, params: Value| json!({"jsonrpc":"2.0","method":method,"id":id,"params":params});
    let tool = json!({"name":"tool_call","arguments":{"name":"checklist","arguments":{"items":[{"text":"Verified authenticated MCP","status":"done"}]}}});
    let mut input = fs::File::create(tmp.path().join("input.jsonl"))?;
    for req in [
        request(1, "initialize", json!({"protocolVersion":"2025-06-18"})),
        request(2, "tools/list", json!({})),
        request(3, "tools/call", tool.clone()),
        request(3, "tools/call", tool),
        request(
            4,
            "tools/call",
            json!({"name":"recall","arguments":{"query":"fixture","scope":"everywhere"}}),
        ),
    ] {
        writeln!(input, "{req}")?;
    }
    drop(input);
    peer.arm(
        label.clone(),
        "Verified.".into(),
        tmp.path()
            .to_str()
            .ok_or("Fixture path is not UTF-8.")?
            .into(),
        false,
    );
    let sent = app.cli(&[
        "chat",
        "send",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
        "--message",
        &label,
    ])?;
    let task = string(&sent["data"], "taskId")?;
    let wait = app.cli(&[
        "chat",
        "wait",
        "--connected-folder",
        owner,
        "--task",
        task,
        "--timeout",
        "30",
    ])?;
    ensure(
        peer.snapshot().requests == 2,
        "Pi did not complete its native tool call and return to the model.",
    )?;
    let replies = fs::read_to_string(tmp.path().join("answers.jsonl"))?
        .lines()
        .map(serde_json::from_str::<Value>)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    ensure(replies.len() == 5, "Incomplete MCP exchange.")?;
    let names = replies[1]["result"]["tools"]
        .as_array()
        .ok_or("No catalog.")?
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect::<Vec<_>>();
    for name in [
        "recall",
        "generate_image",
        "checklist",
        "chat_children",
        "delegate_task",
        "task_cancel",
        "tool_call",
    ] {
        ensure(names.contains(&name), "Missing named tool.")?
    }
    ensure(
        replies[2]["result"]["isError"] == false
            && replies[2]
                .to_string()
                .contains("Verified authenticated MCP"),
        "Hosted checklist failed.",
    )?;
    ensure(
        replies[3]["result"]["isError"] == true,
        "A repeated MCP request executed twice.",
    )?;
    ensure(
        replies[4]["result"]["isError"] == true,
        "Worker accepted the Agent's recall scope.",
    )?;
    let log = fs::read_to_string(app.root.join("state/requests/requests.jsonl"))?;
    let graph = log
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|v| v["checklist"]["taskId"] == task)
        .ok_or("No matching persisted checklist.")?;
    ensure(
        graph["checklist"]["items"][0]["text"] == "Verified authenticated MCP",
        "Wrong canonical checklist.",
    )?;
    let host = app.cli.parent().unwrap().join("amplefile-engine");
    let report = json!({"scenario":"Pi invokes native Rust MCP using its admitted turn","desktopSha256":sha(&app.desktop)?,"hostSha256":sha(&host)?,"cliSha256":sha(&app.cli)?,"protocolVersion":replies[0]["result"]["protocolVersion"],"tools":names,"modelRequests":peer.snapshot().requests,"proxyCallReachedCanonicalRequest":true,"rejectedReplay":true,"rejectedAgentScope":true,"turnSettled":wait["ok"],"personalCredentials":false});
    serde_json::to_writer_pretty(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)?,
        &report,
    )?;
    println!(
        "PASS external Pi called the native Rust MCP helper, committed its checklist, rejected replay and broad scope, and returned to the model."
    );
    Ok(())
}
