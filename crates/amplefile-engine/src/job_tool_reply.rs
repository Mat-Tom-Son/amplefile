//! Worker-facing background job results keep the machine records in MCP data.
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::fmt::Write;

fn duration(job: &Value) -> String {
    let time = |field: &str| {
        job[field]
            .as_str()
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
    };
    let end = time("endedAt").map_or_else(Utc::now, |t| t.with_timezone(&Utc));
    let seconds = time("startedAt")
        .or_else(|| time("createdAt"))
        .map_or(0, |start| {
            (end.signed_duration_since(start).num_milliseconds().max(0) + 500) / 1000
        });
    match seconds {
        0..=59 => format!("{seconds} s"),
        60..=3599 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} min", seconds / 3600, seconds / 60 % 60),
    }
}

pub(super) fn started(data: &Value, wait: &Value, pattern: Option<&regex::Regex>) -> Value {
    let job = &data["job"];
    let output = &data["output"];
    let id = job["jobId"].as_str().unwrap_or("");
    let state = job["state"].as_str().unwrap_or("");
    let name = job["name"].as_str().unwrap_or("");
    let elapsed = duration(job);
    let error = job["error"]
        .as_str()
        .map_or(String::new(), |error| format!(": {error}"));
    let running = matches!(state, "accepted" | "running");
    let state_sentence = match state {
        "accepted" => "starting".into(),
        "running" => {
            let pid = job["pid"]
                .as_u64()
                .map_or(String::new(), |pid| format!("; process {pid}"));
            format!("running for {elapsed}{pid}")
        }
        "exited" if !job["signal"].is_null() => {
            let signal = job["signal"].as_str().unwrap_or("unknown");
            format!(
                "was ended by signal {signal} (exit code {}) after {elapsed}",
                job["exitCode"]
            )
        }
        "exited" => format!(
            "exited with code {} after {elapsed}",
            job["exitCode"]
                .as_i64()
                .map_or_else(|| "unknown".into(), |value| value.to_string())
        ),
        "timed_out" => format!("stopped by its timeout after {elapsed}"),
        "stopped" => format!("stopped after {elapsed}"),
        "failed" => format!("could not start{error}"),
        _ => format!("interrupted{error}"),
    };
    let mut text = format!("Background job {id} \"{name}\": {state_sentence}.");
    if !running && state != "failed" {
        let history = &job["history"];
        let history_text = match history["status"].as_str() {
            Some("captured") => {
                let count = history["fileCount"].as_u64().unwrap_or(0);
                let files = if count == 1 { "file" } else { "files" };
                format!(
                    "checkpoint {} after it ended ({count} {files} kept).",
                    history["checkpointId"].as_str().unwrap_or("")
                )
            }
            Some("pending") => "saving a checkpoint now.".into(),
            Some("unavailable") => format!(
                "no checkpoint after it ended — {}",
                history["reason"].as_str().unwrap_or("")
            ),
            Some("not_applicable") => history["reason"].as_str().unwrap_or("").into(),
            _ => "not recorded.".into(),
        };
        let _ = write!(text, "\nHistory: {history_text}");
    }
    if state != "failed" {
        let command = job["command"].as_str().unwrap_or("");
        let (first, more) = command
            .split_once('\n')
            .map_or((command, ""), |(line, _)| (line, " …"));
        let cwd = job["cwd"].as_str().unwrap_or("");
        let _ = write!(text, "\nCommand: {first}{more}\nFolder: {cwd}");
        let content = output["content"].as_str().unwrap_or("");
        let from = output["fromLine"].as_u64().unwrap_or(0);
        if let Some(re) = pattern {
            if let Some((offset, line)) = content
                .lines()
                .enumerate()
                .find(|(_, line)| re.is_match(line))
            {
                let _ = write!(text, "\nMatched line {}: {line}", from + offset as u64);
            } else if running {
                let seconds = wait.as_f64().unwrap_or(3.0);
                let _ = write!(text, "\nStill running after waiting {seconds} s.");
            }
        }
        if running {
            if job["service"] == true {
                let _ = write!(
                    text,
                    "\nThis service keeps running independently of request completion. Read it with job_output (job \"{id}\") and stop it with job_stop when no longer needed. Its exit does not start a follow-up turn."
                );
            } else {
                let _ = write!(
                    text,
                    "\nIt keeps running. Read it with job_output (job \"{id}\"; wait or until to wait for it) and stop it with job_stop. If your turn ends first, AmpleFile brings its result back to this Chat when it ends."
                );
            }
        }
        let total = output["totalLines"].as_u64().unwrap_or(0);
        let bytes = output["totalBytes"].as_u64().unwrap_or(0);
        let to = output["toLine"].as_u64().unwrap_or(0);
        if total == 0 {
            text.push_str("\nNo output yet.");
        } else {
            if from == 1 && to == total {
                let lines = if total == 1 { "line" } else { "lines" };
                let _ = write!(text, "\nOutput: {total} {lines} ({bytes} B).");
            } else {
                let _ = write!(
                    text,
                    "\nOutput: lines {from}–{to} of {total} ({bytes} B in all)."
                );
            }
            let _ = write!(text, " Next offset: {}.", output["nextOffset"]);
            if !content.is_empty() {
                let _ = write!(text, "\n\n{content}");
            }
        }
    }
    json!({
        "content":[{"type":"text","text":text}],
        "structuredContent":{"jobId":id,"state":state},
        "isError":!running && !(state=="exited" && job["exitCode"] == 0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_job_reports_exit_code_and_bounded_output_in_worker_prose() {
        let result = started(
            &json!({
                "job":{"jobId":"fixture","name":"Write text","command":"printf ready\nexit 7","cwd":"/fixture","state":"exited","exitCode":7,
                    "startedAt":"2025-01-01T00:00:00Z","endedAt":"2025-01-01T00:00:02Z",
                    "history":{"status":"not_applicable","reason":"The AmpleFile Agent has no Connected Folder History."}},
                "output":{"content":"ready","fromLine":1,"toLine":1,"nextOffset":2,"totalLines":1,"totalBytes":5}
            }),
            &json!(3),
            Some(&regex::Regex::new("^ready$").unwrap()),
        );
        assert_eq!(result["isError"], true);
        assert_eq!(
            result["structuredContent"],
            json!({"jobId":"fixture","state":"exited"})
        );
        assert_eq!(
            result["content"][0]["text"],
            "Background job fixture \"Write text\": exited with code 7 after 2 s.\nHistory: The AmpleFile Agent has no Connected Folder History.\nCommand: printf ready …\nFolder: /fixture\nMatched line 1: ready\nOutput: 1 line (5 B). Next offset: 2.\n\nready"
        );
    }
}
