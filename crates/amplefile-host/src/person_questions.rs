//! Window projection for the visible Chat. Shell callers use the shared request reads.
use crate::{HostClient, wire::Command};
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonQuestion {
    pub question_id: String,
    pub request_id: String,
    pub text: String,
    pub options: Vec<String>,
    pub asked_at: String,
    #[serde(default)]
    pub saved_answer: Option<String>,
}
impl HostClient {
    pub fn person_questions(
        &self,
        folder: Option<&str>,
        chat: &str,
    ) -> io::Result<Vec<PersonQuestion>> {
        self.call(Command::PersonQuestions {
            folder: folder.map(str::to_owned),
            chat: chat.to_owned(),
        })
    }
}
