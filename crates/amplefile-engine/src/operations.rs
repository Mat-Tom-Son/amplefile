//! Additional task-scoped operations shared by the installed CLI and harness tools.
use crate::{Engine, Uuid};
use amplefile_core::RecoverPoison;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "operation",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EngineOperation {
    JobStart {
        task: Uuid,
        command: String,
        name: Option<String>,
        cwd: Option<PathBuf>,
        timeout: Option<u64>,
        #[serde(default)]
        interactive: bool,
        #[serde(default)]
        service: bool,
    },
    Jobs {
        conversation: Option<String>,
        #[serde(default)]
        running: bool,
    },
    JobShow {
        job: String,
    },
    JobOutput {
        job: String,
        offset: Option<u64>,
        limit: Option<u64>,
        wait: Option<f64>,
        until: Option<String>,
        task: Option<Uuid>,
    },
    JobStop {
        parent: Option<Uuid>,
        job: String,
    },
    JobInput {
        task: Uuid,
        job: String,
        text: String,
        #[serde(default)]
        eof: bool,
    },
    Compact {
        conversation: String,
        instructions: Option<String>,
    },
    Worktree {
        task: Uuid,
        action: crate::WorktreeAction,
        id: Option<String>,
        revision: Option<String>,
    },
    Checklist {
        task: Uuid,
        items: Value,
    },
}
impl EngineOperation {
    pub fn name(&self) -> &'static str {
        match self {
            Self::JobStart { .. } => "jobs.start",
            Self::Jobs { .. } => "jobs.list",
            Self::JobShow { .. } => "jobs.show",
            Self::JobOutput { .. } => "jobs.output",
            Self::JobStop { .. } => "jobs.stop",
            Self::JobInput { .. } => "jobs.input",
            Self::Compact { .. } => "chat.compact",
            Self::Worktree { .. } => "worktrees.manage",
            Self::Checklist { .. } => "requests.checklist",
        }
    }
}
impl crate::TurnRecord {
    /// Native adapters implement a fixed protocol. ACP advertises commands for
    /// each particular session.
    pub fn offers_compaction(&self) -> bool {
        match self.request.harness {
            crate::Harness::Copilot | crate::Harness::Antigravity => {
                self.advertised_compaction == Some(true)
            }
            crate::Harness::ClaudeCode | crate::Harness::Codex | crate::Harness::Pi => true,
        }
    }
}
impl Engine {
    pub fn compact(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        chat: &str,
        instructions: Option<&str>,
    ) -> crate::EngineResult<crate::TurnRecord> {
        let last = self
            .list(Some(chat))?
            .into_iter()
            .filter(|r| {
                r.connected_folder_id.as_deref() == owner
                    && (owner.is_some() || r.is_agent)
                    && !r.compaction
            })
            .max_by_key(|r| r.started_at_ms)
            .ok_or_else(|| crate::invalid("No saved harness session for this Chat."))?;
        let mut req = last.request;
        if let Some(model) = self.saved_model(owner, Some(chat))? {
            req.harness = model.id;
            req.model = Some(model.model);
        }
        let custom = instructions.unwrap_or("").trim();
        if req.harness != crate::Harness::Pi && !custom.is_empty() {
            return Err(crate::invalid(
                "This harness takes no compaction instructions. Compact the Chat without instructions.",
            ).into());
        }
        req.id = receipt;
        req.prompt = if custom.is_empty() {
            "/compact".into()
        } else {
            format!("/compact {custom}")
        };
        self.start_with_identity(req, owner, last.is_agent, crate::Admission::Compact)
    }
    pub fn removed_folder(
        &self,
        owner: Option<&str>,
        op: &EngineOperation,
    ) -> crate::EngineResult<Option<String>> {
        if let EngineOperation::Worktree {
            action: crate::WorktreeAction::Archive,
            id: Some(id),
            ..
        } = op
        {
            self.inner.worktrees.registration(owner, id)
        } else {
            Ok(None)
        }
    }
    pub fn operate(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        op: EngineOperation,
    ) -> crate::EngineResult<Value> {
        match op {
            EngineOperation::Worktree {
                task,
                action,
                id,
                revision,
            } => self
                .inner
                .worktrees
                .operate(self, receipt, owner, task, (action, id, revision)),
            EngineOperation::Compact {
                conversation,
                instructions,
            } => {
                let r = self.compact(receipt, owner, &conversation, instructions.as_deref())?;
                let mut state = crate::lock(&self.inner.state);
                state = self
                    .inner
                    .drained
                    .wait_while(state, |s| s.active.contains_key(&r.request.id))
                    .recover_poison();
                drop(state);
                let r = self.get(r.request.id)?;
                if r.status != crate::TurnStatus::Succeeded {
                    return Err(crate::EngineError::failure(
                        r.error.unwrap_or_else(|| "Compaction stopped.".into()),
                    ));
                }
                Ok(
                    serde_json::json!({"taskId":receipt,"conversationId":conversation,"compacted":true}),
                )
            }
            EngineOperation::Checklist { task, items } => self.set_checklist(task, owner, items),
            op => self.inner.jobs.operate(self, receipt, owner, op),
        }
    }
}
