//! Visible filename transitions and real per-tab outcomes on a private display.
use super::*;
use std::thread;

const INFO_LABELS: &str = "290x230+975+86";

fn matches(a: &[u8], b: &[u8]) -> bool {
    let mut common = 0u32;
    let mut union = 0u32;
    for (&x, &y) in a.iter().zip(b) {
        common += u32::from(x & y);
        union += u32::from(x | y);
    }
    common > 8 && common * 100 >= union * 97
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.
}

fn scroll(d: &Display, id: u32, layout: &Layout) -> Result<Value> {
    d.wheel(id)?;
    sleep(Duration::from_millis(320));
    let mut previous = d.row_pixels(id, layout)?;
    let start = Instant::now() + Duration::from_millis(50);
    let stop = start + Duration::from_secs(10);
    let sender = thread::spawn(move || -> std::result::Result<_, String> {
        let d = Display::open().map_err(|e| e.to_string())?;
        let mut sent = vec![];
        for tick in 0..600 {
            let deadline = start + Duration::from_nanos(1_000_000_000 * tick / 60);
            sleep(deadline.saturating_duration_since(Instant::now()));
            d.wheel_over_list().map_err(|e| e.to_string())?;
            sent.push(ms(start.elapsed()));
        }
        Ok(sent)
    });
    sleep(start.saturating_duration_since(Instant::now()));
    let mut changes = vec![];
    let mut probes = 0;
    let mut longest_poll = Duration::ZERO;
    let mut last_read = Instant::now();
    while Instant::now() < stop {
        let current = d.row_pixels(id, layout)?;
        let now = Instant::now();
        longest_poll = longest_poll.max(now - last_read);
        last_read = now;
        probes += 1;
        if current
            .iter()
            .zip(&previous)
            .filter(|(a, b)| a != b)
            .count()
            >= 65
        {
            changes.push(ms(now - start));
            previous = current;
        }
        sleep(Duration::from_millis(2));
    }
    let sent = sender.join().map_err(|_| "Wheel input thread exited")??;
    if changes.len() < 2 || sent.len() != 600 {
        return Err("Sustained scrolling produced no measurable filename frames".into());
    }
    Ok(
        json!({"sentMs":sent,"filenameChangesMs":changes,"pollCount":probes,"longestPollMs":ms(longest_poll)}),
    )
}

struct TabInk {
    files: Vec<u8>,
    info: Vec<u8>,
}
impl TabInk {
    fn matches(&self, other: &Self) -> bool {
        matches(&self.files, &other.files) && matches(&self.info, &other.info)
    }
}
fn content(d: &Display, id: u32, row: i16) -> Result<TabInk> {
    Ok(TabInk {
        files: d.ink(id, 265, row - 8, 160, 90)?,
        info: d.ink(id, 990, 86, 260, 230)?,
    })
}

fn snapshot(
    d: &Display,
    id: u32,
    row: i16,
    out: &Path,
    tag: &str,
    files: &str,
    selected: &str,
) -> Result<TabInk> {
    let path = out.join(format!("{tag}.png"));
    large::png(id, &path)?;
    let height = if files == "cobalt" { 24 } else { 86 };
    let names = large::visible_filename_ink(&path, &format!("158x{height}+267+{}", row - 12))?
        .to_lowercase();
    let info = large::visible_text_in(&path, INFO_LABELS)?.to_lowercase();
    if !names.contains(files) || !info.contains(selected) {
        return Err(format!("{tag} did not visibly show {files} and select {selected}: files={names:?} info={info:?}").into());
    }
    if files == "item-" && names.contains("item-0001.txt") {
        return Err("First tab view did not retain a different scroll position".into());
    }
    content(d, id, row)
}

/// Folder navigation and selection both load asynchronously. Confirm the
/// painted label before clicking a row or moving the pointer off that row.
fn await_painted_label(
    id: u32,
    region: &str,
    needle: &str,
    read: fn(&Path, &str) -> Result<String>,
) -> Result<()> {
    let scratch = TempDir::new()?;
    let image = scratch.path().join("tab-readiness.png");
    let mut last = String::new();
    let outcome = wait(
        || {
            large::png(id, &image)?;
            last = read(&image, region)?;
            Ok(last.to_lowercase().contains(needle))
        },
        needle,
    );
    outcome.map_err(|err| format!("{err}; last painted text {last:?}").into())
}

/// Allow the client to paint mouse-down and register its release handler.
/// These calibration clicks occur outside the timed scroll and tab switches.
fn select_file(d: &Display, id: u32, row: i16, expected: &str) -> Result<()> {
    d.point_at(id, 340, row)?;
    d.press(true)?;
    sleep(Duration::from_millis(60));
    d.press(false)?;
    await_painted_label(id, INFO_LABELS, expected, large::visible_text_in)
}

fn switch_tabs(d: &Display, id: u32, layout: &Layout, out: &Path, prefix: &str) -> Result<Value> {
    let keys = d.keys(&[0xffe3, 0xff09])?;
    xd(&["key", "ctrl+t"])?;
    let mut displacement = None;
    wait(
        || {
            displacement = d.tab_offset(id, layout)?;
            Ok(displacement.is_some_and(|n| n > 0))
        },
        "new tab strip above the original row glyphs",
    )?;
    let row = layout.row + displacement.unwrap();
    // A uniquely named directory occupies row four. Read the real row geometry
    // from the distance between releases' visible first and third rows.
    let stride = 27;
    let fourth = row + stride * 3;
    xd(&[
        "mousemove",
        "--window",
        &id.to_string(),
        "340",
        &fourth.to_string(),
        "click",
        "--repeat",
        "2",
        "--delay",
        "65",
        "1",
    ])?;
    let first_row = format!("158x24+267+{}", row - 12);
    await_painted_label(id, &first_row, "cobalt", large::visible_filename_ink)?;
    select_file(d, id, row, "cobalt")?;
    // Compare both restored tabs with the same pointer location. A selected
    // row's real hover treatment changes its painted background and text edges.
    d.point_at(id, 600, 490)?;
    sleep(Duration::from_millis(180));
    let second = snapshot(
        d,
        id,
        row,
        out,
        &format!("{prefix}-tab-b"),
        "cobalt",
        "cobalt",
    )?;
    d.chord(&keys)?;
    wait(
        || d.tab_offset(id, layout).map(|v| v == displacement),
        "first tab original files",
    )?;
    select_file(d, id, row, "item-0001")?;
    for _ in 0..6 {
        d.wheel(id)?;
        sleep(Duration::from_millis(50));
    }
    sleep(Duration::from_millis(330));
    d.point_at(id, 600, 490)?;
    sleep(Duration::from_millis(180));
    let first = snapshot(
        d,
        id,
        row,
        out,
        &format!("{prefix}-tab-a"),
        "item-",
        "item-0001",
    )?;
    if first.matches(&second) {
        return Err("Tab oracle cannot distinguish the two folders".into());
    }
    let mut timings = vec![];
    for index in 0..20 {
        sleep(Duration::from_millis(180));
        let target = if index % 2 == 0 { &second } else { &first };
        let before = content(d, id, row)?;
        if before.matches(target) {
            return Err("Target already visible before tab shortcut".into());
        }
        let start = Instant::now();
        d.chord(&keys)?;
        loop {
            if content(d, id, row)?.matches(target) {
                break;
            }
            if start.elapsed() > Duration::from_secs(5) {
                let path = out.join(format!("{prefix}-failed-tab-{index}.png"));
                large::png(id, &path)?;
                let found = content(d, id, row)?;
                return Err(format!(
                    "Tab {index} failed painted restore (files {}, Info {}). See {}",
                    matches(&found.files, &target.files),
                    matches(&found.info, &target.info),
                    path.display()
                )
                .into());
            }
            sleep(Duration::from_millis(2));
        }
        timings.push(ms(start.elapsed()));
    }
    Ok(
        json!({"switchMs":timings,"row":row,"txtFiles":["Item-0001.txt","Cobalt.txt"],"tabAFrameSha256":sha(&out.join(format!("{prefix}-tab-a.png")))?,"tabBFrameSha256":sha(&out.join(format!("{prefix}-tab-b.png")))?}),
    )
}

pub(super) fn measure(release: &Path, rust: &Path, out: &Path, pairs: usize) -> Result<()> {
    let display = Display::open()?;
    let manager = display
        .manager()?
        .ok_or("Start the private window manager")?;
    let temp = TempDir::new()?;
    let folder = large::directory(temp.path(), 10_000)?;
    let fourth = folder.join("Item-0004.txt");
    fs::remove_file(&fourth)?;
    fs::create_dir(&fourth)?;
    fs::write(
        fourth.join("Cobalt.txt"),
        b"Selected only in the other folder tab.",
    )?;
    let oracle: Value = serde_json::from_slice(&fs::read(
        env::var_os("AMPLEFILE_WINDOW_ORACLE_FILE").ok_or("Set the frozen paired glyph oracle")?,
    )?)?;
    let mut results = json!({"mode":"UI-03 virtual-display pilot","fixtureEntries":10000,"wheelHz":60,"durationSeconds":10,"externalPollMs":2,"manager":manager,"releaseBinarySha256":sha(release)?,"releaseAsarSha256":sha(&release.with_file_name("resources").join("app.asar"))?,"nativeBinarySha256":sha(rust)?,"trials":[]});
    for pair in 0..pairs {
        for released in [pair % 2 == 0, pair % 2 != 0] {
            let app = if released { "released" } else { "rust" };
            let tag = format!("{app}-{pair}");
            let scratch = temp.path().join(&tag);
            profile(&scratch, &folder)?;
            let layout = Layout::for_app(released, false, &oracle);
            let binary = if released { release } else { rust };
            let t = Trial {
                binary,
                released,
                scratch: &scratch,
                folder: &folder,
                display: &display,
                layout: &layout,
            };
            let load = fs::read_to_string("/proc/loadavg")?;
            let mut trial = json!({"app":app,"pair":pair+1,"loadavg":load.trim()});
            let result = (|| -> Result<()> {
                t.warmup(&out.join(format!("{tag}-failure.png")))?;
                let run = launch(binary, released, &scratch, &folder, "frames")?;
                let mut mapped = None;
                wait(
                    || {
                        mapped = display.window(Some(run.child.id()))?;
                        Ok(mapped.is_some())
                    },
                    "native window",
                )?;
                let id = mapped.unwrap();
                wait(|| display.painted(id), "first paint")?;
                display.prepare(id)?;
                wait(|| display.rows(id, &layout), "first filename rows")?;
                display.click(id, 350, layout.row)?;
                wait(
                    || display.selected(id, &layout),
                    "correct selected filename and size",
                )?;
                trial["gpuBefore"] = memory::gpu_activity(run.child.id(), &run.tag);
                trial["scroll"] = scroll(&display, id, &layout)?;
                trial["gpuAfter"] = memory::gpu_activity(run.child.id(), &run.tag);
                sleep(Duration::from_millis(250));
                let scrolled = out.join(format!("{tag}-scrolled.png"));
                large::png(id, &scrolled)?;
                let scrolled_text = large::visible_text(&scrolled)?;
                if scrolled_text.to_lowercase().contains("item-0001.txt")
                    || !scrolled_text.to_lowercase().contains("item")
                {
                    return Err("Scrolling did not advance to other file rows".into());
                }
                trial["scrolledOCR"] = scrolled_text.into();
                trial["scrolledFrameSha256"] = sha(&scrolled)?.into();
                xd(&["key", "Home"])?;
                wait(
                    || display.rows(id, &layout),
                    "Home returns to first three filenames",
                )?;
                trial["tabs"] = switch_tabs(&display, id, &layout, out, &tag)?;
                xd(&["key", "ctrl+q"])?;
                Ok(())
            })();
            if let Err(e) = result {
                eprintln!("{tag}: {e}");
                trial["error"] = e.to_string().into();
            }
            results["trials"].as_array_mut().unwrap().push(trial);
            fs::write(out.join("raw.json"), serde_json::to_vec_pretty(&results)?)?;
        }
    }
    if results["trials"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["error"].is_string())
    {
        return Err("At least one UI-03 trial failed. See raw.json".into());
    }
    Ok(())
}
