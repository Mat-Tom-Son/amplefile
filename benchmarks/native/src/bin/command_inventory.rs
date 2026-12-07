//! Compare command discovery with the reference CLI declaration. Functional
//! qualification still needs the independent outcomes in the scorecard.
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{env, fs, io::Write, path::Path, process::Command};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 3 {
        return Err(
            "Usage: command_inventory REFERENCE_ACT_COMMANDS.ts NATIVE_CLI NEW_REPORT.json".into(),
        );
    }
    let source = fs::read_to_string(&args[0])?;
    let (_, names) = source
        .split_once("export type AmpleFileCliActCommandName =")
        .ok_or("Missing released contract")?;
    let names = names
        .lines()
        .skip_while(|l| l.trim().is_empty())
        .take_while(|l| !l.trim().is_empty())
        .filter_map(|l| {
            l.trim()
                .strip_prefix("| \"")
                .and_then(|s| s.split_once('"').map(|(name, _)| name))
        });
    let commands = names
        .chain([
            "help",
            "version",
            "context",
            "tasks.list",
            "connected-folders.list",
            "skill",
            "chat.wait",
            "agent.wait",
            "automations.wait",
        ])
        .collect::<std::collections::BTreeSet<_>>();
    if !commands.contains("receipts.show") || !commands.contains("files.create") {
        return Err("Incomplete reference command union".into());
    }
    let mut present = Vec::new();
    let mut missing = Vec::new();
    for verb in &commands {
        let output = Command::new(&args[1])
            .args(verb.split('.'))
            .arg("--help")
            .output()?;
        if output.status.success() && (!output.stdout.is_empty() || *verb == "help") {
            present.push(*verb);
        } else {
            missing.push(*verb);
        }
    }
    let hash = |path: &Path| -> std::io::Result<String> {
        Ok(format!("{:x}", Sha256::digest(fs::read(path)?)))
    };
    let mut report = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&args[2])?;
    serde_json::to_writer_pretty(
        &mut report,
        &json!({"scenario":"CLI-02-discovery","reference_source_sha256":hash(args[0].as_ref())?,"cli_sha256":hash(args[1].as_ref())?,"reference_count":commands.len(),"discovered_count":present.len(),"discovered":present,"missing":missing,"oracle":"A reference verb is discoverable if the native CLI accepts that command path with --help and supplies nonempty help. Contracts, flags, JSON, effects, storage, replay and error behavior each need functional evidence."}),
    )?;
    writeln!(report)?;
    println!(
        "{} of {} reference command paths advertised",
        present.len(),
        commands.len()
    );
    Ok(())
}
