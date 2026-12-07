//! Input-to-present diagnostics on an instrumented, disposable GPUI build.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn timestamp_us() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros() as u64)
}

pub(super) fn measure(binary: &Path, out: &Path, events: usize) -> Result<()> {
    if !(1..=100).contains(&events) {
        return Err("Select between 1 and 100 wheel events".into());
    }
    let display = Display::open()?;
    let manager = display
        .manager()?
        .ok_or("Start the private window manager")?;
    let scratch = TempDir::new()?;
    let folder = large::directory(scratch.path(), 10_000)?;
    profile(scratch.path(), &folder)?;
    let oracle: Value = serde_json::from_slice(include_bytes!("../oracles/masks.json"))?;
    let layout = Layout::for_app(false, false, &oracle);
    let load = fs::read_to_string("/proc/loadavg")?;
    let mut run = launch(binary, false, scratch.path(), &folder, "wheel-diagnostic")?;
    let mut id = None;
    wait(
        || {
            if let Some(status) = run.child.try_wait()? {
                return Err(format!("Instrumented desktop exited {status}").into());
            }
            id = display.window(Some(run.child.id()))?;
            Ok(id.is_some())
        },
        "mapped diagnostic window",
    )?;
    let id = id.unwrap();
    wait(|| display.painted(id), "first paint")?;
    display.prepare(id)?;
    wait(|| display.rows(id, &layout), "first three filenames")?;
    display.click(id, 350, layout.row)?;
    wait(|| display.selected(id, &layout), "matching file and Info")?;
    let mut samples = vec![];
    for _ in 0..events {
        sleep(Duration::from_millis(220));
        let before = display.row_pixels(id, &layout)?;
        let sent = timestamp_us()?;
        display.wheel(id)?;
        let flushed = timestamp_us()?;
        let timeout = Instant::now() + Duration::from_secs(2);
        let mut probes = 0;
        let changed = loop {
            let pixels = display.row_pixels(id, &layout)?;
            let different = pixels.iter().zip(&before).filter(|(a, b)| a != b).count();
            probes += 1;
            if different >= 65 {
                break different;
            }
            if Instant::now() > timeout {
                return Err("No change in filename pixels".into());
            }
            sleep(Duration::from_millis(2));
        };
        samples.push(
            json!({"sentUs":sent,"flushedUs":flushed,"visibleUs":timestamp_us()?,
            "changedPixels":changed,"probes":probes}),
        );
    }
    sleep(Duration::from_millis(145));
    let trace = fs::read_to_string(scratch.path().join("home/frame-observation.log"))?;
    for line in trace.lines() {
        let mut fields = line.splitn(3, ' ');
        let t: u64 = fields.next().ok_or("time")?.parse()?;
        let origin: u64 = fields.next().ok_or("wheel time")?.parse()?;
        let phase = fields.next().ok_or("phase")?;
        if let Some(sample) = samples
            .iter_mut()
            .rev()
            .find(|v| v["sentUs"].as_u64().is_some_and(|s| s <= origin))
        {
            let stages = sample
                .as_object_mut()
                .unwrap()
                .entry("stages")
                .or_insert_with(|| json!([]));
            stages.as_array_mut().unwrap().push(json!([t, phase]));
        }
    }
    if samples.iter().any(|v| {
        v["stages"]
            .as_array()
            .is_none_or(|s| !s.iter().any(|p| p[1] == "visible_rows"))
    }) {
        return Err("Unmatched wheel input and fixture row paint".into());
    }
    xd(&["key", "ctrl+q"])?;
    let result = json!({"manager":manager,"entries":10_000,"loadavg":load.trim(),
        "binarySha256":sha(binary)?,"pollMs":2,"wheelHandler":env::var("AMPLEFILE_DIAGNOSTIC_WHEEL").unwrap_or_else(|_|"toolkit".into()),
        "mesaPresentOverride":env::var("MESA_VK_WSI_PRESENT_MODE").ok(),"events":samples});
    fs::write(out.join("raw.json"), serde_json::to_vec_pretty(&result)?)?;
    Ok(())
}
