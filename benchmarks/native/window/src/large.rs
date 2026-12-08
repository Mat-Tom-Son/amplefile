//! Large-directory trials share the ordinary window pilot's isolated launcher,
//! first-three-rows glyph oracle, process-family cleanup and dedicated Xvfb check.
use super::*;
use std::io::Write;

const TAIL: &str = "ZZZ END OF FOLDER.txt";
const WHEEL_INPUTS: usize = 12;
const TAIL_SELECTION_INPUTS: usize = 12;

pub(super) fn directory(scratch: &Path, count: usize) -> Result<PathBuf> {
    let folder = fixture(scratch)?;
    for i in 1001..count {
        fs::File::create(folder.join(format!("Item-{i:04}.txt")))?;
    }
    fs::write(folder.join(TAIL), b"Last row of this fixture.")?;
    Ok(folder)
}
pub(super) fn png(id: u32, destination: &Path) -> Result<()> {
    let status = Command::new("import")
        .args(["-window", &id.to_string()])
        .arg(destination)
        .status()?;
    if !status.success() {
        return Err("Cannot capture the X11 client".into());
    }
    Ok(())
}
pub(super) fn visible_text(image: &Path) -> Result<String> {
    visible_text_in(image, "225x663+268+113")
}
pub(super) fn visible_text_in(image: &Path, geometry: &str) -> Result<String> {
    let cropped = Command::new("convert")
        .arg(image)
        .args([
            "-crop",
            geometry,
            "+repage",
            "-resize",
            "250%",
            "-colorspace",
            "Gray",
            "-negate",
            "-contrast-stretch",
            "4%x1%",
            "png:-",
        ])
        .output()?;
    if !cropped.status.success() {
        return Err("Cannot prepare filename pixels for OCR".into());
    }
    recognize(&cropped.stdout)
}
pub(super) fn visible_filename_ink(image: &Path, geometry: &str) -> Result<String> {
    let pixels = Command::new("convert")
        .arg(image)
        .args([
            "-crop",
            geometry,
            "+repage",
            "-resize",
            "300%",
            "-colorspace",
            "Gray",
            "-threshold",
            "60%",
            "-negate",
            "png:-",
        ])
        .output()?;
    if !pixels.status.success() {
        return Err("Could not isolate the filename pixels".into());
    }
    recognize(&pixels.stdout)
}
fn recognize(png: &[u8]) -> Result<String> {
    let helper = env::var_os("AMPLEFILE_BENCH_DOCUMENT_READER")
        .ok_or("Provide the OCR helper through AMPLEFILE_BENCH_DOCUMENT_READER")?;
    let mut child = Command::new(helper)
        .args(["picture", "pictures"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(png)?;
    let result = child.wait_with_output()?;
    let report: Value = serde_json::from_slice(&result.stdout)?;
    if !result.status.success() || report["outcome"] != "read" {
        return Err(format!("OCR unavailable: {report}").into());
    }
    Ok(report["passages"]
        .as_array()
        .ok_or("Missing OCR passages")?
        .iter()
        .filter_map(|u| u["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n"))
}
impl Trial<'_> {
    fn large_rows(&self, out: &Path, label: &str, tail_selection: bool) -> Result<Value> {
        let d = self.display;
        let start = Instant::now();
        let mut run = launch(self.binary, self.released, self.scratch, self.folder, label)?;
        let mut current = None;
        wait(
            || {
                if run.child.try_wait()?.is_some() {
                    return Err("App exited before mapping".into());
                }
                current = d.window(Some(run.child.id()))?;
                Ok(current.is_some())
            },
            "mapped window",
        )?;
        let id = current.unwrap();
        wait(|| d.painted(id), "initial client frame")?;
        d.prepare(id)?;
        wait(|| d.rows(id, self.layout), "first three fixture rows")?;
        let ready_ms = start.elapsed().as_secs_f64() * 1000.;
        d.click(id, 350, self.layout.row)?;
        wait(
            || d.selected(id, self.layout),
            "first selected row and its Inspector",
        )?;
        let select_ms = start.elapsed().as_secs_f64() * 1000.;
        if tail_selection {
            let result = self.tail_selection(id, out, label)?;
            xd(&["key", "ctrl+q"])?;
            return Ok(json!({
                "rowsMs": ready_ms, "selectedMs": select_ms, "tailSelection": result,
            }));
        }
        let memory = memory::sample(run.child.id(), &run.tag)?;
        let gpu = || {
            env::var_os("AMPLEFILE_PILOT_XWAYLAND_PID")
                .map(|_| memory::gpu_activity(run.child.id(), &run.tag))
        };
        let gpu_before = gpu();
        let mut wheel_ms = vec![];
        for _ in 0..WHEEL_INPUTS {
            sleep(Duration::from_millis(220));
            let before = d.row_pixels(id, self.layout)?;
            let input = Instant::now();
            d.wheel(id)?;
            wait(
                || {
                    Ok(d.row_pixels(id, self.layout)?
                        .iter()
                        .zip(&before)
                        .filter(|(a, b)| a != b)
                        .count()
                        >= 65)
                },
                "wheel changed visible filename strokes",
            )?;
            wheel_ms.push(input.elapsed().as_secs_f64() * 1000.);
        }
        let gpu_after = gpu();
        sleep(Duration::from_millis(250));
        let after_wheel = out.join(format!("{label}-wheel.png"));
        png(id, &after_wheel)?;
        let wheel_text = visible_text(&after_wheel)?;
        xd(&["key", "End"])?;
        sleep(Duration::from_millis(500));
        let at_end = out.join(format!("{label}-end.png"));
        png(id, &at_end)?;
        let end_text = visible_text(&at_end)?;
        let reached = reached_last(&end_text);
        eprintln!("{label}: rows={ready_ms:.1} ms selected={select_ms:.1} ms final={reached}");
        xd(&["key", "ctrl+q"])?;
        Ok(
            json!({"rowsMs":ready_ms,"selectedMs":select_ms,"wheelMs":wheel_ms,
            "endKeyReachedLast":reached,"wheelFilenameColumnOCR":wheel_text,"endFilenameColumnOCR":end_text,
            "wheelScreenshotSha256":sha(&after_wheel)?,"endScreenshotSha256":sha(&at_end)?,"memoryAtSelection":memory,"gpuBefore":gpu_before,"gpuAfter":gpu_after}),
        )
    }

    fn tail_selection(&self, id: u32, out: &Path, label: &str) -> Result<Value> {
        let display = self.display;
        let [up, down, end]: [u8; 3] = display
            .keys(&[0xff52, 0xff54, 0xff57])?
            .try_into()
            .map_err(|_| "Expected Up, Down and End keycodes")?;
        let fields = || -> Result<(Vec<u8>, Vec<u8>)> {
            Ok((
                display.ink(id, 1027, 118, 202, 18)?,
                display.ink(id, 1208, 295, 48, 15)?,
            ))
        };
        let name_on_screen = |suffix: &str| -> Result<String> {
            let image = out.join(format!("{label}-{suffix}.png"));
            png(id, &image)?;
            visible_filename_ink(&image, "202x18+1027+118")
        };
        display.chord(&[end])?;
        sleep(Duration::from_millis(500));
        let final_name = name_on_screen("tail-inspected")?;
        if !reached_last(&final_name) {
            return Err(format!("End did not inspect the final file: {final_name:?}").into());
        }
        let final_fields = fields()?;
        display.chord(&[up])?;
        sleep(Duration::from_millis(400));
        let preceding_name = name_on_screen("preceding-inspected")?;
        if !preceding_name.contains("99999") {
            return Err(format!("Up did not inspect Item-99999.txt: {preceding_name:?}").into());
        }
        let preceding_fields = fields()?;
        if final_fields.0 == preceding_fields.0
            || final_fields.1 == preceding_fields.1
            || !final_fields.1.contains(&1)
            || !preceding_fields.1.contains(&1)
        {
            return Err("The two oracle files must show distinct filenames and sizes".into());
        }
        let mut times = Vec::new();
        for _ in 0..TAIL_SELECTION_INPUTS / 2 {
            for (key, want) in [(down, &final_fields), (up, &preceding_fields)] {
                sleep(Duration::from_millis(150));
                let input = Instant::now();
                display.chord(&[key])?;
                wait(
                    || Ok(fields()? == *want),
                    "filename and size in Info near End",
                )?;
                times.push(input.elapsed().as_secs_f64() * 1000.);
            }
        }
        Ok(
            json!({ "finalNameOCR": final_name, "precedingNameOCR": preceding_name,
            "selectionMs": times }),
        )
    }
}
pub(super) fn measure(
    baseline: &Path,
    rust: &Path,
    out: &Path,
    pairs: usize,
    native_pair: bool,
    tail_selection: bool,
) -> Result<()> {
    let display = Display::open()?;
    let manager = display
        .manager()?
        .ok_or("The large-folder probe needs its own window manager")?;
    let temp = TempDir::new()?;
    let mut raw = json!({"version":1,"manager":manager,"display":"1440x900 at 24-bit; each client 1280x800", "pollMs":8,
        "candidateBinarySha256":sha(rust)?,"candidateEngineSha256":sha(&rust.with_file_name("amplefile-engine"))?,"trials":[]});
    if tail_selection {
        raw["tailSelectionsPerTrial"] = json!(TAIL_SELECTION_INPUTS);
    } else {
        raw["wheelClicksPerTrial"] = json!(WHEEL_INPUTS);
    }
    if native_pair {
        raw["baselineBinarySha256"] = json!(sha(baseline)?);
        raw["baselineEngineSha256"] = json!(sha(&baseline.with_file_name("amplefile-engine"))?);
    } else {
        raw["releaseBinarySha256"] = json!(sha(baseline)?);
        raw["releaseAsarSha256"] =
            json!(sha(&baseline.with_file_name("resources").join("app.asar"))?);
    }
    let bytes = match env::var_os("AMPLEFILE_WINDOW_ORACLE_FILE") {
        Some(file) => fs::read(file)?,
        None => include_bytes!("../oracles/masks.json").to_vec(),
    };
    raw["oracleSha256"] = format!("{:x}", Sha256::digest(&bytes)).into();
    let oracle: Value = serde_json::from_slice(&bytes)?;
    let sizes: &[usize] = if tail_selection {
        &[100_000]
    } else {
        &[10_000, 100_000]
    };
    for &count in sizes {
        let folder = directory(&temp.path().join(count.to_string()), count)?;
        for pair in 0..pairs {
            for before in [pair % 2 == 0, pair % 2 != 0] {
                let released = before && !native_pair;
                let app = if released {
                    "released"
                } else if before {
                    "baseline"
                } else {
                    "rust"
                };
                let label = format!("{count}-{app}-{pair}");
                let scratch = temp.path().join(&label);
                profile(&scratch, &folder)?;
                let layout = Layout::for_app(released, false, &oracle);
                let trial = Trial {
                    binary: if before { baseline } else { rust },
                    released,
                    scratch: &scratch,
                    folder: &folder,
                    display: &display,
                    layout: &layout,
                };
                let load = fs::read_to_string("/proc/loadavg")?;
                let result = (|| -> Result<Value> {
                    trial.warmup(&out.join(format!("{label}-failure.png")))?;
                    trial.large_rows(out, &label, tail_selection)
                })();
                let mut v = match result {
                    Ok(v) => v,
                    Err(e) => {
                        if let Some(id) = display.window(None)? {
                            let _ = png(id, &out.join(format!("{label}-failure.png")));
                        }
                        eprintln!("{label}: {e}");
                        json!({"error":e.to_string()})
                    }
                };
                v["app"] = json!(app);
                v["entries"] = json!(count);
                v["pair"] = json!(pair + 1);
                v["loadavg"] = json!(load.trim());
                raw["trials"].as_array_mut().unwrap().push(v);
                fs::write(out.join("raw.json"), serde_json::to_vec_pretty(&raw)?)?;
            }
        }
    }
    if raw["candidateBinarySha256"] != sha(rust)?
        || raw["candidateEngineSha256"] != sha(&rust.with_file_name("amplefile-engine"))?
    {
        return Err("Candidate changed during measurement".into());
    }
    if native_pair
        && (raw["baselineBinarySha256"] != sha(baseline)?
            || raw["baselineEngineSha256"] != sha(&baseline.with_file_name("amplefile-engine"))?)
    {
        return Err("Baseline changed during measurement".into());
    }
    Ok(())
}

fn reached_last(text: &str) -> bool {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect::<String>()
        .contains("ENDOFFOLDER")
}
// Re-evaluate immutable captures independently of the original timed input.
pub(super) fn recheck(path: &Path) -> Result<Value> {
    let recorded = path.join("raw.json");
    let mut raw: Value = serde_json::from_slice(&fs::read(if recorded.exists() {
        recorded
    } else {
        path.join("window-linux.json")
    })?)?;
    for trial in raw["trials"].as_array_mut().ok_or("Missing trials")? {
        if trial.get("error").is_some() {
            continue;
        }
        let label = format!(
            "{}-{}-{}",
            trial["entries"],
            trial["app"].as_str().ok_or("app")?,
            trial["pair"].as_u64().ok_or("pair")? - 1
        );
        for kind in ["wheel", "end"] {
            let named = path.join(format!("{label}-{kind}.png"));
            let key = trial[format!("{kind}ScreenshotSha256")]
                .as_str()
                .ok_or("Missing frame hash")?;
            let image = if named.exists() {
                named
            } else {
                path.join("frames").join(format!("{key}.png"))
            };
            if trial[format!("{kind}ScreenshotSha256")] != sha(&image)? {
                return Err("Frame differs from its timing record".into());
            }
            let text = visible_text(&image)?;
            if kind == "end" {
                trial["endKeyReachedLast"] = json!(reached_last(&text));
            }
            trial[format!("{kind}FilenameColumnOCR")] = json!(text);
        }
    }
    Ok(raw)
}
