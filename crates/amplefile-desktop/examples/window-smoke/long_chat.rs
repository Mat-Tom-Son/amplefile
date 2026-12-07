use super::*;
pub(crate) use crate::clipboard::Clipboard;
use std::io::Write;
fn drag_first_word(w: &str, y: i32) -> Result<()> {
    xd(&[
        "mousemove",
        "--window",
        w,
        "23",
        &y.to_string(),
        "mousedown",
        "1",
        "sleep",
        "0.065",
        "mousemove",
        "--window",
        w,
        "205",
        &y.to_string(),
        "sleep",
        "0.04",
        "mouseup",
        "1",
        "key",
        "ctrl+c",
    ])?;
    Ok(())
}
fn find_text(w: &str, token: &str, ys: impl Iterator<Item = i32>, clip: &Clipboard) -> Result<()> {
    for y in ys {
        drag_first_word(w, y)?;
        if clip.text()?.contains(token) {
            return Ok(());
        }
    }
    Err(format!("Could not select {token} from the native transcript").into())
}
pub fn scenario(evidence: &Path) -> Result<()> {
    let bin = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing desktop")?
        .join("amplefile-desktop");
    let state = evidence.join("profile");
    let home = evidence.join("home");
    fs::create_dir(&home)?;
    let conversations = state.join("management/.amplefile/conversations");
    fs::create_dir_all(&conversations)?;
    let name = "chat-2000";
    let mut file = io::BufWriter::new(fs::File::create(
        conversations.join(format!("{name}.jsonl")),
    )?);
    for i in 0..2000 {
        let text = if i == 0 {
            "FirstMessageAlpha"
        } else if i == 1999 {
            "LastMessageOmega"
        } else {
            "Intermediate"
        };
        writeln!(
            file,
            "{}",
            json!({"id":format!("message-{i:04}"),"createdAt":"2026-12-01T19:44:50Z","role":if i%2==0{"user"}else{"assistant"},"content":format!("{text} {i:04}\n\nMore text in this message.")})
        )?;
    }
    file.flush()?;
    fs::create_dir_all(state.join("native-window"))?;
    fs::write(
        state.join("native-window/agent-chat.json"),
        serde_json::to_vec(name)?,
    )?;
    let started = Instant::now();
    let proc = Command::new(bin)
        .arg("--agent")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
        .stderr(fs::File::create(evidence.join("window.log"))?)
        .spawn()?;
    let _app = WindowProcess(proc, state.clone());
    let mut w = String::new();
    wait_until(
        || {
            w = xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent$"]).unwrap_or_default();
            !w.is_empty()
        },
        "2,000-message Agent window",
    )?;
    xd(&["windowfocus", &w])?;
    thread::sleep(Duration::from_millis(350));
    capture(&w, evidence, "long-chat-latest.png")?;
    let clipboard = Clipboard::open()?;
    find_text(
        &w,
        "LastMessageOmega",
        (410..634).rev().step_by(5),
        &clipboard,
    )?;
    let first_select_ms = started.elapsed().as_secs_f64() * 1000.;
    xd(&["key", "Home"])?;
    thread::sleep(Duration::from_millis(170));
    capture(&w, evidence, "long-chat-first.png")?;
    find_text(&w, "FirstMessageAlpha", (50..254).step_by(5), &clipboard)?;
    xd(&["key", "End"])?;
    thread::sleep(Duration::from_millis(160));
    find_text(
        &w,
        "LastMessageOmega",
        (410..634).rev().step_by(5),
        &clipboard,
    )?;
    println!(
        "{}",
        json!({"evidence":evidence,"messages":2000,"nativeCopyOfLast":true,"nativeCopyOfFirst":true,"repeatEnd":true,"launchToFirstObservedCopyMs":first_select_ms})
    );
    Ok(())
}
