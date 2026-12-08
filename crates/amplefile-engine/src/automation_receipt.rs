//! Public, bounded fields of a run receipt, including receipts from earlier releases.
use super::{millis, stamp};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, BufRead, BufReader},
    path::Path,
    sync::LazyLock,
};

const MAX_JOURNAL_BYTES: u64 = 16 * 1024 * 1024;

pub(super) fn rotate(live: &Path) -> io::Result<()> {
    let file = match File::open(live) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if file.metadata()?.len() <= MAX_JOURNAL_BYTES {
        return Ok(());
    }
    let mut open = HashSet::new();
    for line in BufReader::new(file).split(b'\n') {
        let line = line?;
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        // Keep the live segment if its contents cannot prove every run settled.
        let Ok(receipt) = serde_json::from_slice::<Value>(&line) else {
            return Ok(());
        };
        if receipt["scope"] == "run"
            && let Some(id) = receipt["runId"].as_str()
        {
            if receipt["outcome"] == "accepted" {
                open.insert(id.to_owned());
            } else {
                open.remove(id);
            }
        }
    }
    if !open.is_empty() {
        return Ok(());
    }
    fs::rename(live, live.with_file_name("receipts.1.jsonl"))?;
    if let Some(parent) = live.parent() {
        File::open(parent)?.sync_all()?;
    }
    Ok(())
}

static CONTROL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}]").unwrap());
pub(super) fn scrub_detail(value: &str) -> String {
    let mut units = 0;
    CONTROL
        .replace_all(value, "�")
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= 2000
        })
        .collect()
}
pub(super) fn text(v: &Value) -> Option<&str> {
    v.as_str()
        .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 4096 && !CONTROL.is_match(s))
}
fn list(v: &Value) -> Option<Vec<&str>> {
    v.as_array()?
        .iter()
        .map(text)
        .collect::<Option<Vec<_>>>()
        .filter(|v| v.len() <= 128)
}
fn cause(v: &Value) -> Option<Value> {
    let kind = v["kind"].as_str()?;
    match kind {
        "scheduled" | "resume" => Some(json!({"kind":kind,"slotAt":stamp(millis(&v["slotAt"])?) })),
        "run-now" => {
            let mut out = json!({"kind":kind});
            if let Some(id) = text(&v["requestId"]) {
                out["requestId"] = id.into();
            }
            if matches!(
                v["surface"].as_str(),
                Some("cli" | "popover" | "main-window")
            ) {
                out["surface"] = v["surface"].clone();
            }
            Some(out)
        }
        "files-changed" => {
            let digest = v["snapshotDigest"].as_str().filter(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })?;
            let total = v["changedCount"]
                .as_u64()
                .filter(|n| (1..=100_000).contains(n))?;
            let mut out = json!({"kind":kind,"connectedFolderId":text(&v["connectedFolderId"])?,"snapshotDigest":digest,"changedCount":total});
            if let Some(paths) = list(&v["changedPaths"]).filter(|p| !p.is_empty()) {
                out["changedPaths"] = json!(paths);
            }
            if let Some(n) = v["followUp"]["count"]
                .as_u64()
                .filter(|n| (1..=total).contains(n))
            {
                out["followUp"] = json!({"count":n});
            }
            if let Some(n) = v["catchUp"]["count"]
                .as_u64()
                .filter(|n| (1..=total).contains(n))
                && matches!(
                    v["catchUp"]["reason"].as_str(),
                    Some("closed" | "asleep" | "off" | "unavailable")
                )
            {
                out["catchUp"] = json!({"count":n,"reason":v["catchUp"]["reason"]});
            }
            Some(out)
        }
        _ => None,
    }
}
fn placeholders(v: &Value) -> Option<Vec<Value>> {
    v.as_array().filter(|a|(1..=32).contains(&a.len()))?.iter().map(|r| {
        let name = text(&r["name"]).filter(|s|s.encode_utf16().count()<=128)?;
        let content = r["text"].as_str().filter(|s|s.encode_utf16().count()<=1024*1024)?;
        let bytes = r["bytes"].as_u64().filter(|n|*n < 1<<53)?;
        Some(json!({"name":name,"text":content,"bytes":bytes,"truncated":r["truncated"].as_bool()?}))
    }).collect()
}
pub(super) fn project(row: &Value) -> Value {
    let mut out = json!({"automationId":row["automationId"],"at":stamp(millis(&row["at"]).expect("validated receipt timestamp")),"scope":row["scope"],"outcome":row["outcome"]});
    for key in [
        "runId",
        "hopId",
        "title",
        "digest",
        "detail",
        "connectedFolderId",
        "fromConnectedFolderId",
        "toConnectedFolderId",
        "conversationId",
        "taskId",
        "restorePointId",
        "failedHopId",
        "surface",
        "requestId",
        "occurrenceId",
        "scheduledRunId",
    ] {
        if let Some(s) = text(&row[key]) {
            out[key] = s.into();
        }
    }
    for key in [
        "checkpointIds",
        "sourcePaths",
        "copiedPaths",
        "stoppedHopTaskIds",
        "missingConnectedFolderIds",
    ] {
        if let Some(v) = list(&row[key]) {
            out[key] = json!(v);
        }
    }
    for key in ["fileCount", "totalBytes", "messageBytes"] {
        if let Some(n) = row[key].as_u64() {
            out[key] = n.into();
        } else if let Some(n) = row[key].as_f64().filter(|n| *n >= 0.) {
            out[key] = json!(n.floor());
        }
    }
    if matches!(row["hopKind"].as_str(), Some("chat" | "agent" | "files")) {
        out["hopKind"] = row["hopKind"].clone();
    }
    if row["partial"] == true && row["outcome"] == "succeeded" {
        out["partial"] = true.into();
    }
    if let Some(v) = cause(&row["cause"]) {
        out["cause"] = v;
    }
    if let Some(v) = placeholders(&row["placeholders"]) {
        out["placeholders"] = v.into();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn journal_rotates_after_a_large_active_run_settles() -> io::Result<()> {
        use std::io::Write;
        let temp = tempfile::tempdir()?;
        let engine = crate::Engine::open_with_programs(temp.path(), Default::default())?;
        let service = super::super::Automations::open(temp.path(), engine)?;
        let row = |outcome: &str| {
            json!({
                "scope":"run","outcome":outcome,"automationId":"automation-rotation","runId":"test-run"
            })
        };
        service.append(row("accepted"))?;
        let live = temp.path().join("automations/receipts.jsonl");
        let rotated = live.with_file_name("receipts.1.jsonl");
        let mut file = fs::OpenOptions::new().append(true).open(&live)?;
        let mut padding = [b' '; 64 * 1024];
        padding[padding.len() - 1] = b'\n';
        for _ in 0..(MAX_JOURNAL_BYTES as usize / padding.len()) {
            file.write_all(&padding)?;
        }
        file.sync_all()?;
        service.append(row("succeeded"))?;
        assert!(!rotated.exists());
        service.append(
            json!({"scope":"automation","outcome":"enabled","automationId":"automation-next"}),
        )?;
        assert!(rotated.metadata()?.len() > MAX_JOURNAL_BYTES);
        assert!(live.metadata()?.len() < 1024);
        let receipts = service.receipts(None)?;
        assert_eq!(receipts.len(), 3);
        assert_eq!(receipts[0]["outcome"], "accepted");
        assert_eq!(receipts[1]["outcome"], "succeeded");
        assert_eq!(receipts[2]["automationId"], "automation-next");
        Ok(())
    }
    #[test]
    fn projection_bounds_nested_fields_and_normalizes_timestamp() {
        let row = json!({"scope":"run","at":"2026-12-01T14:00:00+02:00","outcome":"succeeded","automationId":"id","title":"日本語".repeat(1000),
            "cause":{"kind":"run-now","requestId":"id","private":"details","surface":"unknown"},
            "placeholders":[{"name":"files","text":"one\ntwo","bytes":7,"truncated":false,"private":"extra"}],
            "copiedPaths":vec!["path";129],"detail":"unsafe\u{200e}text"});
        let v = project(&row);
        assert_eq!(v["at"], "2026-12-01T12:00:00.000Z");
        assert_eq!(v["cause"], json!({"kind":"run-now","requestId":"id"}));
        assert_eq!(v["title"], row["title"]);
        assert!(
            v.get("copiedPaths").is_none()
                && v.get("detail").is_none()
                && v["placeholders"][0].get("private").is_none()
        );
    }
}
