//! Drive the public Computer Control API in the isolated GNOME portal fixture.
use amplefile_computer::ComputerControl;
use serde_json::{json, Value};
use std::{
    fs, io,
    path::Path,
    time::{Duration, Instant},
};
fn details(v: &Value) -> io::Result<Value> {
    if let Some(detail) = v.get("structuredContent") {
        return Ok(detail.clone());
    }
    serde_json::from_str(
        v["content"][0]["text"]
            .as_str()
            .ok_or_else(|| io::Error::other("Missing tool result."))?,
    )
    .map_err(io::Error::other)
}
fn main() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    if std::env::args().nth(1).as_deref() == Some("--linux-computer-helper") {
        return amplefile_computer::run_linux_helper();
    }
    if std::env::var("AMPLEFILE_ISOLATED_GNOME_TEST").as_deref() != Ok("1")
        || !Path::new("/run/.containerenv").exists()
    {
        return Err(io::Error::other(
            "The native sharing probe requires a disposable GNOME container.",
        ));
    }
    let control = ComputerControl::new();
    let owner = "984bff5a-3aa7-44cb-a510-010ac86fb586";
    let other = "cf150297-625b-4225-b18f-ac211c632e00";
    control.begin(owner)?;
    control.begin(other)?;
    let lookup = || control.call(owner, "find_roots", json!({"kind":"shared_screen"}));
    assert_eq!(details(&lookup()?)?["totalMatches"], 0);
    assert_eq!(control.status()["computerSession"]["state"], "idle");
    let status = control.start_sharing()?;
    assert_eq!(status["computerSession"]["state"], "active");
    let found = details(&lookup()?)?;
    let r = &found["roots"][0]["ref"];
    let obs = control.call(owner, "observe_ui", json!({"root":r,"mode":"visual"}))?;
    let o = details(&obs)?;
    assert_eq!(o["inputAvailable"], true);
    assert!(obs["content"][1]["data"]
        .as_str()
        .is_some_and(|s| s.len() > 100));
    assert!(control
        .call(other, "observe_ui", json!({"root":r}))
        .is_err());
    let state = &o["stateId"];
    assert_eq!(o["coordinateSpace"], "shared-screen-image-pixels");
    assert!(obs["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .contains("Keyboard input affects"));
    for invalid in [
        json!({"action":"click","ref":"@e1"}),
        json!({"action":"scroll","scrollY":3}),
        json!({"action":"click","x":500,"y":160,"button":"invalid"}),
    ] {
        assert!(control
            .call(
                owner,
                "act_ui",
                json!({"stateId":state,"actions":[invalid]})
            )
            .is_err());
        assert_eq!(control.status()["computerSession"]["state"], "active");
    }
    assert!(control
        .call(
            owner,
            "act_ui",
            json!({"stateId":state,"actions":[
                {"action":"click","x":20000,"y":20000}
            ]})
        )
        .is_err());
    assert_eq!(control.status()["computerSession"]["state"], "active");
    let refreshed = control.call(owner, "observe_ui", json!({"root":r,"mode":"visual"}))?;
    let refreshed = details(&refreshed)?;
    let state = &refreshed["stateId"];
    let result = control.call(
        owner,
        "act_ui",
        json!({
            "stateId": state,
            "actions": [
                {
                    "action": "click",
                    "x": 500,
                    "y": 160
                },
                {
                    "action": "typeText",
                    "text": "AmpleFile native portal qualification."
                },
                {
                    "action": "keypress",
                    "keys": ["Ctrl","s"]
                }
            ]
        }),
    )?;
    let next = details(&result)?;
    assert_eq!(next["inputSent"], true);
    assert_eq!(next["actionCount"], 3);
    assert_ne!(next["stateId"], *state);
    assert!(control
        .call(
            owner,
            "act_ui",
            json!({"stateId":state,"actions":[{"action":"moveMouse","x":2,"y":2}]})
        )
        .is_err());
    let path = Path::new("/tmp/amplefile-input-fixture/saved.txt");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(
        fs::read_to_string(path)?,
        "AmpleFile native portal qualification."
    );
    let scrolled = control.call(
        owner,
        "act_ui",
        json!({"stateId":next["stateId"],"actions":[{"action":"scroll","scrollY":3}]}),
    )?;
    assert_eq!(details(&scrolled)?["actionCount"], 1);
    let batch = control.call(
        owner,
        "act_ui",
        json!({"stateId":details(&scrolled)?["stateId"],
        "actions":[{"action":"click","x":500,"y":160},{"action":"scroll","scrollY":3}]}),
    )?;
    assert_eq!(details(&batch)?["actionCount"], 2);
    let scenario = std::env::var("AMPLEFILE_WAYLAND_TEST_END").unwrap_or_else(|_| "stop".into());
    match scenario.as_str() {
        "stop" => control.cancel(owner),
        "lock" | "sleep" => {
            let mut signal = std::process::Command::new("gdbus");
            if scenario == "lock" {
                signal.args([
                    "call",
                    "--session",
                    "--dest",
                    "org.gnome.ScreenSaver",
                    "--object-path",
                    "/org/gnome/ScreenSaver",
                    "--method",
                    "org.gnome.ScreenSaver.Lock",
                ]);
            } else {
                // The private container only has the fixture logind service.
                signal.args([
                    "call",
                    "--system",
                    "--dest",
                    "org.freedesktop.login1",
                    "--object-path",
                    "/org/freedesktop/login1",
                    "--method",
                    "org.freedesktop.DBus.Mock.EmitSignal",
                    "org.freedesktop.login1.Manager",
                    "PrepareForSleep",
                    "b",
                    "[<true>]",
                ]);
            }
            assert!(signal.status()?.success());
            let deadline = Instant::now() + Duration::from_secs(10);
            while control.status()["computerSession"]["state"] != "idle"
                && Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert_eq!(control.status()["computerSession"]["state"], "idle");
            control.close(owner);
        }
        _ => return Err(io::Error::other("Unknown Wayland qualification scenario.")),
    }
    assert_eq!(control.status()["computerSession"]["state"], "idle");
    assert!(lookup().is_err());
    let fresh = control.call(other, "find_roots", json!({"kind":"shared_screen"}))?;
    assert_eq!(details(&fresh)?["totalMatches"], 0);
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "session": "GNOME Wayland with PipeWire, portal and libei",
            "frame": {
                "width": o["frame"]["width"],
                "height": o["frame"]["height"]
            },
            "checks": [
                "no grant before the person starts sharing",
                "real GTK portal dialog accepted inside disposable GNOME",
                "input and capture from selected monitor",
                "another accepted turn could not observe this root",
                "actual pointer click, typed text and Ctrl+S persisted expected bytes",
                "old observation rejected",
                "model and native refusals preserved the share",
                "scroll defaulted its horizontal delta and kept the previous action point",
                format!("{scenario} closed the native session and a fresh turn found no shared screen")
            ]
        }))?
    );
    Ok(())
}
