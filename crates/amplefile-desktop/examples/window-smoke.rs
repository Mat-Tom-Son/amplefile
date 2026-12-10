//! Drives the shipped window through X11 input. The executable doubles as a
//! private Claude Code protocol fixture; this proof never spends a model turn.
#[path = "window-smoke/archives.rs"]
mod archives;
#[cfg(target_os = "linux")]
#[path = "support/atspi.rs"]
mod atspi;
#[cfg(target_os = "linux")]
#[path = "window-smoke/background_menu.rs"]
mod background_menu;
#[cfg(target_os = "linux")]
#[path = "window-smoke/chat_focus.rs"]
mod chat_focus;
#[cfg(target_os = "linux")]
#[path = "window-smoke/child_chats.rs"]
#[cfg(target_os = "linux")]
mod child_chats;
#[cfg(target_os = "linux")]
#[path = "support/clipboard.rs"]
mod clipboard;
#[cfg(target_os = "linux")]
#[path = "window-smoke/engine_crash.rs"]
mod engine_crash;
#[path = "window-smoke/engine_lifetime.rs"]
mod engine_lifetime;
#[cfg(target_os = "linux")]
#[path = "window-smoke/file_navigation.rs"]
mod file_navigation;
#[cfg(target_os = "linux")]
#[path = "window-smoke/file_window.rs"]
mod file_window;
#[cfg(target_os = "linux")]
#[path = "window-smoke/folder_actions.rs"]
mod folder_actions;
#[cfg(target_os = "linux")]
#[path = "window-smoke/long_chat.rs"]
mod long_chat;
#[cfg(target_os = "linux")]
#[path = "window-smoke/open_with.rs"]
mod open_with;
#[path = "support/picture_fixture.rs"]
mod picture_fixture;
#[path = "window-smoke/pictures.rs"]
mod pictures;
#[path = "window-smoke/questions.rs"]
mod questions;
#[path = "window-smoke/reference.rs"]
mod reference;
#[cfg(target_os = "linux")]
#[path = "window-smoke/rich_links.rs"]
mod rich_links;
#[cfg(target_os = "linux")]
#[path = "window-smoke/settings.rs"]
mod settings;
#[path = "window-smoke/setup.rs"]
mod setup;
#[cfg(target_os = "linux")]
#[path = "window-smoke/still_running.rs"]
mod still_running;
#[cfg(target_os = "linux")]
#[path = "window-smoke/tour.rs"]
mod tour;
#[cfg(target_os = "linux")]
#[path = "window-smoke/transfer_jobs.rs"]
mod transfer_jobs;
#[cfg(target_os = "linux")]
#[path = "window-smoke/trash_tab.rs"]
mod trash_tab;
#[cfg(target_os = "linux")]
#[path = "window-smoke/tray.rs"]
mod tray;
#[path = "window-smoke/watch.rs"]
mod watch;
use serde_json::{Value, json};
use std::{
    env,
    ffi::OsStr,
    fs,
    io::{self, BufRead},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn peer() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|a| a == "--version") {
        println!("2.0.0");
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "auth") {
        println!("{}", json!({"loggedIn":true}));
        return Ok(());
    }
    let mut pending = false;
    let mut native_child = false;
    for line in io::stdin().lock().lines() {
        let msg: Value = serde_json::from_str(&line?)?;
        if msg["request"]["subtype"] == "set_permission_mode" {
            println!(
                "{}",
                json!({"type":"control_response","response":{"request_id":msg["request_id"],"subtype":"success","response":{"mode":msg["request"]["mode"]}}})
            );
            continue;
        }
        if msg["type"] == "control_request" {
            println!(
                "{}",
                json!({"type":"control_response","response":{"request_id":msg["request_id"],"subtype":"success","response":{"models":[{"value":"smoke-model","displayName":"Fixture Model"}]}}})
            );
            break;
        }
        if msg["type"] == "user" {
            println!(
                "{}",
                json!({"type":"system","subtype":"init","session_id":"fixture-session"})
            );
            if msg.to_string().contains("Wait across closed windows") {
                let gate = PathBuf::from(env::var_os("HOME").ok_or("Missing fixture HOME")?)
                    .join("release-turn");
                if msg.to_string().contains("Crash continuity") {
                    fs::write(gate.with_file_name("turn-started"), b"ready")?;
                }
                wait_until_for(
                    Duration::from_secs(60),
                    || gate.exists(),
                    "fixture released after last window closed",
                )?;
            }
            if msg.to_string().contains("Provider child acceptance") {
                native_child = true;
                pending = true;
                for event in [
                    json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"provider-worker","name":"Agent","input":{"description":"Native researcher","prompt":"Review prices","model":"smoke-model"}}]}}),
                    json!({"type":"assistant","parent_tool_use_id":"provider-worker","message":{"content":[{"type":"tool_use","id":"provider-nested","name":"Agent","input":{"description":"Native reviewer","prompt":"Review tax","model":"smoke-model"}}]}}),
                    json!({"type":"assistant","uuid":"reply-step","parent_tool_use_id":"provider-nested","message":{"content":[{"type":"text","text":"The estimate includes tax."}]}}),
                    json!({"type":"control_request","request_id":"child-question","parent_tool_use_id":"provider-nested","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"Which estimate should I use?","multiSelect":true,"options":[{"label":"Estimate with tax"},{"label":"Estimate without tax"}]}]}}}),
                ] {
                    println!("{event}");
                }
                continue;
            }
            if msg.to_string().contains("Echo this test message") {
                pending = true;
                println!(
                    "{}",
                    json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"tool-1","name":"Read","input":{"file_path":"notes.txt"}}]}})
                );
                println!(
                    "{}",
                    json!({
                        "type": "control_request",
                        "request_id": "native-question",
                        "request": {
                            "subtype": "can_use_tool",
                            "tool_name": "AskUserQuestion",
                            "input": {"questions": [{
                                "question": "Which fixture should I use?",
                                "multiSelect": true,
                                "options": [{"label": "Workshop notes"}, {"label": "Annual report"}]
                            }]}
                        }
                    })
                );
                continue;
            }
        } else if pending {
            if msg["type"] != "control_response"
                || msg["response"]["request_id"]
                    != if native_child {
                        "child-question"
                    } else {
                        "native-question"
                    }
            {
                continue;
            }
            if msg["response"]["response"]["behavior"] != "allow" {
                return Err("Unexpected answer to the native question".into());
            }
            let (question, answer) = if native_child {
                ("Which estimate should I use?", "Estimate with tax")
            } else {
                ("Which fixture should I use?", "Workshop notes")
            };
            if msg["response"]["response"]["updatedInput"]["answers"][question] != answer {
                return Err("The fixture received a different answer".into());
            }
            if native_child {
                println!(
                    "{}",
                    json!({"type":"user","parent_tool_use_id":"provider-worker","message":{"content":[{"type":"tool_result","tool_use_id":"provider-nested","content":"Tax checked."}]}})
                );
                println!(
                    "{}",
                    json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"provider-worker","content":"Prices checked."}]}})
                );
            } else {
                println!(
                    "{}",
                    json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tool-1","content":"Read the fixture."}]}})
                );
            }
        } else {
            continue;
        }
        println!(
            "{}",
            json!({"type":"result","subtype":"success","is_error":false,"session_id":"fixture-session","result":"The native window received this reply."})
        );
        break;
    }
    Ok(())
}
fn run(mut cmd: Command) -> Result<Output> {
    let output = cmd.output()?;
    if !output.status.success() {
        return Err(format!("{cmd:?}: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    Ok(output)
}
fn xd(args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("xdotool");
    // Xvfb runs without a window manager. Focusing a native client alone
    // does not raise it above a dialog left elsewhere in the stack.
    for (i, arg) in args.iter().enumerate() {
        if *arg == "windowfocus"
            && let Some(window) = args.get(i + 1)
        {
            cmd.args(["windowraise", window]);
        }
        cmd.arg(arg);
    }
    Ok(String::from_utf8(run(cmd)?.stdout)?.trim().to_owned())
}
fn previously_onboarded(profile: &Path) -> Result<()> {
    let prefs = profile.join("native-window");
    fs::create_dir_all(&prefs)?;
    fs::write(prefs.join("tour-done.json"), b"true")?;
    Ok(())
}
fn wait_until(ready: impl FnMut() -> bool, what: &str) -> Result<()> {
    wait_until_for(Duration::from_secs(15), ready, what)
}
fn wait_until_for(timeout: Duration, mut ready: impl FnMut() -> bool, what: &str) -> Result<()> {
    let end = Instant::now() + timeout;
    while !ready() {
        if Instant::now() >= end {
            return Err(format!("Timed out waiting for {what}").into());
        }
        thread::sleep(Duration::from_millis(25));
    }
    Ok(())
}
struct WindowProcess(Child, PathBuf);
impl WindowProcess {
    fn file_window(&self, folder: &str) -> Result<String> {
        let pid = self.0.id().to_string();
        let mut window = None;
        wait_until(
            || {
                window = xd(&[
                    "search",
                    "--onlyvisible",
                    "--all",
                    "--pid",
                    &pid,
                    "--name",
                    folder,
                ])
                .ok()
                .and_then(|windows| windows.lines().next().map(str::to_owned));
                window.is_some()
            },
            &format!("the {folder} file window owned by process {pid}"),
        )?;
        window.ok_or_else(|| format!("The {folder} file window disappeared").into())
    }
}
impl Drop for WindowProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        if let Ok(host) = amplefile_host::HostClient::connect(&self.1) {
            let _ = host.shutdown();
        }
    }
}

fn capture(id: &str, dir: &Path, name: &str) -> Result<()> {
    let mut cmd = Command::new("import");
    cmd.arg("-window").arg(id).arg(dir.join(name));
    run(cmd)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn wait_for_first_paint(window: &str) -> Result<()> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        ConnectionExt, EXPOSE_EVENT, EventMask, ExposeEvent, ImageFormat,
    };

    let (display, _) = x11rb::connect(None)?;
    let id = window.parse::<u32>()?;
    let mut pointer_x = "400";
    wait_until(
        || {
            let painted = display
                .get_image(ImageFormat::Z_PIXMAP, id, 24, 24, 16, 16, u32::MAX)
                .ok()
                .and_then(|request| request.reply().ok())
                .is_some_and(|image| {
                    image
                        .data
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|pixel| pixel[..3].iter().any(|&b| b > 12))
                });
            if !painted {
                // Ask the mapped client to expose the patch, then allow its
                // real renderer to present the next frame.
                let _ = display.send_event(
                    false,
                    id,
                    EventMask::EXPOSURE,
                    ExposeEvent {
                        response_type: EXPOSE_EVENT,
                        window: id,
                        x: 24,
                        y: 24,
                        width: 16,
                        height: 16,
                        ..Default::default()
                    },
                );
                let _ = display.flush();
                let _ = xd(&[
                    "windowfocus",
                    window,
                    "mousemove",
                    "--window",
                    window,
                    pointer_x,
                    "280",
                ]);
                pointer_x = if pointer_x == "400" { "410" } else { "400" };
            }
            painted
        },
        "the first painted file-window frame",
    )
}

#[cfg(not(target_os = "linux"))]
fn wait_for_first_paint(window: &str) -> Result<()> {
    wait_until(
        || {
            Command::new("import")
                .args([
                    "-window",
                    window,
                    "-crop",
                    "16x16+24+24",
                    "-depth",
                    "8",
                    "rgb:-",
                ])
                .output()
                .is_ok_and(|image| image.status.success() && image.stdout.iter().any(|&b| b > 12))
        },
        "the first painted file-window frame",
    )
}

#[cfg(target_os = "linux")]
fn open_file_list_background(accessibility: &atspi::Session, name: &str) -> Result<()> {
    let files = accessibility.find_when(atspi::Role::Table, name, atspi::in_active_window)?;
    let (x, y, width, height) = files.screen_bounds(&accessibility.bus)?;
    xd(&[
        "mousemove",
        &(x + width / 2).to_string(),
        &(y + height - 24).to_string(),
        "click",
        "3",
    ])?;
    Ok(())
}

fn drag_between(window: Option<&str>, source: (i32, i32), target: (i32, i32)) -> Result<()> {
    let move_to = |(x, y): (i32, i32)| -> Result<()> {
        let (x, y) = (x.to_string(), y.to_string());
        if let Some(id) = window {
            xd(&["mousemove", "--window", id, &x, &y])?;
        } else {
            xd(&["mousemove", &x, &y])?;
        }
        Ok(())
    };
    move_to(source)?;
    xd(&[
        "mousedown",
        "1",
        "sleep",
        "0.12",
        "mousemove_relative",
        "--",
        "20",
        "2",
        "sleep",
        "0.12",
    ])?;
    move_to(target)?;
    xd(&["sleep", "0.15", "mouseup", "1"])?;
    Ok(())
}

fn attach_display(evidence: &Path) -> Result<()> {
    let own = env::current_exe()?;
    let desktop = own
        .parent()
        .and_then(Path::parent)
        .ok_or("Could not locate desktop executable")?
        .join("amplefile-desktop");
    let profile = evidence.join("profile");
    let folder = evidence.join("Attach Fixture");
    fs::create_dir(&folder)?;
    fs::write(folder.join("Proposal"), "Disposable attachment")?;
    previously_onboarded(&profile)?;
    amplefile_core::Registry::connect(&profile, &folder)?;
    let _app = WindowProcess(
        Command::new(desktop)
            .arg(&folder)
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
            .env_remove("WAYLAND_DISPLAY")
            .spawn()?,
        profile,
    );
    let mut id = String::new();
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^Attach Fixture"]).unwrap_or_default();
            !id.is_empty()
        },
        "the attachment fixture window",
    )?;
    xd(&["windowfocus", &id])?;
    let composer = label_position(&id, evidence, &["Work", "in"], Some((977, 709, 1260, 754)))?;
    let file = label_position(&id, evidence, &["Proposal"], Some((235, 112, 500, 160)))?;
    let chip_region = Some((970, 648, 1260, 732));
    capture(&id, evidence, "before-drag.png")?;
    let before = image_words(&evidence.join("before-drag.png"), chip_region)?;
    assert!(
        before
            .iter()
            .all(|(word, ..)| !word.eq_ignore_ascii_case("Proposal")),
        "the attachment chip was already visible before the drop: {before:?}"
    );
    drag_between(
        Some(&id),
        (file.0 as i32, file.1 as i32),
        (composer.0 as i32, composer.1 as i32),
    )?;
    label_position(&id, evidence, &["Proposal"], chip_region)?;
    capture(&id, evidence, "after-drag.png")?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn window_words(id: &str, dir: &Path) -> Result<String> {
    capture(id, dir, "menu-words.png")?;
    let mut ocr = Command::new("tesseract");
    ocr.arg(dir.join("menu-words.png"))
        .args(["stdout", "--psm", "11", "tsv"]);
    let output = String::from_utf8(run(ocr)?.stdout)?;
    Ok(output
        .lines()
        .filter_map(|line| {
            line.starts_with("5\t")
                .then(|| line.rsplit('\t').next())
                .flatten()
        })
        .collect::<Vec<_>>()
        .join(" "))
}
/// Find a visible label in a screenshot. A wrapped profile path or a different
/// interface font can change control positions even at the same window size.
#[cfg(not(target_os = "linux"))]
fn click_label(window: &str, evidence: &Path, label: &[&str], row_x: Option<u32>) -> Result<()> {
    click_label_in(window, evidence, label, row_x, None, "1")
}
fn click_label_in(
    window: &str,
    evidence: &Path,
    label: &[&str],
    row_x: Option<u32>,
    region: Option<(u32, u32, u32, u32)>,
    button: &str,
) -> Result<()> {
    let (x, y) = label_position(window, evidence, label, region)?;
    xd(&[
        "mousemove",
        "--window",
        window,
        &row_x.unwrap_or(x).to_string(),
        &y.to_string(),
        "click",
        button,
    ])?;
    Ok(())
}
fn window_place(window: &str, evidence: &Path, name: &str) -> Result<()> {
    let words = name.split_whitespace().collect::<Vec<_>>();
    label_position(window, evidence, &words, Some((270, 38, 690, 115)))?;
    Ok(())
}

fn label_position(
    window: &str,
    evidence: &Path,
    label: &[&str],
    region: Option<(u32, u32, u32, u32)>,
) -> Result<(u32, u32)> {
    label_position_excluding_suffix(window, evidence, label, region, None)
}

fn label_position_excluding_suffix(
    window: &str,
    evidence: &Path,
    label: &[&str],
    region: Option<(u32, u32, u32, u32)>,
    excluded_suffix: Option<&str>,
) -> Result<(u32, u32)> {
    let position = |words: &[(String, u32, u32)]| {
        for (start, matched) in words.windows(label.len()).enumerate() {
            if let Some(suffix) = excluded_suffix
                && let Some(next) = words.get(start + label.len())
                && next.2.abs_diff(matched[0].2) < 10
                && next.1 > matched[0].1
                && next.0.eq_ignore_ascii_case(suffix)
            {
                continue;
            }
            if region.is_none_or(|(l, t, r, b)| {
                (l..r).contains(&matched[0].1) && (t..b).contains(&matched[0].2)
            }) && matched
                .iter()
                .zip(label)
                .all(|(word, expected)| word.0.eq_ignore_ascii_case(expected))
                && matched
                    .iter()
                    .all(|word| word.2.abs_diff(matched[0].2) < 10)
            {
                let (.., x, y) = matched[0];
                return Some((x, y));
            }
        }
        None
    };
    let image = evidence.join("locate-control.png");
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        capture(window, evidence, "locate-control.png")?;
        let words = image_words(&image, region)?;
        if let Some(point) = position(&words) {
            return Ok(point);
        }
        // Contrast normalization can erase white text on a selected blue row.
        // Search the original frame with the same coordinate bounds as a fallback.
        if region.is_some()
            && let Some(point) = position(&image_words(&image, None)?)
        {
            return Ok(point);
        }
        if Instant::now() >= until {
            return Err(format!("Label {label:?} was not visible. Recognized {words:?}").into());
        }
        thread::sleep(Duration::from_millis(100));
    }
}
fn image_words(
    image: &Path,
    region: Option<(u32, u32, u32, u32)>,
) -> Result<Vec<(String, u32, u32)>> {
    // A low-contrast placeholder can disappear during full-window text segmentation.
    // Normalize only the searched region. Convert its coordinates back before clicking.
    let (source, left, top, scale) = if let Some((l, t, r, b)) = region {
        let source = image.with_file_name("locate-region.png");
        let mut preprocess = Command::new("magick");
        preprocess
            .arg(image)
            .args([
                "-crop",
                &format!("{}x{}+{l}+{t}", r - l, b - t),
                "+repage",
                "-colorspace",
                "gray",
                "-auto-level",
                "-negate",
                "-resize",
                "200%",
            ])
            .arg(&source);
        run(preprocess)?;
        (source, l, t, 2)
    } else {
        (image.to_owned(), 0, 0, 1)
    };
    let words = Command::new("tesseract")
        .arg(&source)
        .args(["stdout", "--psm", "11", "tsv"])
        .output()?;
    if !words.status.success() {
        return Err(String::from_utf8_lossy(&words.stderr).into_owned().into());
    }
    let tsv = String::from_utf8(words.stdout)?;
    Ok(tsv
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.splitn(12, '\t').collect();
            if fields.len() != 12 || fields[0] != "5" {
                return None;
            }
            Some((
                fields[11]
                    .trim()
                    .trim_matches(['.', '…', '‘', '’', '“', '”', '\'', '"'])
                    .to_owned(),
                left + (fields[6].parse::<u32>().ok()? + fields[8].parse::<u32>().ok()? / 2)
                    / scale,
                top + (fields[7].parse::<u32>().ok()? + fields[9].parse::<u32>().ok()? / 2) / scale,
            ))
        })
        .collect())
}
fn sample_pdf(path: &Path) -> Result<()> {
    use std::io::Write;
    let stream = b"0 1 1 rg 0 0 120 80 re f";
    let mut out = b"%PDF-1.4\n".to_vec();
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80] /Resources << >> /Contents 4 0 R >>"
            .to_vec(),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            stream.len(),
            std::str::from_utf8(stream)?
        )
        .into_bytes(),
    ];
    let mut offsets = vec![];
    for (i, obj) in objects.into_iter().enumerate() {
        offsets.push(out.len());
        writeln!(out, "{} 0 obj", i + 1)?;
        out.extend(obj);
        out.extend(b"\nendobj\n");
    }
    let start = out.len();
    out.extend(b"xref\n0 5\n0000000000 65535 f \n");
    for offset in offsets {
        writeln!(out, "{offset:010} 00000 n ")?;
    }
    writeln!(
        out,
        "trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF"
    )?;
    fs::write(path, out)?;
    Ok(())
}
fn sample_color(window: &str, x: usize, y: usize, want: [u8; 3], tolerance: u8) -> bool {
    Command::new("import")
        .args([
            "-window",
            window,
            "-crop",
            &format!("1x1+{x}+{y}"),
            "-depth",
            "8",
            "rgb:-",
        ])
        .output()
        .is_ok_and(|r| {
            r.status.success()
                && r.stdout.len() == want.len()
                && r.stdout
                    .iter()
                    .zip(want)
                    .all(|(&a, b)| a.abs_diff(b) <= tolerance)
        })
}
fn preview_color(w: &str, want: [u8; 3]) -> bool {
    // Sampling a scaled preview can move a channel by one level on X11.
    sample_color(w, 635, 420, want, 1)
}
fn scenario(evidence: &Path) -> Result<()> {
    #[cfg(target_os = "linux")]
    let accessibility = atspi::Session::start()?;
    let own = env::current_exe()?;
    let bin = own
        .parent()
        .and_then(Path::parent)
        .ok_or("Could not locate desktop executable")?
        .join("amplefile-desktop");
    let sample = evidence.join("ThinkPad-Desktop");
    let profile = evidence.join("profile");
    previously_onboarded(&profile)?;
    let ready = evidence.join("ready.json");
    let fixtures = evidence.join("bin");
    fs::create_dir_all(&fixtures)?;
    symlink(&own, fixtures.join("claude"))?;
    fs::create_dir(&sample)?;
    for name in ["appearance", "concepts", "gdm-theme", "settings"] {
        fs::create_dir(sample.join(name))?;
    }
    for name in [
        "DESIGN.md",
        "build_inventory.py",
        "history-evidence.txt",
        "files.json",
        "inventory.json",
        "INVENTORY.txt",
        "system-state.json",
    ] {
        fs::write(sample.join(name), name)?;
    }
    let host_home = evidence.join("home");
    for folder in ["Desktop", "Documents", "Downloads", "Pictures"] {
        fs::create_dir_all(host_home.join(folder))?
    }
    let desktop = host_home.join("Desktop");
    let destination = desktop.join("b-target");
    let moved = desktop.join("c-target");
    for folder in [&destination, &moved] {
        fs::create_dir(folder)?;
    }
    fs::write(desktop.join("a-source.txt"), "Window clipboard bytes")?;
    let launch = |paths: &[&Path]| -> Result<Child> {
        Ok(Command::new(&bin)
            .env("AMPLEFILE_BENCHMARK_READY_FILE", &ready)
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
            .env("XDG_DATA_HOME", host_home.join(".local/share"))
            .env("XDG_CACHE_HOME", host_home.join(".cache"))
            .env("XDG_CONFIG_HOME", host_home.join(".config"))
            .env("HOME", &host_home)
            .env(
                "PATH",
                env::join_paths([fixtures.as_path(), Path::new("/usr/bin"), Path::new("/bin")])?,
            )
            .env_remove("WAYLAND_DISPLAY")
            .args(paths)
            .stdout(Stdio::null())
            .stderr(
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(evidence.join("window.log"))?,
            )
            .spawn()?)
    };
    let mut process = WindowProcess(launch(&[&sample])?, profile.clone());
    let id = process.file_window("^(AmpleFile|ThinkPad-Desktop)$")?;
    xd(&["windowfocus", &id])?;
    wait_for_first_paint(&id)?;
    wait_until(
        || {
            fs::read(&ready)
                .ok()
                .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
                .is_some()
        },
        "the first file row",
    )?;
    let first: Value = serde_json::from_slice(&fs::read(&ready)?)?;
    assert_eq!(first["first"], "appearance");
    assert_eq!(first["count"], 11);
    wait_until(
        || sample_color(&id, 848, 781, [30, 30, 33], 0),
        "painted file manager",
    )?;
    capture(&id, evidence, "ordinary.png")?;
    #[cfg(target_os = "linux")]
    accessibility.activate(atspi::Role::Button, "Calculate Size")?;
    #[cfg(not(target_os = "linux"))]
    click_label(&id, evidence, &["Calculate", "Size"], None)?;
    label_position(&id, evidence, &["Contains"], Some((975, 180, 1267, 470)))?;
    #[cfg(target_os = "linux")]
    accessibility.activate(atspi::Role::Button, "Connect This Folder")?;
    #[cfg(not(target_os = "linux"))]
    click_label(&id, evidence, &["Connect", "This", "Folder"], None)?;
    wait_until(
        || sample.join(".amplefile/connected-folder.json").is_file(),
        "Connect This Folder",
    )?;
    thread::sleep(Duration::from_millis(220));
    capture(&id, evidence, "connected.png")?;
    // An accessibility label alone cannot prove that GPUI painted the input.
    let composer_region = Some((977, 709, 1267, 753));
    click_label_in(&id, evidence, &["Work", "in"], None, composer_region, "1")?;
    xd(&["type", "--clearmodifiers", "Visible draft"])?;
    click_label_in(
        &id,
        evidence,
        &["Visible", "draft"],
        None,
        composer_region,
        "1",
    )?;
    xd(&["key", "ctrl+a", "BackSpace"])?;
    let folder = amplefile_core::Registry::load(&profile)?
        .context(&sample)
        .cloned()
        .ok_or("Missing registered fixture")?;
    let client = amplefile_host::HostClient::connect(&profile)?;
    let toggled = |enabled| {
        client
            .management(
                Uuid::new_v4(),
                amplefile_host::ManagementAct::FolderAutomationSuggestions {
                    folder: folder.id.clone(),
                },
                amplefile_host::Surface::MainWindow,
            )
            .is_ok_and(|v| {
                v["suggestions"].as_array().is_some_and(|items| {
                    items
                        .iter()
                        .any(|i| i["templateId"] == "organize-new-files" && i["enabled"] == enabled)
                })
            })
    };
    let toggle_organize = |_pressed| {
        #[cfg(target_os = "linux")]
        return accessibility.activate_toggle("Organize New Files", _pressed);
        #[cfg(not(target_os = "linux"))]
        return click_label(&id, evidence, &["Organize", "New", "Files"], None);
    };
    toggle_organize(false)?;
    wait_until(|| toggled(true), "Organize New Files enabled")?;
    toggle_organize(true)?;
    wait_until(|| toggled(false), "Organize New Files disabled")?;
    #[cfg(target_os = "linux")]
    accessibility.activate(atspi::Role::Button, "Customize")?;
    #[cfg(not(target_os = "linux"))]
    click_label(&id, evidence, &["Customize"], None)?;
    #[cfg(target_os = "linux")]
    accessibility.find(atspi::Role::Dialog, "Customize Connected Folder")?;
    capture(&id, evidence, "customize.png")?;
    #[cfg(target_os = "linux")]
    accessibility.activate_toggle("Use Teal Color", false)?;
    wait_until(
        || {
            amplefile_core::read_appearance(&profile, &folder.id).is_ok_and(|v| {
                v["primary"]["referenceHex"]
                    .as_str()
                    .is_some_and(|h| h.eq_ignore_ascii_case("#14b8a6"))
            })
        },
        "teal appearance saved",
    )?;
    #[cfg(target_os = "linux")]
    accessibility.activate(atspi::Role::Button, "Close Customize Connected Folder")?;
    #[cfg(not(target_os = "linux"))]
    xd(&["key", "ctrl+w"])?;
    #[cfg(target_os = "linux")]
    wait_until(
        || {
            matches!(
                accessibility.visible(atspi::Role::Dialog, "Customize Connected Folder"),
                Ok(false)
            )
        },
        "closing Customize",
    )?;
    xd(&["windowfocus", &id])?;
    #[cfg(target_os = "linux")]
    settings::scenario(&accessibility, &id, evidence, &profile, &host_home)?;
    let place = |name: &str| -> Result<()> {
        #[cfg(target_os = "linux")]
        accessibility.find_when(
            atspi::Role::Table,
            &format!("{name} contents"),
            atspi::in_active_window,
        )?;
        #[cfg(not(target_os = "linux"))]
        window_place(&id, evidence, name)?;
        Ok(())
    };
    xd(&[
        "windowfocus",
        &id,
        "mousemove",
        "--window",
        &id,
        "300",
        "94",
    ])?;
    #[cfg(target_os = "linux")]
    {
        accessibility.activate(atspi::Role::TableRow, "appearance")?;
        accessibility.find_when(atspi::Role::TableRow, "appearance", atspi::is_selected)?;
    }
    #[cfg(not(target_os = "linux"))]
    click_label_in(
        &id,
        evidence,
        &["appearance"],
        None,
        Some((270, 111, 515, 383)),
        "1",
    )?;
    xd(&["key", "ctrl+Down"])?;
    place("appearance")?;
    xd(&["key", "ctrl+bracketleft"])?;
    place("ThinkPad-Desktop")?;
    thread::sleep(Duration::from_millis(220));
    let tabs = || {
        fs::read(profile.join("native-window/tabs.json"))
            .ok()
            .and_then(|s| serde_json::from_slice::<Value>(&s).ok())
    };
    let open_form = |key: &str, title: &str| -> Result<()> {
        xd(&["key", key])?;
        #[cfg(target_os = "linux")]
        accessibility.find(atspi::Role::Dialog, title)?;
        Ok(())
    };
    #[cfg(target_os = "linux")]
    let focused = |role, label| {
        const FOCUSED: u32 = 1 << 12;
        accessibility.find_when(role, label, |proxy| {
            let state: Vec<u32> = proxy.call("GetState", &())?;
            Ok(state.first().is_some_and(|part| part & FOCUSED != 0))
        })
    };
    let submit_form = |title: &str, path: &str| -> Result<()> {
        #[cfg(target_os = "linux")]
        let input = match title {
            "Go to Folder" => focused(atspi::Role::ComboBox, "Folder or file path")?,
            "New Folder" => focused(atspi::Role::Entry, "Folder Name")?,
            _ => focused(atspi::Role::Entry, "Name")?,
        };
        #[cfg(target_os = "linux")]
        input.set_text(&accessibility.bus, path)?;
        #[cfg(not(target_os = "linux"))]
        {
            xd(&["key", "ctrl+a"])?;
            xd(&["type", "--", path])?;
        }
        #[cfg(target_os = "linux")]
        wait_until(
            || {
                input
                    .text(&accessibility.bus)
                    .is_ok_and(|text| text == path)
            },
            &format!("the exact value in {title}"),
        )?;
        xd(&["key", "Return"])?;
        Ok(())
    };
    let enter_path = |key: &str, title: &str, path: &str| -> Result<()> {
        open_form(key, title)?;
        submit_form(title, path)
    };
    open_form("ctrl+shift+g", "Go to Folder")?;
    #[cfg(target_os = "linux")]
    let path_field = focused(atspi::Role::ComboBox, "Folder or file path")?;
    xd(&["key", "ctrl+a"])?;
    xd(&["type", "--", "appe"])?;
    #[cfg(target_os = "linux")]
    {
        wait_until(
            || {
                path_field
                    .text(&accessibility.bus)
                    .is_ok_and(|text| text == "appe")
            },
            "the typed relative folder prefix",
        )?;
        let option = accessibility.find(atspi::Role::ListItem, "appearance")?;
        xd(&["key", "Down"])?;
        wait_until(
            || option.is_selected(&accessibility.bus).unwrap_or(false),
            "Down selected the exact completion for appe",
        )?;
    }
    #[cfg(not(target_os = "linux"))]
    xd(&["key", "Down"])?;
    xd(&["key", "Tab"])?;
    let appearance_path = format!("{}/", sample.join("appearance").display());
    #[cfg(target_os = "linux")]
    if let Err(error) = wait_until(
        || {
            path_field
                .text(&accessibility.bus)
                .is_ok_and(|text| text == appearance_path)
        },
        "Tab filled in the absolute folder path",
    ) {
        let _ = capture(&id, evidence, "path-completion-failure.png");
        return Err(format!(
            "{error}. Expected {appearance_path:?}. Field is {:?}",
            path_field.text(&accessibility.bus)
        )
        .into());
    }
    #[cfg(not(target_os = "linux"))]
    xd(&["key", "ctrl+a", "ctrl+c"])?;
    #[cfg(not(target_os = "linux"))]
    let completed = long_chat::Clipboard::open()?;
    #[cfg(not(target_os = "linux"))]
    wait_until(
        || {
            completed
                .read(b"UTF8_STRING")
                .is_ok_and(|text| text == appearance_path)
        },
        "Tab filled in the absolute folder path",
    )?;
    xd(&["key", "Return"])?;
    place("appearance")?;
    let inventory = sample.join("build_inventory.py");
    enter_path(
        "ctrl+shift+g",
        "Go to Folder",
        inventory.to_str().ok_or("Invalid test path")?,
    )?;
    wait_until(
        || xd(&["getwindowname", &id]).is_ok_and(|t| t == "ThinkPad-Desktop"),
        "Go to a file in another folder",
    )?;
    #[cfg(target_os = "linux")]
    accessibility.find_when(atspi::Role::TableRow, "build_inventory.py", |row| {
        Ok(atspi::is_selected(row)?
            && atspi::inside(row, "ThinkPad-Desktop contents")?
            && atspi::in_active_window(row)?)
    })?;
    capture(&id, evidence, "goto-selected.png")?;
    xd(&["key", "Return"])?;
    #[cfg(target_os = "linux")]
    {
        accessibility.find(atspi::Role::Dialog, "Rename")?;
        focused(atspi::Role::Entry, "Name")?;
        capture(&id, evidence, "goto-rename.png")?;
        let selection = long_chat::Clipboard::open()?;
        xd(&["key", "ctrl+a", "ctrl+c"])?;
        wait_until(
            || {
                selection
                    .read(b"UTF8_STRING")
                    .is_ok_and(|s| s == "build_inventory.py")
            },
            "Go to Folder selected the named file",
        )?;
    }
    xd(&["key", "Escape"])?;
    enter_path("ctrl+alt+n", "New Connected Folder", "Keyboard Workshop")?;
    wait_until(
        || xd(&["getwindowname", &id]).is_ok_and(|t| t == "Keyboard Workshop"),
        "New Connected Folder",
    )?;
    enter_path(
        "ctrl+shift+g",
        "Go to Folder",
        sample.to_str().ok_or("Invalid test path")?,
    )?;
    let returned = wait_until(
        || xd(&["getwindowname", &id]).is_ok_and(|t| t == "ThinkPad-Desktop"),
        "Return to the original Connected Folder",
    );
    if let Err(error) = returned {
        capture(&id, evidence, "return-to-connected-folder.png")?;
        return Err(error);
    }
    xd(&["key", "ctrl+t"])?;
    wait_until(
        || tabs().and_then(|s| s["tabs"].as_array().map(Vec::len)) == Some(2),
        "New Tab",
    )?;
    xd(&["key", "ctrl+Tab"])?;
    wait_until(
        || tabs().and_then(|s| s["active"].as_u64()) == Some(0),
        "switching tabs",
    )?;
    xd(&["key", "ctrl+w"])?;
    wait_until(
        || tabs().and_then(|s| s["tabs"].as_array().map(Vec::len)) == Some(1),
        "Close Tab",
    )?;
    #[cfg(target_os = "linux")]
    {
        open_file_list_background(&accessibility, "ThinkPad-Desktop contents")?;
        accessibility.activate(atspi::Role::MenuItem, "New Folder Here…")?;
        accessibility.find(atspi::Role::Dialog, "New Folder")?;
    }
    #[cfg(not(target_os = "linux"))]
    {
        thread::sleep(Duration::from_millis(150));
        xd(&["mousemove", "--window", &id, "827", "60", "click", "1"])?;
        click_label(&id, evidence, &["New", "Folder"], None)?;
    }
    #[cfg(not(target_os = "linux"))]
    thread::sleep(Duration::from_millis(100));
    submit_form("New Folder", "Test Folder")?;
    wait_until(|| sample.join("Test Folder").is_dir(), "New Folder")?;
    #[cfg(target_os = "linux")]
    {
        let folder = accessibility.find(atspi::Role::TableRow, "Test Folder")?;
        wait_until(
            || folder.is_selected(&accessibility.bus).unwrap_or(false),
            "the created folder selected after its sheet closes",
        )?;
    }
    #[cfg(not(target_os = "linux"))]
    thread::sleep(Duration::from_millis(170));
    capture(&id, evidence, "created-folder.png")?;
    open_form("Return", "Rename")?;
    #[cfg(not(target_os = "linux"))]
    thread::sleep(Duration::from_millis(140));
    capture(&id, evidence, "rename-editor.png")?;
    #[cfg(not(target_os = "linux"))]
    thread::sleep(Duration::from_millis(75));
    submit_form("Rename", "Renamed Folder")?;
    wait_until(
        || sample.join("Renamed Folder").is_dir() && !sample.join("Test Folder").exists(),
        "Rename",
    )?;
    // The host commits the rename before the window closes its sheet and
    // restores the file-list focus. Wait for that UI transition before Ctrl+F.
    #[cfg(target_os = "linux")]
    {
        let renamed = accessibility.find(atspi::Role::TableRow, "Renamed Folder")?;
        wait_until(
            || renamed.is_selected(&accessibility.bus).unwrap_or(false),
            "the renamed folder selected after its sheet closes",
        )?;
    }
    xd(&["key", "ctrl+f"])?;
    #[cfg(target_os = "linux")]
    accessibility.find(atspi::Role::Entry, "Search ThinkPad-Desktop")?;
    #[cfg(not(target_os = "linux"))]
    thread::sleep(Duration::from_millis(100));
    xd(&["type", "inventory"])?;
    thread::sleep(Duration::from_millis(350));
    capture(&id, evidence, "search.png")?;
    #[cfg(target_os = "linux")]
    {
        accessibility.activate(atspi::Role::Button, "Clear search")?;
        xd(&["key", "Escape"])?;
        let file = accessibility.find(atspi::Role::TableRow, "DESIGN.md")?;
        file.activate(&accessibility.bus)?;
        wait_until(
            || file.is_selected(&accessibility.bus).unwrap_or(false),
            "selected DESIGN.md",
        )?;
        xd(&["key", "Escape"])?;
        let entry = "Message the Worker";
        let composer = accessibility.find(atspi::Role::Entry, entry)?;
        assert!(!accessibility.visible(atspi::Role::Button, "Remove DESIGN.md")?);
        let center = |item: &atspi::Item| -> Result<(i32, i32)> {
            let (x, y, width, height) = item.screen_bounds(&accessibility.bus)?;
            Ok((x + width / 2, y + height / 2))
        };
        let (x, y, _, height) = file.screen_bounds(&accessibility.bus)?;
        // The icon and name start the file drag. The rest of the row can start a selection rectangle.
        drag_between(None, (x + 36, y + height / 2), center(&composer)?)?;
        accessibility.find(atspi::Role::Button, "Remove DESIGN.md")?;
        capture(&id, evidence, "attached-file.png")?;
        let composer = accessibility.find_when(
            atspi::Role::Entry,
            "Work on this file",
            atspi::in_active_window,
        )?;
        composer.grab_focus(&accessibility.bus)?;
        wait_until(
            || composer.is_focused(&accessibility.bus).unwrap_or(false),
            "the file-specific Worker composer has focus",
        )?;
        xd(&["type", "Echo this test message"])?;
        wait_until(
            || {
                composer
                    .text(&accessibility.bus)
                    .is_ok_and(|text| text == "Echo this test message")
            },
            "exact draft in the Worker composer",
        )?;
    }
    #[cfg(not(target_os = "linux"))]
    {
        xd(&["mousemove", "--window", &id, "942", "110", "click", "1"])?;
        thread::sleep(Duration::from_millis(200));
        let (x, y) = label_position(&id, evidence, &["DESIGN.md"], Some((270, 186, 510, 222)))?;
        xd(&[
            "mousemove",
            "--window",
            &id,
            &x.to_string(),
            &y.to_string(),
            "click",
            "1",
            "key",
            "Escape",
        ])?;
        let (composer_x, composer_y) =
            label_position(&id, evidence, &["Work", "in"], composer_region)?;
        drag_between(
            Some(&id),
            (x as i32, y as i32),
            (composer_x as i32, composer_y as i32),
        )?;
        thread::sleep(Duration::from_millis(180));
        capture(&id, evidence, "attached-file.png")?;
        label_position(&id, evidence, &["DESIGN.md"], Some((975, 651, 1230, 713)))?;
        xd(&["key", "ctrl+l"])?;
        xd(&["type", "Echo this test message"])?;
        label_position(
            &id,
            evidence,
            &["Echo", "this", "test", "message"],
            Some((850, 680, 1260, 795)),
        )?;
    }
    xd(&["key", "Return"])?;
    wait_until(
        || {
            amplefile_host::HostClient::connect(&profile)
                .and_then(|h| h.list(None))
                .is_ok_and(|records| records.iter().any(|r| r.interaction.is_some()))
        },
        "a live question from the external harness",
    )?;
    thread::sleep(Duration::from_millis(650));
    capture(&id, evidence, "question.png")?;
    #[cfg(target_os = "linux")]
    {
        accessibility.activate(atspi::Role::CheckBox, "Workshop notes")?;
        accessibility
            .find_when(atspi::Role::Button, "Send Answer", |button| {
                const ENABLED: u32 = 1 << 8;
                let states: Vec<u32> = button.call("GetState", &())?;
                Ok(states.first().is_some_and(|bits| bits & ENABLED != 0))
            })?
            .activate(&accessibility.bus)?;
    }
    let mut messages = vec![];
    let reply = wait_until(
        || {
            let root = sample.join(".amplefile/conversations");
            messages = fs::read_dir(root)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| fs::read_to_string(e.path()).ok())
                .flat_map(|s| {
                    s.lines()
                        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                        .collect::<Vec<_>>()
                })
                .collect();
            messages.iter().any(|m| {
                m["role"] == "assistant" && m["content"] == "The native window received this reply."
            })
        },
        "the Worker's portable reply",
    );
    if let Err(e) = reply {
        capture(&id, evidence, "reply-error.png")?;
        return Err(e);
    }
    assert!(
        messages
            .iter()
            .any(|m| m["role"] == "user" && m["content"] == "Echo this test message")
    );
    assert!(
        client
            .list(None)?
            .iter()
            .any(|t| t.request.prompt == "Echo this test message"
                && t.attachments
                    .iter()
                    .any(|a| a.target == "DESIGN.md" && a.kind == "file")),
        "Selected DESIGN.md reached the harness as a folder-relative file attachment"
    );
    thread::sleep(Duration::from_millis(350));
    capture(&id, evidence, "chat.png")?;
    #[cfg(target_os = "linux")]
    let select_row = |role, name: &str| -> Result<()> {
        let row = accessibility.find(role, name)?;
        row.activate(&accessibility.bus)?;
        wait_until(
            || row.is_selected(&accessibility.bus).unwrap_or(false),
            name,
        )
    };
    let at = |title: &str| {
        window_place(&id, evidence, title)?;
        thread::sleep(Duration::from_millis(140));
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let docs = host_home.join("Documents");
    image::RgbImage::from_pixel(84, 64, image::Rgb([255, 0, 204])).save(docs.join("aaa.png"))?;
    sample_pdf(&docs.join("bbb.pdf"))?;
    thread::sleep(Duration::from_millis(30));
    fs::write(host_home.join("Documents/most-recent.txt"), "Most recent")?;
    #[cfg(target_os = "linux")]
    accessibility.activate(atspi::Role::Button, "Recents")?;
    at("Recents")?;
    xd(&["key", "Down"])?;
    thread::sleep(Duration::from_millis(150));
    capture(&id, evidence, "recents.png")?;
    xd(&["key", "ctrl+Up"])?;
    at("Documents")?;
    xd(&["key", "space"])?;
    thread::sleep(Duration::from_millis(210));
    capture(&id, evidence, "preview-text.png")?;
    xd(&["key", "Escape"])?;
    thread::sleep(Duration::from_millis(150));
    xd(&["key", "Home"])?;
    xd(&["key", "space"])?;
    let color = wait_until(
        || preview_color(&id, [255, 0, 204]),
        "rendered image preview",
    );
    capture(&id, evidence, "preview-image.png")?;
    color?;
    xd(&["key", "Right"])?;
    let color = wait_until(|| preview_color(&id, [0, 255, 255]), "rendered PDF page");
    capture(&id, evidence, "preview-pdf.png")?;
    color?;
    xd(&["key", "Escape"])?;
    #[cfg(target_os = "linux")]
    accessibility
        .find_when(atspi::Role::Button, "Desktop", |item| {
            Ok(atspi::inside(item, "Sidebar")? && atspi::in_active_window(item)?)
        })?
        .activate(&accessibility.bus)?;
    at("Desktop")?;
    #[cfg(target_os = "linux")]
    select_row(atspi::Role::TableRow, "a-source.txt")?;
    capture(&id, evidence, "desktop-selection.png")?;
    xd(&["key", "ctrl+c", "Down", "ctrl+Down"])?;
    at("b-target")?;
    xd(&["key", "ctrl+v"])?;
    let pasted = destination.join("a-source.txt");
    wait_until(
        || fs::read(&pasted).ok().as_deref() == Some(b"Window clipboard bytes"),
        "Paste",
    )?;
    thread::sleep(Duration::from_millis(160));
    #[cfg(target_os = "linux")]
    {
        select_row(atspi::Role::TableRow, "a-source.txt")?;
        accessibility
            .find(atspi::Role::TableRow, "a-source.txt")?
            .grab_focus(&accessibility.bus)?;
        xd(&["key", "ctrl+BackSpace"])?;
    }
    #[cfg(not(target_os = "linux"))]
    xd(&["key", "Delete"])?;
    wait_until(|| !pasted.exists(), "Move to Trash")?;
    thread::sleep(Duration::from_millis(300));
    capture(&id, evidence, "after-delete.png")?;
    #[cfg(target_os = "linux")]
    accessibility.activate(atspi::Role::Button, "Trash")?;
    at("Trash")?;
    #[cfg(target_os = "linux")]
    select_row(atspi::Role::ListItem, "a-source.txt")?;
    capture(&id, evidence, "trash.png")?;
    #[cfg(target_os = "linux")]
    accessibility.activate(atspi::Role::Button, "Put Back")?;
    wait_until(
        || fs::read(&pasted).ok().as_deref() == Some(b"Window clipboard bytes"),
        "Put Back from the original file window",
    )?;
    #[cfg(target_os = "linux")]
    accessibility.activate(atspi::Role::Button, "Show")?;
    at("b-target")?;
    #[cfg(target_os = "linux")]
    select_row(atspi::Role::TableRow, "a-source.txt")?;
    xd(&["key", "ctrl+x", "ctrl+bracketleft"])?;
    at("Trash")?;
    xd(&["key", "ctrl+bracketright"])?;
    at("b-target")?;
    xd(&["key", "ctrl+Up"])?;
    at("Desktop")?;
    #[cfg(target_os = "linux")]
    select_row(atspi::Role::TableRow, "c-target")?;
    xd(&["key", "ctrl+Down"])?;
    at("c-target")?;
    xd(&["key", "ctrl+v"])?;
    wait_until(
        || {
            !pasted.exists()
                && fs::read(moved.join("a-source.txt")).ok().as_deref()
                    == Some(b"Window clipboard bytes")
        },
        "Cut and Paste",
    )?;
    xd(&["key", "ctrl+j"])?;
    let mut agent = String::new();
    wait_until(
        || {
            agent =
                xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent$"]).unwrap_or_default();
            !agent.is_empty()
        },
        "AmpleFile Agent",
    )?;
    xd(&["windowfocus", &agent])?;
    xd(&["mousemove", "--window", &agent, "180", "400"])?;
    let submit_agent_message = |message: &str| -> Result<()> {
        #[cfg(target_os = "linux")]
        let composer = focused(atspi::Role::Entry, "Message AmpleFile Agent")?;
        #[cfg(not(target_os = "linux"))]
        thread::sleep(Duration::from_millis(220));
        xd(&["type", "--", message])?;
        #[cfg(target_os = "linux")]
        {
            wait_until(
                || {
                    composer
                        .text(&accessibility.bus)
                        .is_ok_and(|text| text == message)
                },
                "the exact Agent draft",
            )?;
            accessibility.find_when(atspi::Role::Button, "Send Message", |button| {
                const ENABLED: u32 = 1 << 8;
                let state: Vec<u32> = button.call("GetState", &())?;
                Ok(state.first().is_some_and(|bits| bits & ENABLED != 0)
                    && atspi::in_active_window(button)?)
            })?;
        }
        xd(&["key", "Return"])?;
        Ok(())
    };
    submit_agent_message("Reply in the Agent conversation")?;
    let reply = wait_until(
        || {
            fs::read_dir(profile.join("management/.amplefile/conversations"))
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| fs::read_to_string(e.path()).ok())
                .any(|s| {
                    s.contains("The native window received this reply.")
                        && s.contains("Reply in the Agent conversation")
                })
        },
        "the private Agent reply",
    );
    if let Err(e) = reply {
        capture(&agent, evidence, "agent-error.png")?;
        return Err(e);
    }
    thread::sleep(Duration::from_millis(300));
    capture(&agent, evidence, "agent.png")?;
    #[cfg(target_os = "linux")]
    {
        let composer = accessibility.find(atspi::Role::Entry, "Message AmpleFile Agent")?;
        let (x, y, width, height) = composer.screen_bounds(&accessibility.bus)?;
        xd(&[
            "windowfocus",
            &agent,
            "mousemove",
            &(x + width / 2).to_string(),
            &(y + height / 2).to_string(),
            "click",
            "1",
        ])?;
    }
    submit_agent_message("Wait across closed windows")?;
    let host = amplefile_host::HostClient::connect(&profile)?;
    let mut held = None;
    wait_until(
        || {
            held = host.list_agent().ok().and_then(|turns| {
                turns
                    .into_iter()
                    .find(|r| {
                        r.request.prompt == "Wait across closed windows" && !r.status.is_terminal()
                    })
                    .map(|r| r.request.id)
            });
            held.is_some()
        },
        "accepted background turn",
    )?;
    // The popover belongs to its file window. Admit the turn while both
    // surfaces are open, then close the owner and verify the Engine continues.
    xd(&["windowfocus", &id, "key", "ctrl+w"])?;
    wait_until(
        || process.0.try_wait().ok().flatten().is_some(),
        "closing the last native window",
    )
    .inspect_err(|_| {
        if let Ok(ids) = xd(&["search", "--onlyvisible", "--name", "."]) {
            for window in ids.lines() {
                eprintln!("Open window {window} {:?}", xd(&["getwindowname", window]));
            }
        }
    })?;
    assert!(!host.get(held.unwrap())?.status.is_terminal());
    fs::write(host_home.join("release-turn"), "release")?;
    wait_until(
        || {
            host.get(held.unwrap()).is_ok_and(|r| {
                r.status == amplefile_engine::TurnStatus::Succeeded
                    && r.reply == "The native window received this reply."
            })
        },
        "reply after closing every window",
    )?;
    host.shutdown()?;
    let appearance = sample.join("appearance");
    let concepts = sample.join("concepts");
    process.0 = launch(&[&sample])?;
    let file_windows = |pid: u32| -> Result<Vec<String>> {
        let pid = pid.to_string();
        let mut windows = Vec::new();
        wait_until(
            || {
                windows = xd(&["search", "--onlyvisible", "--pid", &pid])
                    .unwrap_or_default()
                    .lines()
                    .map(str::to_owned)
                    .collect();
                windows.len() == 2
            },
            "both forwarded file windows",
        )?;
        Ok(windows)
    };
    let first_id = process.file_window("^ThinkPad-Desktop$")?;
    let show_folder = |window: &str, name| {
        xd(&["windowraise", window, "windowfocus", window])?;
        wait_for_first_paint(window)?;
        place(name)
    };
    xd(&[
        "windowfocus",
        &first_id,
        "mousemove",
        "--window",
        &first_id,
        "400",
        "190",
    ])?;
    let mut handed = launch(&[&appearance, &concepts])?;
    wait_until(
        || handed.try_wait().ok().flatten().is_some(),
        "forwarding to the active instance",
    )?;
    let windows = file_windows(process.0.id())?;
    let b = windows
        .iter()
        .find(|id| **id != first_id)
        .ok_or("Missing forwarded window")?;
    show_folder(&first_id, "appearance")?;
    show_folder(b, "concepts")?;
    xd(&["windowfocus", b, "mousemove", "--window", b, "400", "200"])?;
    xd(&["key", "ctrl+t"])?;
    thread::sleep(Duration::from_millis(200));
    xd(&["key", "ctrl+q"])?;
    wait_until(
        || process.0.try_wait().ok().flatten().is_some(),
        "Quit with two windows",
    )?;
    process.0 = launch(&[])?;
    let windows = file_windows(process.0.id())?;
    let (a, b) = if show_folder(&windows[0], "appearance").is_ok() {
        (&windows[0], &windows[1])
    } else {
        show_folder(&windows[1], "appearance")?;
        (&windows[1], &windows[0])
    };
    xd(&["windowfocus", b, "mousemove", "--window", b, "400", "200"])?;
    // The X11 title exists before the restored folder and tabs are rendered.
    #[cfg(target_os = "linux")]
    {
        show_folder(b, "concepts")?;
        accessibility.find_when(atspi::Role::PageTab, "concepts", atspi::in_active_window)?;
    }
    #[cfg(not(target_os = "linux"))]
    label_position(b, evidence, &["concepts"], Some((240, 36, 730, 160)))?;
    capture(b, evidence, "restored-tabs.png")?;
    xd(&["key", "ctrl+w"])?;
    show_folder(b, "concepts")?;
    xd(&["key", "ctrl+w"])?;
    xd(&["windowfocus", a, "key", "ctrl+q"])?;
    wait_until(
        || process.0.try_wait().ok().flatten().is_some(),
        "Quit after restoring windows",
    )?;
    println!(
        "{}",
        json!({"result":"passed","evidence":evidence,"firstRow":first,"workerAndAgent":true,"liveQuestion":true,"closeLastWindowDuringTurn":true,"recents":true,"settings":true,"settingsKeyboardAndSearch":true,"goToRelativeFolderAndAbsoluteFile":true,"managedConnectedFolderFromKeyboard":true,"restoredTwoWindows":true,"imageAndPdfPixels":true,"createAndRename":true,"tabs":true,"copyCutPasteTrashPutBack":true})
    );
    Ok(())
}
fn main() -> Result<()> {
    let mut args = env::args_os();
    let program = args.next().unwrap_or_default();
    let mode = args.next();
    // Discovery can run its version probe through the resolved symlink target.
    if Path::new(&program).file_name() == Some(OsStr::new("claude"))
        || mode.as_deref() == Some(OsStr::new("--version"))
    {
        return peer();
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--file-navigation-display")) {
        return file_navigation::scenario(&PathBuf::from(
            args.next()
                .ok_or("Missing file navigation evidence directory")?,
        ));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--file-window-display")) {
        return file_window::scenario(&PathBuf::from(
            args.next()
                .ok_or("Missing file-window evidence directory")?,
        ));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--transfer-jobs-display")) {
        return transfer_jobs::scenario(&PathBuf::from(
            args.next().ok_or("Missing transfer evidence directory")?,
        ));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--background-menu-display")) {
        return background_menu::scenario(&PathBuf::from(
            args.next()
                .ok_or("Missing background menu evidence directory")?,
        ));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--open-with-display")) {
        return open_with::scenario(&PathBuf::from(
            args.next().ok_or("Missing Open With evidence directory")?,
        ));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--folder-actions-display")) {
        return folder_actions::scenario(&PathBuf::from(
            args.next()
                .ok_or("Missing folder action evidence directory")?,
        ));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--engine-crash-display")) {
        return engine_crash::scenario(&PathBuf::from(
            args.next().ok_or("Missing crash evidence directory")?,
        ));
    }
    if mode.as_deref() == Some(OsStr::new("--hold-test-desktop")) {
        return engine_lifetime::hold(
            &PathBuf::from(args.next().ok_or("Missing state")?),
            &PathBuf::from(args.next().ok_or("Missing ready marker")?),
            args.next().as_deref() == Some(OsStr::new("--launch")),
        );
    }
    if mode.as_deref() == Some(OsStr::new("--engine-lifetime")) {
        return engine_lifetime::scenario(
            &PathBuf::from(args.next().ok_or("Missing Engine executable")?),
            &PathBuf::from(args.next().ok_or("Missing empty evidence directory")?),
        );
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--trash-display")) {
        return trash_tab::scenario(&PathBuf::from(args.next().ok_or("Missing Trash evidence")?));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--child-chats-display")) {
        return child_chats::scenario(&PathBuf::from(
            args.next().ok_or("Missing child Chat evidence")?,
        ));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--chat-focus-display")) {
        return chat_focus::scenario(&PathBuf::from(
            args.next().ok_or("Missing shortcut evidence")?,
        ));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--still-running-display")) {
        return still_running::scenario(&PathBuf::from(
            args.next().ok_or("Missing notice evidence directory")?,
        ));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--tray-display")) {
        return tray::scenario(&PathBuf::from(
            args.next().ok_or("Missing evidence directory")?,
        ));
    }
    if mode.as_deref() == Some(OsStr::new("--archives-display")) {
        return archives::scenario(&PathBuf::from(
            args.next().ok_or("Choose a private fixture directory")?,
        ));
    }
    if mode.as_deref() == Some(OsStr::new("--watch-display")) {
        return watch::scenario(&PathBuf::from(
            args.next().ok_or("Missing evidence folder")?,
        ));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--rich-links-display")) {
        return rich_links::scenario(&PathBuf::from(
            args.next().ok_or("Missing file link evidence directory")?,
        ));
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--long-chat-display")) {
        return long_chat::scenario(&PathBuf::from(
            args.next().ok_or("Missing evidence folder")?,
        ));
    }
    if mode.as_deref() == Some(OsStr::new("--questions-display"))
        || mode.as_deref() == Some(OsStr::new("--questions-accessible-display"))
    {
        return questions::scenario(
            &PathBuf::from(args.next().ok_or("Missing evidence directory")?),
            mode.as_deref() == Some(OsStr::new("--questions-accessible-display")),
        );
    }
    #[cfg(target_os = "linux")]
    if mode.as_deref() == Some(OsStr::new("--tour-display")) {
        return tour::scenario(&PathBuf::from(args.next().ok_or("Missing tour evidence")?));
    }
    if mode.as_deref() == Some(OsStr::new("--setup-display")) {
        return setup::scenario(&PathBuf::from(args.next().ok_or("Missing setup evidence")?));
    }
    let setup = mode.as_deref() == Some(OsStr::new("--setup"));
    let accessible = mode.as_deref() == Some(OsStr::new("--questions-accessible"));
    if mode.as_deref() == Some(OsStr::new("--pictures-display")) {
        return pictures::scenario(&PathBuf::from(
            args.next().ok_or("Missing picture evidence")?,
        ));
    }
    let pictures = mode.as_deref() == Some(OsStr::new("--pictures"));
    let questions = accessible || mode.as_deref() == Some(OsStr::new("--questions"));
    let long_chat = mode.as_deref() == Some(OsStr::new("--long-chat"));
    let watch = mode.as_deref() == Some(OsStr::new("--watch"));
    let archives = mode.as_deref() == Some(OsStr::new("--archives"));
    let tray = mode.as_deref() == Some(OsStr::new("--tray"));
    if mode.as_deref() == Some(OsStr::new("--reference-display")) {
        return reference::scenario(
            &PathBuf::from(args.next().ok_or("Missing private fixture directory")?),
            &PathBuf::from(args.next().ok_or("Missing output file")?),
        );
    }
    let reference = mode.as_deref() == Some(OsStr::new("--reference"));
    if mode.as_deref() == Some(OsStr::new("--isolated-display")) {
        return scenario(&PathBuf::from(
            args.next().ok_or("Missing evidence directory")?,
        ));
    }
    if mode.as_deref() == Some(OsStr::new("--attach-display")) {
        return attach_display(&PathBuf::from(
            args.next().ok_or("Missing attachment evidence directory")?,
        ));
    }
    let evidence = env::temp_dir().join(format!("amplefile-window-smoke-{}", Uuid::new_v4()));
    fs::create_dir(&evidence)?;
    let runtime = tempfile::Builder::new().prefix("af").tempdir()?;
    let mut virtual_display = Command::new("dbus-run-session");
    virtual_display.env("XDG_RUNTIME_DIR", runtime.path());
    if env::var_os("VK_DRIVER_FILES").is_none()
        && let Some(driver) = fs::read_dir("/usr/share/vulkan/icd.d")
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .find(|p| {
                p.file_name().is_some_and(|name| {
                    name.to_string_lossy().starts_with("lvp_icd")
                        && p.extension() == Some(OsStr::new("json"))
                })
            })
    {
        virtual_display.env("VK_DRIVER_FILES", driver);
    }
    if tray {
        let bus = evidence.join("session.conf");
        std::fs::write(
            &bus,
            r#"<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth><policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>"#,
        )?;
        let home = evidence.join("home");
        std::fs::create_dir_all(&home)?;
        virtual_display
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .arg(format!("--config-file={}", bus.display()));
    } else {
        let bus_home = evidence.join("a11y-profile");
        fs::create_dir(&bus_home)?;
        virtual_display
            .env("HOME", &bus_home)
            .env("XDG_CONFIG_HOME", bus_home.join("config"))
            .env("XDG_DATA_HOME", bus_home.join("data"))
            .env("XDG_CACHE_HOME", bus_home.join("cache"))
            .env("GSETTINGS_BACKEND", "memory");
    }
    virtual_display
        .args(["--", "xvfb-run", "-a", "-s"])
        .arg(if reference {
            "-noreset -screen 0 1920x1200x24"
        } else if questions {
            "-noreset -screen 0 1440x900x24"
        } else {
            "-noreset -screen 0 1280x800x24"
        })
        .arg("-e")
        .arg(evidence.join("display.log"))
        .args([
            "sh",
            "-c",
            "dbus-update-activation-environment DISPLAY XAUTHORITY && exec \"$@\"",
            "sh",
        ])
        .arg(env::current_exe()?)
        .arg(if setup {
            "--setup-display"
        } else if pictures {
            "--pictures-display"
        } else if accessible {
            "--questions-accessible-display"
        } else if questions {
            "--questions-display"
        } else if tray {
            "--tray-display"
        } else if long_chat {
            "--long-chat-display"
        } else if watch {
            "--watch-display"
        } else if archives {
            "--archives-display"
        } else if reference {
            "--reference-display"
        } else {
            "--isolated-display"
        })
        .arg(&evidence)
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env_remove("AT_SPI_BUS_ADDRESS");
    if reference {
        virtual_display.arg(args.next().ok_or("Choose a screenshot output file")?);
    }
    let status = virtual_display.status()?;
    if !status.success() {
        return Err(format!(
            "Native window smoke {status}. Inspect {}",
            evidence.display()
        )
        .into());
    }
    Ok(())
}
