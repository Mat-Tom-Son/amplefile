//! Recreates the visible names, dates and sizes from the supplied window image
//! in an isolated HOME. The product loads the actual registry and transcripts.
use super::*;
use amplefile_core::{
    ChatMessage, ConnectedFolder, Registry, append_chat_message_pinned, update_appearance,
};
fn chat(f: &ConnectedFolder, id: &str, title: &str, time: &str) -> Result<()> {
    append_chat_message_pinned(
        &f.root,
        &f.id,
        id,
        &ChatMessage {
            id: format!("{id}-first"),
            role: "user".into(),
            content: title.into(),
            created_at: time.into(),
            kind: None,
            details: Default::default(),
        },
    )?;
    append_chat_message_pinned(
        &f.root,
        &f.id,
        id,
        &ChatMessage {
            id: format!("{id}-title"),
            role: "system".into(),
            content: title.into(),
            created_at: time.into(),
            kind: Some("conversation_title".into()),
            details: Default::default(),
        },
    )?;
    Ok(())
}
pub fn scenario(dir: &Path, output: &Path) -> Result<()> {
    use std::time::SystemTime;
    let home = dir.join("home/mat");
    let profile = dir.join("state");
    previously_onboarded(&profile)?;
    let folder = home.join("Documents/ThinkPad-Desktop");
    for f in [
        "Desktop",
        "Pictures",
        "Downloads",
        "Documents/ThinkPad-Desktop",
    ] {
        fs::create_dir_all(home.join(f))?;
    }
    fs::create_dir_all(&profile)?;
    let down = Registry::connect(&profile, &home.join("Downloads"))?;
    let local = Registry::connect(&profile, &folder)?;
    for (f, color, icon) in [
        (&down, "#75aaad", "downloads"),
        (&local, "#f46083", "desktop"),
    ] {
        update_appearance(&profile, &f.id, |_| {
            Ok((json!({"schema":1,"color":color,"iconName":icon}), ()))
        })?;
    }
    chat(
        &local,
        "conversation-reference-first",
        "Laptop Customization Overview",
        "2026-12-03T20:00:00Z",
    )?;
    chat(
        &down,
        "conversation-reference-second",
        "Agent Harness Visibility Check",
        "2026-12-02T20:00:00Z",
    )?;
    chat(
        &down,
        "conversation-reference-third",
        "Organizing Downloads Into Folders",
        "2026-12-01T20:00:00Z",
    )?;
    let data = [
        ("appearance", None, "12-03 14:15"),
        ("build_inventory.py", Some(24576), "11-16 20:29"),
        ("concepts", None, "12-02 19:14"),
        ("DESIGN.md", Some(33792), "12-03 14:17"),
        ("DESIGN.md.before-bar-1794882785", Some(3788), "11-16 21:06"),
        (
            "DESIGN.md.before-dockdrag-1794892629",
            Some(8397),
            "11-17 00:11",
        ),
        (
            "DESIGN.md.before-dragfix-1794896403",
            Some(14336),
            "11-17 01:17",
        ),
        (
            "DESIGN.md.before-glasspop-1795529592",
            Some(22528),
            "11-24 09:06",
        ),
        (
            "DESIGN.md.before-launchfx-1794897676",
            Some(22528),
            "11-17 01:38",
        ),
        (
            "DESIGN.md.before-microfix-1795529115",
            Some(24576),
            "11-24 09:13",
        ),
        (
            "DESIGN.md.before-multimon-1795558155",
            Some(26624),
            "11-24 09:22",
        ),
        (
            "DESIGN.md.before-traybox-1794891255",
            Some(6451),
            "11-16 21:35",
        ),
        ("files.json", Some(351232), "11-16 20:29"),
        ("gdm-theme", None, "12-02 23:55"),
        ("history-evidence.txt", Some(6246), "11-16 20:30"),
        ("inventory.json", Some(25600), "11-16 20:29"),
        ("INVENTORY.txt", Some(17408), "11-16 20:29"),
        ("settings", None, "11-16 20:29"),
        ("system-state.json", Some(26624), "11-16 20:29"),
    ];
    for (name, size, ts) in data {
        let path = folder.join(name);
        let file = if let Some(len) = size {
            let file = fs::File::create(path)?;
            file.set_len(len)?;
            file
        } else {
            fs::create_dir(&path)?;
            fs::File::open(path)?
        };
        let when =
            chrono::DateTime::parse_from_str(&format!("2026-{ts} -0500"), "%Y-%m-%d %H:%M %z")?;
        file.set_times(fs::FileTimes::new().set_modified(SystemTime::from(when)))?;
    }
    let binary = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing desktop binary")?
        .join("amplefile-desktop");
    let ready = dir.join("ready.json");
    let mut proc = WindowProcess(
        Command::new(binary)
            .env("GPUI_X11_SCALE_FACTOR", "1.25")
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
            .env("AMPLEFILE_BENCHMARK_READY_FILE", &ready)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("TZ", "America/New_York")
            .env("PATH", "/usr/bin:/bin")
            .arg(folder)
            .spawn()?,
        profile.clone(),
    );
    let mut id = String::new();
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "ThinkPad-Desktop"]).unwrap_or_default();
            !id.is_empty()
        },
        "the reference window",
    )?;
    let id = id.lines().last().ok_or("Missing window id")?.to_owned();
    xd(&[
        "windowmove",
        &id,
        "0",
        "0",
        "windowsize",
        &id,
        "1776",
        "1113",
        "windowfocus",
        &id,
        "mousemove",
        "--window",
        &id,
        "943",
        "946",
    ])?;
    wait_for_first_paint(&id)?;
    wait_until(|| ready.is_file(), "first reference folder row")?;
    let geometry = xd(&["getwindowgeometry", &id])?;
    if !geometry.contains("1776x1113") {
        return Err(format!("Unexpected window geometry: {geometry}").into());
    }
    let mut shot = Command::new("import");
    shot.arg("-window").arg(&id).arg(output);
    run(shot)?;
    let (width, height) = image::image_dimensions(output)?;
    if (width, height) != (1776, 1113) {
        return Err(format!("Incomplete reference capture: {width}×{height}").into());
    }
    xd(&["windowfocus", &id, "key", "--clearmodifiers", "ctrl+q"])?;
    wait_until(
        || proc.0.try_wait().ok().flatten().is_some(),
        "reference window shutdown",
    )?;
    println!("Reference window rendered to {}", output.display());
    Ok(())
}
