//! Compare independently executed released and native public CLI probes.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, env, fs, io, path::PathBuf, process::ExitCode};
/// Apply only the preview changes approved on 2026-12-08 to the reference.
/// Keep the actual release replies in the input evidence.
fn owner_expectation(case: &str, reference: &Value) -> Value {
    let mut expected = reference.clone();
    if case == "removed-snooze" && reference["command"] == "chat.snooze" && reference["ok"] == true
    {
        return json!({
            "command": null,
            "envelope": {"error": ["object"], "error.code": ["string"], "error.message": ["string"], "ok": ["boolean"]},
            "errorCode": "usage",
            "errorMessage": "Unknown command: chat snooze\nRun 'amplefile help' for usage.",
            "exitCode": 2,
            "fields": {"data": ["null"]},
            "ok": false,
            "stream": "stderr",
        });
    }
    if let Some(fields) = expected["fields"].as_object_mut() {
        for key in [
            "data.conversation.snoozedUntil",
            "data.conversations[].snoozedUntil",
            "data.priorLifecycle.snoozedUntil",
        ] {
            fields.remove(key);
        }
    }
    let Some(help) = reference["helpText"].as_str() else {
        return expected;
    };
    let mut changed = help.to_owned();
    if matches!(case, "help-chat" | "help-implicit" | "help-unknown") {
        changed = changed
            .replace("|snooze", "")
            .replace("       amplefile chat snooze --connected-folder <id-or-name> --conversation <id> --until <ISO-time> [--json]\n", "")
            .replace("rename, snooze, archive", "rename, archive");
    }
    match case {
        "help-implicit" | "help-unknown" => {
            let line = "  requests list|show  Follow one piece of work across Connected Folders (see 'amplefile help collaborate')\n";
            changed = changed.replace(line, &format!("{line}  requests checklist  Update a live task’s checklist (preview addition)\n  automations restore Restore a deleted Automation from its receipt (preview addition)\n"));
        }
        "help-requests" => {
            changed = changed
                .replace("       amplefile requests show --request <id> [--json]\n", "       amplefile requests show --request <id> [--json]\n       amplefile requests checklist [--connected-folder <id-or-name>] --task <id> --items <json> [--json]\n")
                .replace("so neither verb takes --connected-folder", "so list and show take no --connected-folder")
                .replace("Worker Chats stay portable and carry none of this.\n", "Worker Chats stay portable and carry none of this.\n\nPreview addition: checklist updates a live task’s checklist. Pass an array\nof items with text and a status of todo, doing, or done. For a Worker task,\npass its --connected-folder.\n");
        }
        "help-automations" => {
            changed = changed
                .replace("       amplefile automations receipts [--automation <id>] [--json]\n", "       amplefile automations receipts [--automation <id>] [--json]\n       amplefile automations restore --receipt <uuid> [--json]\n")
                .replace("run immediately. receipts lists per-run receipts. Needs the AmpleFile\napp running.", "run immediately. receipts lists per-run receipts. Needs the AmpleFile\napp running.\n\nPreview addition: restore recovers the declaration removed by the given\ndelete receipt.");
        }
        _ => {}
    }
    if changed != help {
        expected["helpTextSha256"] = format!("{:x}", Sha256::digest(changed.as_bytes())).into();
        expected["helpText"] = changed.into();
    }
    expected
}

fn run() -> Result<bool, Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [reference, candidate, output] = args.as_slice() else {
        return Err("Usage: compare_contracts RELEASE.json NATIVE.json NEW_REPORT.json".into());
    };
    let left = fs::read(reference)?;
    let right = fs::read(candidate)?;
    let a: Value = serde_json::from_slice(&left)?;
    let b: Value = serde_json::from_slice(&right)?;
    if a["variant"] != "released" || b["variant"] != "native" || a["scenario"] != b["scenario"] {
        return Err("Choose two runs of the same workload in release, native order.".into());
    }
    let x = a["checks"].as_object().ok_or("Missing release checks")?;
    let y = b["checks"].as_object().ok_or("Missing native checks")?;
    if x.is_empty() {
        return Err("Empty reference".into());
    }
    let mut passed = vec![];
    let mut failed = vec![];
    let mut owner_decisions = vec![];
    for name in x.keys().chain(y.keys()).collect::<BTreeSet<_>>() {
        let reference = x.get(name);
        let expected = reference.map(|raw| owner_expectation(name, raw));
        let v = expected.as_ref();
        let w = y.get(name);
        if v == w
            && v.is_some_and(|v| {
                v["ok"].is_boolean()
                    && v["stream"].is_string()
                    && v["exitCode"].is_number()
                    && v["fields"].is_object()
                    && v["envelope"].is_object()
            })
        {
            if v == reference {
                passed.push(name);
            } else {
                owner_decisions.push(name);
            }
        } else {
            let mut differences = vec![];
            if let (Some(v), Some(w)) = (v, w) {
                for key in [
                    "ok",
                    "exitCode",
                    "errorCode",
                    "errorMessage",
                    "helpTextSha256",
                    "helpTopic",
                    "helpText",
                    "humanText",
                    "stream",
                    "command",
                    "envelope",
                    "fields",
                ] {
                    if v[key] == w[key] {
                        continue;
                    }
                    if let (Some(s), Some(t)) = (v[key].as_object(), w[key].as_object()) {
                        for f in s.keys().chain(t.keys()).collect::<BTreeSet<_>>() {
                            if s.get(f) != t.get(f) {
                                differences.push(format!("{key}.{f}"))
                            }
                        }
                    } else if let (Some(expected), Some(actual)) =
                        (v[key].as_str(), w[key].as_str())
                    {
                        let line = expected
                            .split_inclusive('\n')
                            .zip(actual.split_inclusive('\n'))
                            .position(|(a, b)| a != b)
                            .unwrap_or_else(|| {
                                expected.lines().count().min(actual.lines().count())
                            });
                        if matches!(key, "helpText" | "humanText" | "errorMessage") {
                            differences.push(format!("{key}: line {}", line + 1));
                        } else {
                            differences.push(key.into());
                        }
                    } else {
                        differences.push(key.into());
                    }
                }
            } else {
                differences.push("case absent".into());
            }
            failed.push(json!({"case":name,"differences":differences}));
        }
    }
    let ok = failed.is_empty();
    let report = json!({"scenario":a["scenario"],"releaseEvidenceSha256":format!("{:x}",Sha256::digest(&left)),"nativeEvidenceSha256":format!("{:x}",Sha256::digest(&right)),"releasedCliSha256":a["cliSha256"],"nativeCliSha256":b["cliSha256"],"passedCount":passed.len(),"ownerDecisionCount":owner_decisions.len(),"ownerDecisions":owner_decisions,"failedCount":failed.len(),"passed":passed,"failed":failed,"compatible":ok});
    let file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(output)?;
    serde_json::to_writer_pretty(file, &report)?;
    eprintln!(
        "{} matched, {} matched owner decisions, {} differed",
        passed.len(),
        owner_decisions.len(),
        failed.len(),
    );
    Ok(ok)
}
fn main() -> io::Result<ExitCode> {
    run()
        .map(|ok| {
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        })
        .map_err(|e| io::Error::other(e.to_string()))
}
