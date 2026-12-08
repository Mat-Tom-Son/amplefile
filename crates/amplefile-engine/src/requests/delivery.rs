//! Resolve completed child work and queue its durable continuation.
use super::*;

impl Graph {
    pub(super) fn waiting_questions<'a>(
        &'a self,
        record: &'a Value,
    ) -> impl Iterator<Item = &'a Value> {
        rows(record, "questionIds")
            .filter_map(|id| self.questions.get(id.as_str()?))
            .filter(|q| {
                (q["state"] == "open"
                    || (q["state"] == "answered"
                        && q.get("continuationTaskId") == Some(&Value::Null)))
                    && q["expiresAt"].as_str().is_none_or(|v| {
                        DateTime::parse_from_rfc3339(v)
                            .is_ok_and(|at| at.timestamp_millis() > now() as i64)
                    })
            })
    }
    pub fn note_child_read(&mut self, reader: &str, task: &str, result: bool) -> io::Result<()> {
        let Some(child) = self.tasks.get(task).and_then(|key| self.records.get(key)) else {
            return Ok(());
        };
        if rows(child, "turns")
            .last()
            .is_none_or(|t| t["taskId"] != task)
        {
            return Ok(());
        }
        let Some(mut parent) = child["parentRequestId"]
            .as_str()
            .and_then(|id| self.records.get(id))
            .cloned()
        else {
            return Ok(());
        };
        if rows(&parent, "turns").last().is_none_or(|t| {
            t["taskId"] != reader || !matches!(t["state"].as_str(), Some("running" | "accepted"))
        }) {
            return Ok(());
        }
        let (key, ids) = if result {
            if !matches!(
                child["state"].as_str(),
                Some("done" | "partial" | "failed" | "stopped" | "expired")
            ) {
                return Ok(());
            }
            ("deliveredChildTaskIds", vec![task])
        } else {
            let questions: Vec<_> = self.waiting_questions(child).collect();
            if questions.iter().any(|q| q["respondent"] != "person") {
                return Ok(());
            }
            (
                "seenQuestionIds",
                questions
                    .into_iter()
                    .filter_map(|q| q["questionId"].as_str())
                    .collect(),
            )
        };
        let fresh: Vec<_> = ids
            .into_iter()
            .filter(|id| !rows(&parent, key).any(|seen| seen == *id))
            .collect();
        if fresh.is_empty() {
            return Ok(());
        }
        if parent[key].is_null() {
            parent[key] = json!([]);
        }
        for id in fresh {
            push(&mut parent, key, json!(id))?;
        }
        self.commit(Changes {
            records: vec![parent],
            ..Default::default()
        })
    }
    pub fn mark_read(&mut self, rid: &str, job: &str) -> io::Result<()> {
        let mut r = self.records.get(rid).cloned().ok_or_else(missing)?;
        if rows(&r, "deliveredJobIds").any(|v| v == job) {
            return Ok(());
        }
        if r["deliveredJobIds"].is_null() {
            r["deliveredJobIds"] = json!([]);
        }
        push(&mut r, "deliveredJobIds", json!(job))?;
        self.commit(Changes {
            records: vec![r],
            ..Default::default()
        })
    }
    pub fn delivery_targets(&self, task: Uuid) -> Vec<String> {
        let Some(r) = self
            .tasks
            .get(&task.to_string())
            .and_then(|id| self.records.get(id))
        else {
            return vec![];
        };
        ["requestId", "parentRequestId"]
            .iter()
            .filter_map(|key| r[*key].as_str().map(str::to_owned))
            .collect()
    }
    pub fn delivery(&self, id: &str, manual: bool) -> io::Result<Option<Delivery>> {
        let Some(r) = self.records.get(id) else {
            return Ok(None);
        };
        if self.check_budget(r).is_err()
            || !r["reconciledAt"].is_null()
            || !r["stopRequestedAt"].is_null()
            || rows(r, "turns").any(|t| {
                matches!(
                    t["state"].as_str(),
                    Some("running" | "accepted" | "aborted" | "failed" | "interrupted")
                )
            })
            || rows(r, "questionIds")
                .filter_map(|q| self.questions.get(q.as_str()?))
                .any(|q| q["state"] == "open")
        {
            return Ok(None);
        }
        let mut tasks = vec![];
        let mut releases = vec![];
        for child in rows(r, "childRequestIds").filter_map(|id| self.records.get(id.as_str()?)) {
            let Some(last) = rows(child, "turns").last() else {
                continue;
            };
            let Some(task) = last["taskId"].as_str() else {
                continue;
            };
            if matches!(last["state"].as_str(), Some("running" | "accepted"))
                || rows(r, "deliveredChildTaskIds").any(|v| v == task)
            {
                continue;
            }
            if child["engineChild"].is_object() {
                continue;
            }
            if last["state"] == "succeeded" && !rows(child, "results").any(|r| r["taskId"] == task)
            {
                let waiting: Vec<_> = self.waiting_questions(child).collect();
                if !waiting.is_empty()
                    && waiting.iter().all(|q| {
                        q["respondent"] == "person"
                            && rows(r, "seenQuestionIds").any(|seen| seen == &q["questionId"])
                    })
                {
                    continue;
                }
            }
            let mut payload = json!({"taskId":task,"state":child["state"]});
            let mut reports = vec![];
            for result in rows(child, "results").filter(|v| v["taskId"] == task) {
                let rid = string(child, "requestId")?;
                let result_id = string(result, "resultId")?;
                if !safe_id(&rid, "req") || !safe_id(&result_id, "res") {
                    return Err(invalid("Invalid recorded result id."));
                }
                let path = self
                    .base
                    .join("results")
                    .join(rid)
                    .join(format!("{result_id}.json"));
                let released: Value = serde_json::from_reader(File::open(path)?)?;
                let env = &released["envelope"];
                let mut entry = json!({"resultId":result_id,"outcome":env["outcome"]});
                // Preserve the exact envelope on disk, release a bounded summary to the model.
                let summary = env["summary"].as_str().unwrap_or("");
                entry["summary"] = summary.chars().take(16_384).collect::<String>().into();
                for field in ["data", "files"] {
                    if let Some(v) = env.get(field) {
                        // Large releases stay accessible by result ID. Avoid truncating
                        // a structured value into ambiguous or invalid JSON.
                        if serde_json::to_vec(v)?.len() <= 32 * 1024 {
                            entry[field] = v.clone();
                        } else {
                            entry["lookupRequired"] = true.into();
                        }
                    }
                }
                reports.push(entry);
            }
            payload["results"] = json!(reports);
            let questions=rows(child,"questionIds").filter_map(|q|self.questions.get(q.as_str()?)).filter(|q|q["respondent"]=="parent" && q["state"]=="open" && q["taskId"]==task)
                .map(|q|json!({
                    "questionId": q["questionId"],
                    "text": q["text"].as_str().unwrap_or("").chars().take(16_384).collect::<String>()
                })).collect::<Vec<_>>();
            payload["questions"] = json!(questions);
            tasks.push(task.into());
            releases.push(payload);
            if releases.len() >= 32 {
                break;
            }
        }
        let mut jobs = Vec::new();
        for job in request_jobs(r).filter(|job| {
            job["state"] != "running"
                && !rows(r, "deliveredJobIds").any(|seen| seen == &job["jobId"])
        }) {
            let jid = string(job, "jobId")?;
            if !crate::jobs::valid_id(&jid) {
                return Err(invalid("Invalid job id in request record."));
            }
            // Output remains in the owning machine-local job store. Only this task's
            // own end-of-output reaches a continuation in its own Chat.
            let files = self
                .base
                .parent()
                .ok_or_else(|| invalid("Missing request profile folder."))?
                .join("jobs")
                .join(&jid);
            let counts = serde_json::json!({"bytes":0,"lines":0,"droppedBytes":0,"droppedLines":0});
            let output = crate::job_output::read(&files, &counts, None, Some(100))?;
            releases.push(json!({
                "job": job,
                "output": output["content"].as_str().unwrap_or("").chars().take(8192).collect::<String>()
            }));
            jobs.push(jid);
            if jobs.len() >= 16 {
                break;
            }
        }
        if tasks.is_empty() && jobs.is_empty() {
            return Ok(None);
        }
        let settings = self.base.join("settings.json");
        if !manual && settings.exists() {
            let settings: Value = serde_json::from_reader(File::open(settings)?)?;
            if settings["continuationsEnabled"] == false {
                return Ok(None);
            }
        }
        let template = rows(r, "turns")
            .next()
            .and_then(|t| t["taskId"].as_str()?.parse::<Uuid>().ok())
            .ok_or_else(missing)?;
        let text = format!(
            "The following delegated tasks or background jobs settled or need an answer. Use the selected results and questions to continue your assignment.\n{}",
            serde_json::to_string(&releases)?
        );
        Ok(Some(Delivery {
            manual,
            request: id.into(),
            tasks,
            jobs,
            text,
            template,
        }))
    }
}
