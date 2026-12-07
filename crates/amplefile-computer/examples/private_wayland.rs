//! Drive the public Computer Control API in the isolated GNOME portal fixture.
use amplefile_computer::ComputerControl;
use serde_json::{json, Value};
use std::{
    fs, io,
    path::Path,
    time::{Duration, Instant},
};
fn details(v: &Value) -> io::Result<Value> {
    serde_json::from_str(
        v["content"][0]["text"]
            .as_str()
            .ok_or_else(|| io::Error::other("Missing tool result."))?,
    )
    .map_err(io::Error::other)
}
fn main() -> io::Result<()> {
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
    let result=control.call(owner,"act_ui",json!({"stateId":state,"actions":[{"action":"click","x":500,"y":160},{"action":"typeText","text":"AmpleFile native portal qualification."},{"action":"keypress","keys":["Ctrl","s"]}]}))?;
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
    control.take_over(owner);
    assert_eq!(control.status()["computerSession"]["state"], "idle");
    assert!(lookup().is_err());
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"session":"GNOME Wayland with PipeWire, portal and libei","frame":{"width":o["frame"]["width"],"height":o["frame"]["height"]},"checks":["no grant before the person starts sharing","real GTK portal dialog accepted inside disposable GNOME","input and capture from selected monitor","another accepted turn could not observe this root","actual pointer click, typed text and Ctrl+S persisted expected bytes","old observation rejected","takeover closed the native session and revoked its turn"]})
        )?
    );
    Ok(())
}
