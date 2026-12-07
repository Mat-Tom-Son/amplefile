//! Exercise actual GTK/AT-SPI inside the isolated benchmark display.
use amplefile_computer::ComputerControl;
use serde_json::{json, Value};
use std::{
    io,
    time::{Duration, Instant},
};
fn main() -> io::Result<()> {
    let pid = std::env::args()
        .nth(1)
        .ok_or_else(|| io::Error::other("Supply private fixture PID."))?
        .parse::<u32>()
        .map_err(io::Error::other)?;
    let c = ComputerControl::new();
    let status = c.recheck();
    assert_eq!(status["state"], "ready", "{status}");
    for session in ["first", "second"] {
        c.begin(session)?;
    }
    let call = |session: &str, name: &str, args: Value| -> io::Result<Value> {
        let res = c.call(session, name, args)?;
        if res["isError"] == true {
            return Err(io::Error::other(res.to_string()));
        }
        serde_json::from_str(
            res["content"].as_array().unwrap().last().unwrap()["text"]
                .as_str()
                .unwrap(),
        )
        .map_err(io::Error::other)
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
    let obs = inspect(&root)?;
    let state = obs["stateId"].as_str().unwrap();
    assert!(call(
        "second",
        "observe_ui",
        json!({"root":root,"mode":"semantic"})
    )
    .is_err());
    let search = |id: &str, name: &str| -> io::Result<String> {
        let v = call("first", "search_ui", json!({"stateId":id,"text":name}))?;
        v["result"]["matches"][0]["ref"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| io::Error::other(format!("Missing {name} in {v}")))
    };
    let private = search(state, "Private field")?;
    assert!(call("first", "read_text", json!({"stateId":state,"ref":private})).is_err());
    let title = search(state, "Document title")?;
    let details = call("first", "inspect_ui", json!({"stateId":state,"ref":title}))?;
    assert!(details["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("setText")));
    assert!(
        call(
            "first",
            "expand_ui",
            json!({"stateId":state,"ref":"@e1","depth":3})
        )?["result"]["subtree"]
            .as_array()
            .unwrap()
            .len()
            > 1
    );
    let next = call(
        "first",
        "act_ui",
        json!({"stateId":state,"actions":[{"action":"setText","ref":title,"text":"Winter report"}]}),
    )?;
    assert!(call("first", "inspect_ui", json!({"stateId":state,"ref":title})).is_err());
    let state = next["stateId"].as_str().unwrap();
    let t = search(state, "Document title")?;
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
        json!({"stateId":state,"actions":[{"action":"press","ref":save}],"expect":{"text":"Saved Winter report","timeoutMs":2000}}),
    )?;
    let state = next["stateId"].as_str().unwrap();
    let observed = call(
        "first",
        "wait_for",
        json!({"stateId":state,"text":"Saved Winter report","timeoutMs":1000}),
    )?;
    assert!(observed["stateId"].is_string());
    let shot = c.call("first", "observe_ui", json!({"root":root,"mode":"visual"}))?;
    assert!(shot["content"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["type"] == "image"
            && v["mimeType"] == "image/png"
            && v["data"].as_str().unwrap_or("").len() > 100));
    c.take_over("first");
    assert!(c.begin("first").is_err());
    assert!(c.call("first", "find_roots", json!({})).is_err());
    c.close("second");
    assert!(c.call("second", "find_roots", json!({})).is_err());
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"backend":status["facts"],"toolCalls":["find_roots","observe_ui","search_ui","inspect_ui","expand_ui","act_ui","read_text","wait_for"],"checks":["exact GTK window owned by fixture PID","cross-turn references rejected","secure field unreadable","set actual text through AT-SPI","read bounded text page","button activation changed GTK label","scoped wait observed result","X11 PNG returned","takeover disallows further calls","closed turn cannot recreate session"]})
        )?
    );
    Ok(())
}
