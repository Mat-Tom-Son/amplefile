//! Collect independently asserted UI journeys from a frozen binary bundle.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn sha(file: &Path) -> Result<String> {
    let mut digest = Sha256::new();
    io::copy(&mut fs::File::open(file)?, &mut digest)?;
    Ok(format!("{:x}", digest.finalize()))
}
fn hashes(root: &Path) -> Result<Value> {
    let mut value = json!({});
    for name in [
        "amplefile-desktop",
        "amplefile-engine",
        "amplefile",
        "examples/window-smoke",
    ] {
        value[name] = sha(&root.join(name))?.into();
    }
    Ok(value)
}
fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let root =
        PathBuf::from(args.next().ok_or("Provide a frozen build directory")?).canonicalize()?;
    let out = PathBuf::from(args.next().ok_or("Provide an empty receipt directory")?);
    let focused = match args.next().as_deref() {
        None => None,
        Some(flag) if flag == "--questions-only" => Some("--questions"),
        Some(flag) if flag == "--accessible-question-only" => Some("--questions-accessible"),
        Some(flag) if flag == "--setup-only" => Some("--setup"),
        Some(flag) if flag == "--pictures-only" => Some("--pictures"),
        Some(_) => return Err("Choose a known journey".into()),
    };
    if args.next().is_some() {
        return Err("Too many journey arguments".into());
    }
    fs::create_dir_all(&out)?;
    if fs::read_dir(&out)?.next().is_some() {
        return Err("Choose an empty receipt directory".into());
    }
    let before = hashes(&root)?;
    let mut results = vec![];
    let scenarios = [
        (
            "Set Up for Me and Organize",
            Some("--setup"),
            Some("after-setup.png"),
        ),
        (
            "File manager and harness interaction",
            None,
            Some("question.png"),
        ),
        (
            "System tray and Agent",
            Some("--tray"),
            Some("tray-agent.png"),
        ),
        (
            "Streaming archives and conflicts",
            Some("--archives"),
            Some("archive-progress.png"),
        ),
        (
            "External file changes across windows",
            Some("--watch"),
            None,
        ),
        (
            "2,000-message Chat",
            Some("--long-chat"),
            Some("long-chat-latest.png"),
        ),
        (
            "Durable question in two Worker windows",
            Some("--questions"),
            Some("durable-question-2.png"),
        ),
        (
            "Free-text question through AT-SPI",
            Some("--questions-accessible"),
            Some("durable-question-2.png"),
        ),
        (
            "Verified generated pictures",
            Some("--pictures"),
            Some("generated-pictures.png"),
        ),
    ];
    for (name, mode, screenshot) in scenarios {
        if focused.is_some() && mode != focused {
            continue;
        }
        eprintln!("Running {name}");
        // A session service can retain a copy of the child's output descriptors.
        // Files let us read the result as soon as the journey itself exits.
        let stdout = tempfile::NamedTempFile::new_in(&out)?;
        let stderr = tempfile::NamedTempFile::new_in(&out)?;
        let supervisor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../journey-process.py");
        let status = Command::new("/usr/bin/python3")
            .arg(supervisor)
            .arg(root.join("examples/window-smoke"))
            .args(mode)
            .stdout(stdout.reopen()?)
            .stderr(stderr.reopen()?)
            .status()?;
        if !status.success() {
            // xvfb-run can forward the nested command's stderr to stdout.
            let child_output = fs::read_to_string(stdout.path())?;
            let wrapper_errors = fs::read_to_string(stderr.path())?;
            return Err(format!("{name} {status}\n{child_output}{wrapper_errors}").into());
        }
        let mut proof: Value = fs::read_to_string(stdout.path())?
            .lines()
            .rev()
            .find_map(|l| serde_json::from_str(l).ok())
            .ok_or("Missing journey result")?;
        let scratch = PathBuf::from(
            proof["evidence"]
                .as_str()
                .ok_or("Missing capture directory")?,
        );
        if !scratch.starts_with(env::temp_dir())
            || !scratch
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("amplefile-window-smoke-"))
        {
            return Err("Unexpected capture location".into());
        }
        let mut row =
            json!({"name":name,"exampleArgs":mode.into_iter().collect::<Vec<_>>(),"assertions":{}});
        proof
            .as_object_mut()
            .ok_or("Malformed journey result")?
            .remove("evidence");
        if let Some(first) = proof.get_mut("firstRow").and_then(Value::as_object_mut) {
            first.remove("folder");
        }
        row["assertions"] = proof;
        if let Some(file) = screenshot {
            let captured = if mode == Some("--questions-accessible") {
                "accessible-question.png"
            } else {
                file
            };
            let destination = out.join(captured);
            fs::copy(scratch.join(file), &destination).map_err(|error| {
                io::Error::other(format!("Could not collect {name} capture {file}: {error}"))
            })?;
            row["screenshot"] = json!({"file":captured,"sha256":sha(&destination)?});
        }
        if mode == Some("--questions") {
            let file = "after-answer-other-window.png";
            fs::copy(scratch.join(file), out.join(file))?;
            row["afterAnswerScreenshot"] = json!({"file":file,"sha256":sha(&out.join(file))?});
        }
        results.push(row);
    }
    if before != hashes(&root)? {
        return Err("The binary bundle changed during the journeys.".into());
    }
    let receipt = json!({"schemaVersion":1,"observedAtUnix":SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),"kernel":fs::read_to_string("/proc/sys/kernel/osrelease")?.trim(),"display":"Xvfb, 1280×800 native clients, lavapipe, private test profiles","binarySha256":before,"journeys":results});
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    println!("{}", out.join("receipt.json").display());
    Ok(())
}
