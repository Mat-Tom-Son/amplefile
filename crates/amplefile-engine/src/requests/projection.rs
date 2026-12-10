//! Request summaries given to a Chat or a caller in the request graph.
use super::{
    RequestSnapshot,
    records::{Owner, Question, RequestDetail, ResultRecord},
};
use crate::EngineResult;
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonQuestion {
    pub question_id: Option<String>,
    pub request_id: Option<String>,
    pub text: Option<String>,
    pub options: Vec<String>,
    pub asked_at: Option<String>,
    pub saved_answer: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildSummary {
    pub task_id: Option<String>,
    pub request_id: Option<String>,
    pub conversation_id: Option<String>,
    pub connected_folder_id: Option<String>,
    pub state: Option<String>,
    pub result_available: bool,
}

#[derive(Serialize)]
pub struct ChildRequests {
    pub children: Vec<ChildSummary>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DelegatedRequest {
    pub request_id: String,
    pub parent_request_id: String,
    pub state: Option<String>,
    pub owner: Option<Owner>,
    pub updated_at: Option<String>,
    pub task_id: Option<String>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum RequestAccess {
    Full(Box<RequestDetail>),
    Delegated {
        record: Box<DelegatedRequest>,
        questions: Vec<Question>,
        results: Vec<ResultRecord>,
    },
}

pub(crate) struct RequestAccessSnapshot {
    pub(super) snapshot: RequestSnapshot,
    pub(super) delegated: Option<DelegatedRequest>,
}

impl RequestAccessSnapshot {
    pub(crate) fn load(self) -> EngineResult<RequestAccess> {
        let detail = self.snapshot.load()?;
        Ok(match self.delegated {
            None => RequestAccess::Full(Box::new(detail)),
            Some(record) => RequestAccess::Delegated {
                record: Box::new(record),
                questions: detail
                    .questions
                    .into_iter()
                    .filter(|question| question.respondent.as_deref() == Some("parent"))
                    .collect(),
                results: detail.results,
            },
        })
    }
}
