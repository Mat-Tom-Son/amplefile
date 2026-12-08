//! Compare independently executed released and native public CLI probes.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, env, fs, io, path::PathBuf, process::ExitCode};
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
    for name in x.keys().chain(y.keys()).collect::<BTreeSet<_>>() {
        let v = x.get(name);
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
            passed.push(name);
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
    let report = json!({"scenario":a["scenario"],"releaseEvidenceSha256":format!("{:x}",Sha256::digest(&left)),"nativeEvidenceSha256":format!("{:x}",Sha256::digest(&right)),"releasedCliSha256":a["cliSha256"],"nativeCliSha256":b["cliSha256"],"passedCount":passed.len(),"failedCount":failed.len(),"passed":passed,"failed":failed,"compatible":ok});
    let file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(output)?;
    serde_json::to_writer_pretty(file, &report)?;
    eprintln!("{} matched, {} differed", passed.len(), failed.len());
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
