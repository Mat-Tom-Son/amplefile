//! Exercise actual GTK/AT-SPI inside the isolated benchmark display.
use amplefile_computer::ComputerControl;
use serde_json::{json, Value};
use std::{
    io,
    time::{Duration, Instant},
};
fn missing(field: &str) -> io::Error {
    io::Error::other(format!(
        "Missing or invalid {field} in the Computer Control reply."
    ))
}

fn main() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    if std::env::args().nth(1).as_deref() == Some("--linux-computer-helper") {
        return amplefile_computer::run_linux_helper();
    }
    let pid = std::env::args()
        .nth(1)
        .ok_or_else(|| io::Error::other("Supply private fixture PID."))?
        .parse::<u32>()
        .map_err(io::Error::other)?;
    let c = ComputerControl::new();
    let status = c.recheck();
    assert_eq!(status["state"], "ready", "{status}");
    if std::env::var_os("AMPLEFILE_TEST_WAYLAND_OUTLINE").is_some() {
        c.begin("wayland-outline")?;
        let roots = c.call("wayland-outline", "find_roots", json!({"pid":pid}))?;
        let roots: Value = serde_json::from_str(
            roots["content"][0]["text"]
                .as_str()
                .ok_or_else(|| missing("text"))?,
        )?;
        let observed = c.call(
            "wayland-outline",
            "observe_ui",
            json!({"root":roots["roots"][0]["ref"],"mode":"visual"}),
        )?;
        assert!(
            observed["structuredContent"]["nodeCount"]
                .as_u64()
                .ok_or_else(|| missing("nodeCount"))?
                > 0
        );
        assert_eq!(
            observed["content"]
                .as_array()
                .ok_or_else(|| missing("content"))?
                .len(),
            1
        );
        c.close("wayland-outline");
        println!("PASS a Wayland visual request returns the application's accessibility outline.");
        return Ok(());
    }
    assert!(c.status().get("computerSession").is_none());
    let roots_tool = amplefile_computer::catalog()
        .iter()
        .find(|tool| tool["name"] == "find_roots")
        .ok_or_else(|| missing("find_roots tool schema"))?;
    let root_kind = &roots_tool["inputSchema"]["properties"]["kind"];
    let kinds = root_kind["enum"]
        .as_array()
        .ok_or_else(|| missing("enum"))?;
    assert!(!kinds.contains(&json!("shared_screen")));
    assert_eq!(root_kind["description"], "Filter by root kind.");
    for session in ["first", "second"] {
        c.begin(session)?;
    }
    let call = |session: &str, name: &str, args: Value| -> io::Result<Value> {
        let res = c.call(session, name, args)?;
        if res["isError"] == true {
            return Err(io::Error::other(res.to_string()));
        }
        if let Some(detail) = res.get("structuredContent") {
            return Ok(detail.clone());
        }
        let text = res["content"]
            .as_array()
            .and_then(|content| content.last())
            .and_then(|part| part["text"].as_str())
            .ok_or_else(|| missing("final content text"))?;
        serde_json::from_str(text).map_err(io::Error::other)
    };
    let start = Instant::now();
    let root = loop {
        let v = call(
            "first",
            "find_roots",
            json!({"pid":pid,"text":"AmpleFile accessibility qualification"}),
        )?;
        if let Some(r) = v["roots"][0]["ref"].as_str() {
            break r.to_owned();
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err(io::Error::other("GTK fixture root unavailable."));
        }
        std::thread::sleep(Duration::from_millis(150));
    };
    let inspect = |root: &str| {
        call(
            "first",
            "observe_ui",
            json!({"root":root,"mode":"semantic"}),
        )
    };
    let typo = call(
        "first",
        "find_roots",
        json!({"pid":pid,"text":"AmpleFile acessibility qualification"}),
    )?;
    assert_eq!(typo["roots"][0]["ref"], root, "{typo}");
    let filtered = call(
        "first",
        "find_roots",
        json!({"pid":pid,"text":"Oceanographic observatory"}),
    )?;
    assert_eq!(filtered["totalMatches"], 0, "{filtered}");
    let obs = inspect(&root)?;
    let state = obs["stateId"].as_str().ok_or_else(|| missing("stateId"))?;
    let missing_label = "no such label in the fixture";
    let no_match = c.call(
        "first",
        "search_ui",
        json!({"stateId":state,"text":missing_label}),
    )?;
    assert_eq!(no_match["structuredContent"]["stateId"], state);
    assert_eq!(no_match["structuredContent"]["result"]["totalMatches"], 0);
    assert_eq!(
        no_match["content"]
            .as_array()
            .ok_or_else(|| missing("content"))?
            .len(),
        1
    );
    assert!(call(
        "second",
        "observe_ui",
        json!({"root":root,"mode":"semantic"})
    )
    .is_err());
    #[cfg(target_os = "linux")]
    if let Some(pid_file) = std::env::var_os("AMPLEFILE_TEST_XVFB_PID_FILE") {
        let server = std::fs::read_to_string(pid_file)?
            .trim()
            .parse::<i32>()
            .map_err(io::Error::other)?;
        hung_display(&c, pid, server, &root)?;
        return Ok(());
    }
    let search = |id: &str, name: &str| -> io::Result<String> {
        let v = call("first", "search_ui", json!({"stateId":id,"text":name}))?;
        v["result"]["matches"][0]["ref"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| io::Error::other(format!("Missing {name} in {v}")))
    };
    if std::env::var_os("AMPLEFILE_TEST_EXPANSION_X11").is_some() {
        let roots = call(
            "first",
            "find_roots",
            json!({"pid":pid,"text":"Truncated accessibility fixture"}),
        )?;
        let root = roots["roots"][0]["ref"]
            .as_str()
            .ok_or_else(|| missing("ref"))?;
        inspect(root)?;
        let observed = c.call(
            "first",
            "observe_ui",
            json!({"root":root,"mode":"semantic"}),
        )?;
        let text = observed["content"][0]["text"]
            .as_str()
            .ok_or_else(|| missing("text"))?;
        assert!(
            text.contains("never-looked   (subtree not walked)"),
            "{text}"
        );
        let observed = &observed["structuredContent"];
        let state = observed["stateId"]
            .as_str()
            .ok_or_else(|| missing("stateId"))?;
        assert_eq!(observed["complete"], false);
        let scope = search(state, "Expansion scope")?;
        assert!(search(state, "Scoped row 126").is_err());
        let expanded = call("first", "expand_ui", json!({"stateId":state,"ref":scope}))?;
        let subtree = expanded["result"]["subtree"]
            .as_array()
            .ok_or_else(|| missing("subtree"))?;
        assert_eq!(subtree.len(), 133);
        assert_eq!(subtree[0]["ref"], scope);
        let row = search(state, "Scoped row 126")?;
        assert_eq!(
            call("first", "read_text", json!({"stateId":state,"ref":row}))?["text"],
            "scope value 126"
        );
        c.close("first");
        c.close("second");
        println!(
            "PASS a scoped expansion reads the omitted GTK branch and its refs work for read_text."
        );
        return Ok(());
    }
    let private = search(state, "Private field")?;
    assert!(call("first", "read_text", json!({"stateId":state,"ref":private})).is_err());
    let title = search(state, "Document title")?;
    let fuzzy = call(
        "first",
        "search_ui",
        json!({"stateId":state,"text":"Save documetn"}),
    )?;
    let matched = &fuzzy["result"]["matches"][0];
    assert_eq!(matched["matchReason"], "fuzzy", "{fuzzy}");
    assert!(matched["path"]
        .as_str()
        .ok_or_else(|| missing("path"))?
        .contains("Save document"));
    let details = call("first", "inspect_ui", json!({"stateId":state,"ref":title}))?;
    assert!(details["result"]["capabilities"]
        .as_array()
        .ok_or_else(|| missing("capabilities"))?
        .contains(&json!("setValue")));
    assert!(details["result"]["actions"]
        .as_array()
        .ok_or_else(|| missing("actions"))?
        .contains(&json!("setValue")));
    assert!(details["result"]["path"]
        .as_str()
        .ok_or_else(|| missing("path"))?
        .contains("Document title"));
    let editable = call(
        "first",
        "search_ui",
        json!({"stateId":state,"capability":"textInput","text":"Document title"}),
    )?;
    assert_eq!(editable["result"]["matches"][0]["ref"], title);
    assert!(
        call(
            "first",
            "expand_ui",
            json!({"stateId":state,"ref":"@e1","depth":3})
        )?["result"]["subtree"]
            .as_array()
            .ok_or_else(|| missing("subtree"))?
            .len()
            > 1
    );
    let written = c.call(
        "first",
        "act_ui",
        json!({"stateId":state,"actions":[{"action":"setText","ref":title,"text":"Winter report"}]}),
    )?;
    let next = &written["structuredContent"];
    let diff = written["content"][0]["text"]
        .as_str()
        .ok_or_else(|| missing("text"))?;
    assert!(
        diff.starts_with("Attempted 1 checked UI action in "),
        "{diff}"
    );
    assert!(
        diff.contains("Changes (") && diff.contains("value=\"Winter report\""),
        "{diff}"
    );
    assert!(diff.contains("changed   (acted here)"), "{diff}");
    let original = call("first", "inspect_ui", json!({"stateId":state,"ref":title}))?;
    assert_eq!(original["result"]["name"], "Document title");
    assert!(call(
        "first",
        "act_ui",
        json!({"stateId":state,"actions":[{"action":"setText","ref":title,"text":"Stale input"}]}),
    )
    .is_err());
    let state = next["stateId"].as_str().ok_or_else(|| missing("stateId"))?;
    let t = search(state, "Document title")?;
    assert_eq!(t, title);
    assert_eq!(
        call(
            "first",
            "read_text",
            json!({"stateId":state,"ref":t,"offset":7})
        )?["text"],
        "report"
    );
    let save = search(state, "Save document")?;
    let next = call(
        "first",
        "act_ui",
        json!({
            "stateId": state,
            "actions": [
                {
                    "action": "press",
                    "ref": save
                }
            ],
            "expect": {
                "text": "Saved Winter report",
                "timeoutMs": 2000
            }
        }),
    )?;
    let state = next["stateId"].as_str().ok_or_else(|| missing("stateId"))?;
    let observed = c.call(
        "first",
        "wait_for",
        json!({"stateId":state,"text":"Saved Winter report","timeoutMs":1000}),
    )?;
    let successor = observed["structuredContent"]["stateId"]
        .as_str()
        .ok_or_else(|| missing("successor state"))?;
    assert_eq!(
        observed["content"],
        json!([{"type":"text","text":format!(
            "Condition appeared.\n(no element changes)\nUse stateId {successor} for subsequent actions and queries."
        )}])
    );
    let shot = c.call("first", "observe_ui", json!({"root":root,"mode":"visual"}))?;
    assert!(shot["content"]
        .as_array()
        .ok_or_else(|| missing("content"))?
        .iter()
        .any(|v| v["type"] == "image"
            && v["mimeType"] == "image/png"
            && v["data"].as_str().unwrap_or("").len() > 100));
    if std::env::var_os("AMPLEFILE_TEST_CARET_X11").is_some() {
        let state = shot["structuredContent"]["stateId"]
            .as_str()
            .ok_or_else(|| missing("stateId"))?;
        let title = search(state, "Document title")?;
        let inserted = call(
            "first",
            "act_ui",
            json!({"stateId":state,"actions":[
                {"action":"setText","ref":title,"text":"iiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiii"},
                {"action":"click","ref":title},
                {"action":"typeText","text":"abc"}
            ]}),
        )?;
        let state = inserted["stateId"]
            .as_str()
            .ok_or_else(|| missing("stateId"))?;
        let title = search(state, "Document title")?;
        let details = call("first", "inspect_ui", json!({"stateId":state,"ref":title}))?;
        let value = details["result"]["value"]
            .as_str()
            .ok_or_else(|| missing("value"))?;
        let (left, right) = value
            .split_once("abc")
            .ok_or_else(|| missing("inserted text"))?;
        assert!(!left.is_empty() && !right.is_empty(), "{value}");
        let shot = call("first", "observe_ui", json!({"root":root,"mode":"visual"}))?;
        let state = shot["stateId"].as_str().ok_or_else(|| missing("stateId"))?;
        let rect = &details["result"]["rect"];
        let x = rect["x"].as_f64().ok_or_else(|| missing("x"))?
            + rect["w"].as_f64().ok_or_else(|| missing("w"))? / 2.0;
        let y = rect["y"].as_f64().ok_or_else(|| missing("y"))?
            + rect["h"].as_f64().ok_or_else(|| missing("h"))? / 2.0;
        call(
            "first",
            "act_ui",
            json!({"stateId":state,"actions":[
                {"action":"click","x":x,"y":y},
                {"action":"keypress","keys":["Return"]}
            ],"expect":{"text":format!("Saved {value}"),"timeoutMs":1500}}),
        )?;
        println!("PASS a ref click places the caret and Return follows the focused field.");
        c.close("first");
        c.close("second");
        return Ok(());
    }
    let inactive_x11 = std::env::var_os("AMPLEFILE_TEST_INACTIVE_X11").is_some();
    if inactive_x11 {
        let before = call(
            "first",
            "find_roots",
            json!({"pid":pid,"text":"AmpleFile accessibility qualification"}),
        )?;
        assert_eq!(before["roots"][0]["focused"], false, "{before}");
        let state = shot["structuredContent"]["stateId"]
            .as_str()
            .ok_or_else(|| io::Error::other("Missing visual observation."))?;
        let button = search(state, "Save document")?;
        let rect = call("first", "inspect_ui", json!({"stateId":state,"ref":button}))?["result"]
            ["rect"]
            .clone();
        let x = rect["x"].as_f64().ok_or_else(|| missing("x"))?
            + rect["w"].as_f64().ok_or_else(|| missing("w"))? / 2.0;
        let y = rect["y"].as_f64().ok_or_else(|| missing("y"))?
            + rect["h"].as_f64().ok_or_else(|| missing("h"))? / 2.0;
        let unobserved = observed["stateId"]
            .as_str()
            .ok_or_else(|| missing("stateId"))?;
        assert!(call(
            "first",
            "act_ui",
            json!({"stateId":unobserved,"actions":[{"action":"click","x":x,"y":y}]})
        )
        .is_err());
        let clicked = call(
            "first",
            "act_ui",
            json!({
                "stateId": state,
                "actions": [
                    {
                        "action": "click",
                        "x": x,
                        "y": y
                    }
                ],
                "expect": {
                    "text": "(2)",
                    "timeoutMs": 1200
                }
            }),
        )?;
        assert!(clicked["stateId"].is_string());
        let after = call(
            "first",
            "find_roots",
            json!({"pid":pid,"text":"AmpleFile accessibility qualification"}),
        )?;
        assert_eq!(after["roots"][0]["focused"], true, "{after}");
        let timeout = c.call(
            "first",
            "wait_for",
            json!({"stateId":clicked["stateId"],"text":"not present anywhere","timeoutMs":100}),
        )?;
        assert!(timeout["structuredContent"]["stateId"].is_string());
        assert!(timeout["content"][0]["text"]
            .as_str()
            .ok_or_else(|| missing("text"))?
            .starts_with("Timed out after 100ms waiting for condition."));
    }
    let sparse_x11 = std::env::var_os("AMPLEFILE_TEST_SPARSE_X11").is_some();
    if sparse_x11 {
        let roots = call(
            "first",
            "find_roots",
            json!({"pid":pid,"text":"Sparse controls fixture"}),
        )?;
        let result = c.call(
            "first",
            "observe_ui",
            json!({"root":roots["roots"][0]["ref"]}),
        )?;
        let view = &result["structuredContent"];
        let trigger = view["outline"]
            .as_array()
            .ok_or_else(|| missing("outline"))?
            .iter()
            .find(|node| node["name"] == "Trigger sparse update")
            .ok_or_else(|| missing("sparse update trigger"))?;
        let successor = c.call(
            "first",
            "act_ui",
            json!({
                "stateId":view["stateId"],
                "actions":[{"action":"press","ref":trigger["ref"]}],
            }),
        )?;
        for observed in [&result, &successor] {
            let content = observed["content"]
                .as_array()
                .ok_or_else(|| missing("content"))?;
            assert!(
                content.iter().any(|part| part["text"]
                    .as_str()
                    .is_some_and(|text| { text.contains("Most outline nodes are unlabeled") })),
                "{}",
                observed["structuredContent"]
            );
            assert!(content
                .iter()
                .any(|part| part["type"] == "image" && part["mimeType"] == "image/png"));
        }
        assert_eq!(
            successor["isError"], false,
            "{}",
            successor["structuredContent"]
        );
        let next = successor["structuredContent"]["stateId"]
            .as_str()
            .ok_or_else(|| missing("stateId"))?;
        search(next, "Action delivered")?;

        let closing = call(
            "first",
            "find_roots",
            json!({"pid":pid,"text":"Close target fixture"}),
        )?;
        let closing = inspect(
            closing["roots"][0]["ref"]
                .as_str()
                .ok_or_else(|| missing("ref"))?,
        )?;
        let id = closing["stateId"]
            .as_str()
            .ok_or_else(|| missing("stateId"))?;
        let button = search(id, "Close this fixture")?;
        let closed = c.call(
            "first",
            "act_ui",
            json!({
                "stateId":id,
                "actions":[{"action":"press","ref":button}],
                "expect":{"text":"Close this fixture","until":"absent","timeoutMs":200}
            }),
        )?;
        assert_eq!(closed["isError"], false, "{closed}");
        let delivery = closed["content"][0]["text"]
            .as_str()
            .ok_or_else(|| missing("text"))?;
        assert!(
            delivery.contains("The action was delivered")
                && delivery.contains("closed before a successor observation")
        );
        assert_eq!(closed["structuredContent"]["postcondition"], "verified");
    }
    let visual = call("first", "observe_ui", json!({"root":root,"mode":"visual"}))?;
    let visual_id = visual["stateId"]
        .as_str()
        .ok_or_else(|| missing("stateId"))?;
    let search_visual = |text| {
        c.call(
            "first",
            "search_ui",
            json!({"stateId":visual_id,"text":text}),
        )
    };
    let existing = search_visual("Save document")?;
    assert_eq!(existing["structuredContent"]["stateId"], visual_id);
    let escalated = search_visual(missing_label)?;
    let successor = &escalated["structuredContent"]["stateId"];
    assert!(successor.is_string());
    assert_ne!(successor, visual_id);
    assert_eq!(
        escalated["content"]
            .as_array()
            .ok_or_else(|| missing("content"))?
            .len(),
        1
    );
    assert!(escalated["content"][0]["text"]
        .as_str()
        .ok_or_else(|| missing("text"))?
        .ends_with(concat!(
            "Found 0 outline matches; returned 0. ",
            "Text recognition was run for this search after the outline had no matches.\n",
        )));
    assert_eq!(
        search_visual(missing_label)?["structuredContent"]["stateId"],
        visual_id
    );
    let roots = call(
        "first",
        "find_roots",
        json!({"pid":pid,"text":"AmpleFile accessibility qualification"}),
    )?;
    let observed = inspect(
        roots["roots"][0]["ref"]
            .as_str()
            .ok_or_else(|| missing("ref"))?,
    )?;
    let id = observed["stateId"]
        .as_str()
        .ok_or_else(|| missing("stateId"))?;
    let save = search(id, "Save document")?;
    let same = call(
        "first",
        "act_ui",
        json!({
            "stateId":id,
            "actions":[{"action":"press","ref":save}],
            "expect":{"text":"Saved Winter report","timeoutMs":200}
        }),
    )?;
    assert_eq!(same["postcondition"], "preexisting");
    let id = same["stateId"].as_str().ok_or_else(|| missing("stateId"))?;
    let title = search(id, "Document title")?;
    let reverted = c.call(
        "first",
        "act_ui",
        json!({
            "stateId":id, "actions":[{"action":"setText","ref":title,"text":"revert fixture"}]
        }),
    )?;
    assert_eq!(
        reverted["structuredContent"]["outcome"], "did not work",
        "{reverted}"
    );
    c.take_over("first");
    assert!(c.begin("first").is_err());
    assert!(c.call("first", "find_roots", json!({})).is_err());
    c.close("second");
    assert!(c.call("second", "find_roots", json!({})).is_err());
    let mut checks = vec![
        "exact GTK window owned by fixture PID",
        "fuzzy root search preserved the ref across a narrower query",
        "fuzzy search returned the right AT-SPI button with its path",
        "search refreshed a visual look once after no actionable match and preserved a semantic look",
        "cross-turn references rejected",
        "secure field unreadable",
        "set actual text through AT-SPI",
        "read bounded text page",
        "button activation changed GTK label",
        "unchanged refs persisted and act reported modified values as a diff",
        "preexisting postcondition and reverted setText were distinguished",
        "scoped wait observed result",
        "X11 PNG returned",
        "X11 catalog omits the Shared Screen root kind",
        "X11 Settings status has no desktop sharing note",
        "takeover disallows further calls",
        "closed turn cannot recreate session",
    ];
    if inactive_x11 {
        checks.extend([
            "coordinate click activated the inactive window and changed its GTK label",
            "semantic observation refused a coordinate click",
            "timeout returned the current observation and a readable headline",
        ]);
    }
    if sparse_x11 {
        checks.push("fused observation and action successor both carried a PNG for the mostly unlabeled window");
        checks.push(
            "dialog close reported delivered action and verified absence even without a successor",
        );
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "backend": status["facts"],
            "toolCalls": ["find_roots", "observe_ui", "search_ui", "inspect_ui", "expand_ui", "act_ui", "read_text", "wait_for"],
            "checks": checks
        }))?
    );
    Ok(())
}

#[cfg(target_os = "linux")]
fn hung_display(
    control: &ComputerControl,
    window_pid: u32,
    server: i32,
    root: &str,
) -> io::Result<()> {
    struct Paused(i32);
    impl Drop for Paused {
        fn drop(&mut self) {
            // SAFETY: this is the positive PID of the private Xvfb paused below.
            unsafe { libc::kill(self.0, libc::SIGCONT) };
        }
    }
    let look = control.call("first", "observe_ui", json!({"root":root,"mode":"visual"}))?;
    let state = &look["structuredContent"]["stateId"];
    assert!(look["content"]
        .as_array()
        .is_some_and(|parts| parts.iter().any(|part| part["type"] == "image")));
    // SAFETY: the wrapper supplies its own Xvfb PID. Short-circuiting prevents
    // group signals and excludes PID 1.
    if server <= 1 || unsafe { libc::kill(server, libc::SIGSTOP) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let paused = Paused(server);
    let start = Instant::now();
    let result = control.call(
        "first",
        "act_ui",
        json!({"stateId":state,"actions":[{"action":"click","x":15,"y":15}]}),
    )?;
    let elapsed = start.elapsed();
    drop(paused);
    assert!(result["isError"] == true, "{result}");
    let text = result["content"][0]["text"]
        .as_str()
        .ok_or_else(|| missing("action text"))?;
    assert!(
        text.contains("timed out; its external effects are uncertain"),
        "{text}"
    );
    assert!(text.contains("Observe again"), "{text}");
    assert!(
        (Duration::from_secs(12)..Duration::from_secs(23)).contains(&elapsed),
        "{elapsed:?}"
    );
    assert!(control
        .call(
            "first",
            "observe_ui",
            json!({"root":root,"mode":"semantic"})
        )
        .is_err());
    let next = control.call(
        "first",
        "find_roots",
        json!({"pid":window_pid,"text":"AmpleFile accessibility qualification"}),
    )?;
    let fresh = next["structuredContent"]["roots"][0]["ref"]
        .as_str()
        .ok_or_else(|| missing("root after restart"))?;
    assert_ne!(fresh, root);
    let look = control.call("first", "observe_ui", json!({"root":fresh,"mode":"visual"}))?;
    assert!(look["structuredContent"]["stateId"].is_string(), "{look}");
    control.close("first");
    control.close("second");
    println!("PASS hung X11 action reported uncertain effects in {:.1}s, invalidated old refs, and a fresh helper observed the same window.", elapsed.as_secs_f32());
    Ok(())
}
