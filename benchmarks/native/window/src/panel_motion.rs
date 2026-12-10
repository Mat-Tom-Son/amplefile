//! Observe the native segmented control in the original dark appearance on X11.
//! The fixture owns its entire profile. No frame clock or renderer is mocked.
use super::*;

fn trial(d: &Display, binary: &Path, reduced: bool) -> Result<Value> {
    let scratch = TempDir::new()?;
    let folder = fixture_with_rows(scratch.path(), 3)?;
    profile(scratch.path(), &folder)?;
    if reduced {
        fs::write(
            scratch.path().join("state/native-window/appearance.json"),
            json!({"version":1, "motion":"reduce"}).to_string(),
        )?;
    }
    let run = launch(binary, false, scratch.path(), &folder, "panel-motion")?;
    let mut id = None;
    wait(
        || {
            id = d.window(Some(run.child.id()))?;
            Ok(id.is_some())
        },
        "private file window",
    )?;
    let id = id.ok_or("private file window unavailable")?;
    d.first_frame(id, "first file window paint")?;
    d.prepare(id)?;
    // A single tab-list rectangle avoids mixing separately sampled tab bounds
    // while the file window settles on its final layout.
    let (x, y, width, height) = d.control_bounds(id, "page tab list", "Panel")?;
    let (history_x, history_y) = d.control_center(id, "page tab", "History")?;
    const TRACK_INSET: i16 = 2;
    let distance = ((width - 2 * TRACK_INSET) / 2) as usize;
    let pixels = Display::open()?;
    let sample_y = y + height - 5;
    let mut thumb_color = None;
    // Read the two solid surfaces below the titles. Appearance can change
    // their colors without changing the geometry or timing this probe checks.
    wait(
        || {
            let selected = pixels.pixel(id, x + width / 4, sample_y)?;
            let trough = pixels.pixel(id, x + width * 3 / 4, sample_y)?;
            if selected == trough {
                return Ok(false);
            }
            let [blue, green, red, _] = selected.to_le_bytes();
            let color = [blue, green, red];
            if pixels
                .color_x(id, x, sample_y, width as u16, color)?
                .is_some_and(|left| left < 16)
            {
                thumb_color = Some(color);
            }
            Ok(thumb_color.is_some())
        },
        "Info thumb painted",
    )?;
    let color = thumb_color.ok_or("Info thumb color unavailable")?;
    let thumb = || pixels.color_x(id, x, sample_y, width as u16, color);
    d.point_at(id, history_x, history_y)?;
    d.press(true)?;
    control("--focused", "page tab", "History")?;
    let initial = thumb()?.ok_or("Info thumb disappeared")?;
    let mut trace = vec![(0, initial)];
    let mut longest_gap = Duration::ZERO;
    std::thread::scope(|scope| -> Result<()> {
        let start = Instant::now();
        let mut next = start;
        let mut last_sample = start;
        let release = scope.spawn(|| d.press(false).map_err(|error| error.to_string()));
        while start.elapsed() < Duration::from_millis(600) {
            let position = thumb()?;
            let now = Instant::now();
            longest_gap = longest_gap.max(now - last_sample);
            last_sample = now;
            if let Some(x) = position
                && trace.last().is_none_or(|&(_, previous)| previous != x)
            {
                trace.push(((now - start).as_millis(), x));
            }
            next = (next + Duration::from_millis(5)).max(now);
            sleep(next.saturating_duration_since(Instant::now()));
        }
        release
            .join()
            .map_err(|_| "Panel mouse release panicked")??;
        Ok(())
    })?;
    let reached = trace
        .last()
        .is_some_and(|&(elapsed, x)| x == initial + distance && elapsed < 550);
    let progressed = trace.windows(2).all(|pair| pair[0].1 < pair[1].1);
    if !reached || !progressed || (reduced && trace.len() != 2) || (!reduced && trace.len() < 4) {
        return Err(
            format!("Unexpected segmented-control pixels, reduced={reduced}, expected travel {distance}: {trace:?}. Longest sampling gap: {} ms", longest_gap.as_millis()).into(),
        );
    }
    control("--wait", "heading", "Changes")?;
    // Park the pointer before sending the final input. Info selection then
    // acknowledges the last input, including any queued pointer motion.
    d.point_at(id, 600, 650)?;
    control("--focused", "page tab", "History")?;
    d.chord(&d.keys(&[0xff51])?)?;
    control("--selected", "page tab", "Info")?;
    control("--focused", "page tab", "Info")?;
    control("--wait", "push button", "Turn On Smart Search")?;
    wait(
        || Ok(thumb()?.is_some_and(|x| x < 16)),
        "Info thumb painted at the left edge",
    )?;
    // GPUI intentionally presents its current scene for one second after input.
    sleep(Duration::from_millis(1600));
    let idle = d.idle_frames(id, Duration::from_millis(1600))?;
    if idle > 0 {
        return Err(format!(
            "Quiet file window presented {idle} frames after the panel settled (reduced={reduced})"
        )
        .into());
    }
    Ok(
        json!({"reducedMotion": reduced, "edgeChangesMsAndPx": trace, "expectedTravelPx": distance, "idleSampleMs": 1600, "idleFrames": idle}),
    )
}

pub fn verify(binary: &Path) -> Result<()> {
    let d = Display::open()?;
    let normal = trial(&d, binary, false)?;
    let reduced = trial(&d, binary, true)?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"binarySha256": sha(binary)?, "runs": [normal, reduced]})
        )?
    );
    Ok(())
}
