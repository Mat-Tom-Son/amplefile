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
    if args.next().is_some() {
        return Err("Usage: record_journeys BUILD_DIRECTORY RECEIPT_DIRECTORY".into());
    }
    fs::create_dir_all(&out)?;
    if fs::read_dir(&out)?.next().is_some() {
        return Err("Choose an empty receipt directory".into());
    }
    let before = hashes(&root)?;
    let mut results = vec![];
    let scenarios = [
        (
            "File manager and harness interaction",
            None,
            Some("question.png"),
        ),
        (
            "System tray and Agent",
            Some("--tray"),
            Some("tray-overview.png"),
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
    ];
    for (name, mode, screenshot) in scenarios {
        eprintln!("Running {name}");
        let output = Command::new(root.join("examples/window-smoke"))
            .args(mode)
            .output()?;
        if !output.status.success() {
            return Err(format!(
                "{name} {}\n{}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )
            .into());
        }
        let mut proof: Value = String::from_utf8(output.stdout)?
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
            fs::copy(scratch.join(file), out.join(file))?;
            row["screenshot"] = json!({"file":file,"sha256":sha(&out.join(file))?});
        }
        results.push(row);
    }
    if before != hashes(&root)? {
        return Err("The binary bundle changed during the journeys.".into());
    }
    let receipt = json!({"schemaVersion":1,"observedAtUnix":SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),"kernel":fs::read_to_string("/proc/sys/kernel/osrelease")?.trim(),"display":"Xvfb, 1280×800, lavapipe, private test profiles","binarySha256":before,"journeys":results});
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    println!("{}", out.join("receipt.json").display());
    Ok(())
}
