//! Observe the native segmented control in the original dark appearance on X11.
//! The fixture owns its entire profile. No frame clock or renderer is mocked.
use super::*;

fn trial(d: &Display, binary: &Path, reduced: bool) -> Result<Value> {
    let scratch = TempDir::new()?;
    let folder = fixture(scratch.path())?;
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
    let id = id.unwrap();
    d.first_frame(id, "first file window paint")?;
    d.prepare(id)?;
    // Measure from the actual tabs and scan above their text.
    let (x, y, _, _) = d.control_bounds(id, "page tab", "Info")?;
    let history = d.control_bounds(id, "page tab", "History")?;
    let distance = history.0 - x;
    let thumb = || {
        d.color_x(
            id,
            x,
            y + 3,
            (distance + history.2) as u16,
            [0x4c, 0x47, 0x47],
        )
    };
    wait(
        || Ok(thumb()?.is_some_and(|x| x < 60)),
        "Info thumb painted",
    )?;
    let initial = thumb()?.ok_or("Info thumb disappeared")?;
    let mut trace = vec![(0, initial)];
    let start = Instant::now();
    d.click(id, history.0 + history.2 / 2, history.1 + history.3 / 2)?;
    d.point_at(id, 600, 650)?;
    for tick in 1..=120 {
        sleep((start + Duration::from_millis(tick * 5)).saturating_duration_since(Instant::now()));
        if let Some(x) = thumb()?
            && trace.last().is_none_or(|&(_, previous)| previous != x)
        {
            trace.push((start.elapsed().as_millis(), x));
        }
    }
    let reached = trace
        .last()
        .is_some_and(|&(elapsed, x)| x == initial + distance as usize && elapsed < 550);
    let progressed = trace.windows(2).all(|pair| pair[0].1 < pair[1].1);
    if !reached || !progressed || (reduced && trace.len() != 2) || (!reduced && trace.len() < 4) {
        return Err(
            format!("Unexpected segmented-control pixels, reduced={reduced}: {trace:?}").into(),
        );
    }
    // GPUI intentionally presents its current scene for one second after input.
    // Return to Info, park over the empty file area and wait out that interval.
    let (info_center, info_y) = d.control_center(id, "page tab", "Info")?;
    d.click(id, info_center, info_y)?;
    d.prepare(id)?;
    sleep(Duration::from_millis(1600));
    let idle = d.idle_frames(id, Duration::from_millis(1600))?;
    if idle > 0 {
        return Err(
            format!("Quiet file window presented {idle} frames after the panel settled").into(),
        );
    }
    Ok(
        json!({"reducedMotion": reduced, "edgeChangesMsAndPx": trace, "idleSampleMs": 1600, "idleFrames": idle}),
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
