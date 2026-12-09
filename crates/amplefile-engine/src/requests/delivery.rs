//! Resolve completed child work and queue its durable continuation.
use super::*;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeliverySettings {
    continuations_enabled: Option<bool>,
}

impl Graph {
    pub(super) fn waiting_questions<'a>(
        &'a self,
        record: &'a RequestRecord,
    ) -> impl Iterator<Item = &'a Question> {
        record
            .question_ids
            .iter()
            .filter_map(|id| self.questions.get(id))
            .filter(|q| {
                (q.state.as_deref() == Some("open")
                    || (q.state.as_deref() == Some("answered")
                        && q.continuation_task_id.as_ref().is_none()))
                    && q.expires_at.as_deref().is_none_or(|v| {
                        DateTime::parse_from_rfc3339(v)
                            .is_ok_and(|at| at.timestamp_millis() > now() as i64)
                    })
            })
    }
    pub fn note_child_read(&mut self, reader: &str, task: &str, result: bool) -> io::Result<()> {
        let Some(child) = self.tasks.get(task).and_then(|key| self.records.get(key)) else {
            return Ok(());
        };
        if child
            .turns
            .iter()
            .last()
            .is_none_or(|t| t.task_id.as_deref() != Some(task))
        {
            return Ok(());
        }
        let Some(mut parent) = child
            .parent_request_id
            .as_deref()
            .and_then(|id| self.records.get(id))
            .cloned()
        else {
            return Ok(());
        };
        if parent.turns.iter().last().is_none_or(|t| {
            t.task_id.as_deref() != Some(reader)
                || !matches!(t.state.as_deref(), Some("running" | "accepted"))
        }) {
            return Ok(());
        }
        let (delivered, ids) = if result {
            if !matches!(
                child.state.as_deref(),
                Some("done" | "partial" | "failed" | "stopped" | "expired")
            ) {
                return Ok(());
            }
            (&mut parent.delivered_child_task_ids, vec![task])
        } else {
            let questions: Vec<_> = self.waiting_questions(child).collect();
            if questions
                .iter()
                .any(|q| q.respondent.as_deref() != Some("person"))
            {
                return Ok(());
            }
            (
                &mut parent.seen_question_ids,
                questions
                    .into_iter()
                    .filter_map(|q| q.question_id.as_deref())
                    .collect(),
            )
        };
        let fresh: Vec<_> = ids
            .into_iter()
            .filter(|id| !delivered.iter().any(|seen| seen == *id))
            .map(str::to_owned)
            .collect();
        if fresh.is_empty() {
            return Ok(());
        }
        delivered.get_or_insert_default().extend(fresh);
        self.commit(Changes {
            records: vec![parent],
            ..Default::default()
        })
    }
    pub fn mark_read(&mut self, rid: &str, job: &str) -> io::Result<()> {
        let mut r = self.records.get(rid).cloned().ok_or_else(missing)?;
        if r.delivered_job_ids.iter().any(|v| v == job) {
            return Ok(());
        }
        r.delivered_job_ids
            .get_or_insert_default()
            .push(job.to_owned());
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
        [&r.request_id, &r.parent_request_id]
            .into_iter()
            .filter_map(|id| id.as_deref().map(str::to_owned))
            .collect()
    }
    pub fn delivery(&self, id: &str, manual: bool) -> io::Result<Option<Delivery>> {
        let Some(r) = self.records.get(id) else {
            return Ok(None);
        };
        if self.check_budget(r).is_err()
            || !r.reconciled_at.as_ref().is_none()
            || !r.stop_requested_at.as_ref().is_none()
            || r.turns.iter().any(|t| {
                matches!(
                    t.state.as_deref(),
                    Some("running" | "accepted" | "aborted" | "failed" | "interrupted")
                )
            })
            || r.question_ids
                .iter()
                .filter_map(|q| self.questions.get(q))
                .any(|q| q.state.as_deref() == Some("open"))
        {
            return Ok(None);
        }
        let mut tasks = vec![];
        let mut releases = vec![];
        for child in r
            .child_request_ids
            .iter()
            .filter_map(|id| self.records.get(id))
        {
            let Some(last) = child.turns.iter().last() else {
                continue;
            };
            let Some(task) = last.task_id.as_deref() else {
                continue;
            };
            if matches!(last.state.as_deref(), Some("running" | "accepted"))
                || r.delivered_child_task_ids.iter().any(|v| v == task)
            {
                continue;
            }
            if child.engine_child.as_ref().is_some() {
                continue;
            }
            if last.state.as_deref() == Some("succeeded")
                && !child
                    .results
                    .iter()
                    .any(|r| r.task_id.as_deref() == Some(task))
            {
                let waiting: Vec<_> = self.waiting_questions(child).collect();
                if !waiting.is_empty()
                    && waiting.iter().all(|q| {
                        q.respondent.as_deref() == Some("person")
                            && r.seen_question_ids
                                .iter()
                                .any(|seen| Some(seen.as_str()) == q.question_id.as_deref())
                    })
                {
                    continue;
                }
            }
            let mut payload = json!({"taskId":task,"state":child.state});
            let mut reports = vec![];
            for result in child
                .results
                .iter()
                .filter(|v| v.task_id.as_deref() == Some(task))
            {
                let rid = required(&child.request_id, "requestId")?;
                let result_id = required(&result.result_id, "resultId")?;
                if !safe_id(rid, "req") || !safe_id(result_id, "res") {
                    return Err(invalid("Invalid recorded result id."));
                }
                let path = self
                    .base
                    .join("results")
                    .join(rid)
                    .join(format!("{result_id}.json"));
                let released: ResultRecord = serde_json::from_reader(File::open(path)?)?;
                let empty = ResultEnvelope::default();
                let env = released.envelope.as_ref().unwrap_or(&empty);
                let mut entry = json!({"resultId":result_id,"outcome":env.outcome});
                // Preserve the exact envelope on disk, release a bounded summary to the model.
                let summary = env.summary.as_deref().unwrap_or("");
                entry["summary"] = summary.chars().take(16_384).collect::<String>().into();
                for (field, value) in [
                    (
                        "data",
                        (!env.data.is_missing())
                            .then(|| serde_json::to_value(&env.data))
                            .transpose()?,
                    ),
                    (
                        "files",
                        (!env.files.is_missing())
                            .then(|| serde_json::to_value(&env.files))
                            .transpose()?,
                    ),
                ] {
                    if let Some(v) = value {
                        // Large releases stay accessible by result ID. Avoid truncating
                        // a structured value into ambiguous or invalid JSON.
                        if serde_json::to_vec(&v)?.len() <= 32 * 1024 {
                            entry[field] = v;
                        } else {
                            entry["lookupRequired"] = true.into();
                        }
                    }
                }
                reports.push(entry);
            }
            payload["results"] = json!(reports);
            let questions=child.question_ids.iter().filter_map(|q|self.questions.get(q)).filter(|q|q.respondent.as_deref() == Some("parent") && q.state.as_deref() == Some("open") && q.task_id.as_deref() == Some(task))
                .map(|q|json!({
                    "questionId": q.question_id,
                    "text": q.text.as_deref().unwrap_or("").chars().take(16_384).collect::<String>()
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
            job.state.as_deref() != Some("running")
                && !r
                    .delivered_job_ids
                    .iter()
                    .any(|seen| Some(seen.as_str()) == job.job_id.as_deref())
        }) {
            let jid = required(&job.job_id, "jobId")?;
            if !crate::jobs::valid_id(jid) {
                return Err(invalid("Invalid job id in request record."));
            }
            // Output remains in the owning machine-local job store. Only this task's
            // own end-of-output reaches a continuation in its own Chat.
            let files = self
                .base
                .parent()
                .ok_or_else(|| invalid("Missing request profile folder."))?
                .join("jobs")
                .join(jid);
            let counts = serde_json::json!({"bytes":0,"lines":0,"droppedBytes":0,"droppedLines":0});
            let output = crate::job_output::read(&files, &counts, None, Some(100))?;
            releases.push(json!({
                "job": job,
                "output": output["content"].as_str().unwrap_or("").chars().take(8192).collect::<String>()
            }));
            jobs.push(jid.to_owned());
            if jobs.len() >= 16 {
                break;
            }
        }
        if tasks.is_empty() && jobs.is_empty() {
            return Ok(None);
        }
        let settings = self.base.join("settings.json");
        if !manual && settings.exists() {
            let settings: DeliverySettings = serde_json::from_reader(File::open(settings)?)?;
            if settings.continuations_enabled == Some(false) {
                return Ok(None);
            }
        }
        let template = r
            .turns
            .iter()
            .next()
            .and_then(|t| t.task_id.as_deref()?.parse::<Uuid>().ok())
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
