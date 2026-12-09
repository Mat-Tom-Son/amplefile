//! Observe all selected paths through the real X11 clipboard. The shipped
//! clipboard reader is also usable by external X11 apps on this private display.
use super::*;
use std::{collections::BTreeSet, io::Read};
const HELPER: &str = "/opt/AmpleFile/resources/clipboard-helper/amplefile-clipboard";
const SCOPE: &str = "space-1234567890abcdef";
fn u32_le(input: &mut &[u8]) -> Result<usize> {
    let mut b = [0; 4];
    input.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b) as usize)
}
fn selection(folder: &Path) -> Result<Option<(String, BTreeSet<String>)>> {
    let output = Command::new(HELPER)
        .args(["read", "text/uri-list", "UTF8_STRING"])
        .output()?;
    let mut b = output
        .stdout
        .strip_prefix(b"AFCLIP1\n")
        .ok_or("Could not read private X11 clipboard")?;
    loop {
        let n = u32_le(&mut b)?;
        if n == 0 {
            return Ok(None);
        }
        let (name, left) = b.split_at_checked(n).ok_or("Invalid target")?;
        b = left;
        let length = u32_le(&mut b)?;
        if length == u32::MAX as usize {
            continue;
        }
        let (data, left) = b.split_at_checked(length).ok_or("Short clipboard value")?;
        b = left;
        let mut selected = BTreeSet::new();
        for line in std::str::from_utf8(data)?.lines().filter(|l| !l.is_empty()) {
            let uri = line.strip_prefix("file://").unwrap_or(line);
            let decoded = uri.replace("%20", " ");
            let path = Path::new(&decoded);
            if path.parent() != Some(folder) {
                return Ok(None);
            }
            if !selected.insert(
                path.file_name()
                    .ok_or("Clipboard path missing name")?
                    .to_string_lossy()
                    .to_string(),
            ) {
                return Err("Duplicate path on clipboard".into());
            }
        }
        if !selected.is_empty() {
            return Ok(Some((std::str::from_utf8(name)?.to_owned(), selected)));
        }
    }
}
fn cli(trial: &Trial, args: &[&str]) -> Result<Value> {
    let cli = if trial.released {
        PathBuf::from("/opt/AmpleFile/bin/amplefile")
    } else {
        trial.binary.with_file_name("amplefile")
    };
    let home = trial.scratch.join("home");
    let state = trial.scratch.join("state");
    let out = Command::new(cli)
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", trial.scratch.join("run"))
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
        .env("AMPLEFILE_STATE_DIR", &state)
        .env("AMPLEFILE_CLI_STATE_DIR", &state)
        .current_dir(trial.folder)
        .args(args)
        .arg("--json")
        .output()?;
    if !out.status.success() {
        return Err(format!(
            "Installed CLI {args:?}: {} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}
pub(super) fn check(trial: &Trial, id: u32, start: Instant) -> Result<Value> {
    xd(&["key", "ctrl+a", "ctrl+c"])?;
    let expected: BTreeSet<_> = (1..1000)
        .map(|i| format!("Item-{i:04}.txt"))
        .chain(std::iter::once("ZZZ END OF FOLDER.txt".to_owned()))
        .collect();
    let mut target = String::new();
    wait(
        || {
            if let Some((format, names)) = selection(trial.folder)? {
                if names != expected {
                    return Err(format!(
                        "Clipboard selected {} files, {} missing",
                        names.len(),
                        expected.difference(&names).count()
                    )
                    .into());
                }
                target = format;
                return Ok(true);
            }
            Ok(false)
        },
        "all one thousand exact paths on private clipboard",
    )?;
    let all_ms = start.elapsed().as_secs_f64() * 1000.;
    xd(&["key", "End"])?;
    sleep(Duration::from_millis(180));
    let screenshot = trial.scratch.join("end.png");
    let mut text = String::new();
    wait(
        || {
            large::png(id, &screenshot)?;
            text = large::visible_filename_ink(&screenshot, "225x663+268+113")?;
            Ok(text.to_ascii_uppercase().contains("END OF FOLDER"))
        },
        "last filename visible",
    )?;
    let context = cli(trial, &["context"])?;
    let id = context
        .pointer("/data/connectedFolder/id")
        .or_else(|| context.pointer("/connectedFolder/id"))
        .and_then(Value::as_str);
    if id != Some(SCOPE) {
        return Err(format!("Wrong portable identity in installed CLI context: {context}").into());
    }
    let context_ms = start.elapsed().as_secs_f64() * 1000.;
    let call = Instant::now();
    let active = cli(trial, &["chats", "list", "--connected-folder", SCOPE])?;
    if active.get("ok").is_some_and(|v| v == false) {
        return Err(format!("No live act service: {active}").into());
    }
    Ok(
        json!({"allExpectedNames":1000,"allNamesReachableUpperBoundMs":all_ms,"clipboardFormat":target,"filenameManifestSha256":format!("{:x}",Sha256::digest(expected.into_iter().collect::<Vec<_>>().join("\n"))),"lastFilenameVisible":true,"lastFilenameOcr":text.lines().filter(|s|s.to_ascii_uppercase().contains("END OF FOLDER")).collect::<Vec<_>>(),"connectedFolderId":id,"contextReadUpperBoundMs":context_ms,"liveActReadyUpperBoundMs":start.elapsed().as_secs_f64()*1000.,"postSelectionLiveActCallMs":call.elapsed().as_secs_f64()*1000.}),
    )
}
pub(super) fn order(pairs: usize) -> Vec<bool> {
    let mut orders: Vec<_> = (0..pairs).map(|i| i % 2 == 0).collect();
    let mut seed = 0xb62d0e41a35ce709u64;
    for i in (1..pairs).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let index = ((u128::from(seed) * (i + 1) as u128) >> 64) as usize;
        orders.swap(i, index);
    }
    orders
}

pub(super) fn readiness(trial: &Trial, start: Instant) -> std::thread::JoinHandle<Option<f64>> {
    let path = trial.scratch.join(if trial.released {
        "state/cli/act-token.json"
    } else {
        "state/native-host/cli-session"
    });
    let prior = fs::read(&path).ok();
    std::thread::spawn(move || {
        while start.elapsed() < Duration::from_secs(20) {
            if fs::read(&path).is_ok_and(|v| !v.is_empty() && Some(&v) != prior.as_ref()) {
                return Some(start.elapsed().as_secs_f64() * 1000.);
            }
            sleep(Duration::from_millis(5));
        }
        None
    })
}
