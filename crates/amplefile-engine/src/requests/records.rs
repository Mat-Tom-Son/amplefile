//! The request journal is shared with the Electron release. Missing fields,
//! explicit nulls and fields written by newer readers survive compaction.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::{collections::BTreeMap, ops::Deref};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Field<T> {
    #[default]
    Missing,
    Null,
    Present(T),
}

impl<T> Field<T> {
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing)
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    pub fn as_ref(&self) -> Option<&T> {
        match self {
            Self::Present(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_mut(&mut self) -> Option<&mut T> {
        match self {
            Self::Present(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_deref(&self) -> Option<&T::Target>
    where
        T: Deref,
    {
        self.as_ref().map(Deref::deref)
    }
}

impl<T: Default> Field<T> {
    pub fn get_or_insert_default(&mut self) -> &mut T {
        if !matches!(self, Self::Present(_)) {
            *self = Self::Present(T::default());
        }
        match self {
            Self::Present(value) => value,
            _ => unreachable!(),
        }
    }
}

impl<T> Field<Vec<T>> {
    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.as_deref().unwrap_or_default().iter()
    }
}

impl<T> From<T> for Field<T> {
    fn from(value: T) -> Self {
        Self::Present(value)
    }
}

impl<T> From<Option<T>> for Field<T> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Null, Self::Present)
    }
}

impl<T: Serialize> Serialize for Field<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_ref().serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Field<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<T>::deserialize(deserializer).map(Self::from)
    }
}

// Keep release-owned fields that the Engine never reads in the codec. Only
// declared fields participate in the request lifecycle.
macro_rules! record {
    ($name:ident { $($field:ident: $ty:ty),* $(,)? }) => {
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub(crate) struct $name {
            $(
                #[serde(skip_serializing_if = "Field::is_missing")]
                pub $field: Field<$ty>,
            )*
            #[serde(flatten)]
            pub extra: BTreeMap<String, Value>,
        }
    };
}

record!(RequestRecord {
    actions: Vec<Action>,
    assignment: String,
    attachments: Vec<AttachmentReference>,
    checklist: Checklist,
    child_request_ids: Vec<String>,
    content: String,
    continuation_count: u64,
    continuation_state: String,
    continued_from_task_id: String,
    created_at: String,
    deadline: String,
    delivered_child_task_ids: Vec<String>,
    delivered_job_ids: Vec<String>,
    depth: u64,
    engine_child: EngineChild,
    jobs: Vec<Job>,
    kind: String,
    limit_hit: LimitHit,
    native_child_turns: Vec<String>,
    owner: Owner,
    parent_request_id: String,
    parent_task_id: String,
    question_ids: Vec<String>,
    reconciled_at: String,
    remote: Value,
    request_id: String,
    results: Vec<ResultReference>,
    root_id: String,
    schema: String,
    seen_question_ids: Vec<String>,
    settled_at: String,
    state: String,
    stop_requested_at: String,
    surface: String,
    turns: Vec<RequestTurn>,
    updated_at: String,
    usage: RequestUsage,
});

impl RequestRecord {
    pub fn owner(&self) -> &Owner {
        static EMPTY: Owner = Owner {
            connected_folder_id: Field::Missing,
            connected_folder_name: Field::Missing,
            conversation_id: Field::Missing,
            extra: BTreeMap::new(),
        };
        self.owner.as_ref().unwrap_or(&EMPTY)
    }

    pub fn provider_budget_hit(&self) -> bool {
        self.limit_hit.as_ref().and_then(|hit| hit.limit.as_deref()) == Some("providerBudget")
    }
}

record!(Owner {
    connected_folder_id: String,
    connected_folder_name: String,
    conversation_id: String,
});

record!(RequestTurn {
    accepted_at: String,
    conversation_id: String,
    error: String,
    message_id: String,
    role: String,
    settled_at: String,
    state: String,
    task_id: String,
});

record!(Question {
    answer: String,
    answered_at: String,
    answered_by_connected_folder_id: String,
    asynchronous: bool,
    asked_at: String,
    continuation_task_id: String,
    expires_at: String,
    options: Vec<String>,
    question_id: String,
    request_id: String,
    respondent: String,
    root_id: String,
    schema: String,
    state: String,
    task_id: String,
    text: String,
    updated_at: String,
});

record!(ResultRecord {
    envelope: ResultEnvelope,
    recorded_at: String,
    receipt_id: String,
    request_id: String,
    result_id: String,
    root_id: String,
    schema: String,
    task_id: String,
});

record!(ResultEnvelope {
    data: Value,
    files: Vec<ResultFile>,
    outcome: String,
    summary: String,
});

record!(ResultFile { path: String });

record!(ResultReference {
    file_count: usize,
    outcome: String,
    receipt_id: String,
    recorded_at: String,
    result_id: String,
    task_id: String,
});

record!(Job {
    exit_code: i64,
    job_id: String,
    name: String,
    service: bool,
    settled_at: String,
    started_at: String,
    state: String,
    task_id: String,
});

record!(Action { at: String });
record!(AttachmentReference {
    kind: String,
    name: String,
    target: String,
});
record!(EngineChild {
    status: String,
    summary: String,
});
record!(LimitHit {
    at: String,
    limit: String,
});
record!(Checklist {
    items: Vec<ChecklistItem>,
    task_id: String,
    updated_at: String,
});
record!(ChecklistItem {
    status: String,
    text: String,
});
record!(RequestUsage {
    amount_usd: serde_json::Number,
    amount_usd_complete: bool,
    input_tokens: u64,
    output_tokens: u64,
    turns: u64,
});

impl RequestUsage {
    pub fn amount_usd(&self) -> f64 {
        self.amount_usd
            .as_ref()
            .and_then(serde_json::Number::as_f64)
            .unwrap_or(0.0)
    }

    pub fn accumulate(&mut self, usage: &crate::TurnUsage) {
        self.turns = self
            .turns
            .as_ref()
            .copied()
            .unwrap_or(0)
            .saturating_add(1)
            .into();
        self.input_tokens = self
            .input_tokens
            .as_ref()
            .copied()
            .unwrap_or(0)
            .saturating_add(usage.input_tokens)
            .into();
        self.output_tokens = self
            .output_tokens
            .as_ref()
            .copied()
            .unwrap_or(0)
            .saturating_add(usage.output_tokens)
            .into();
        self.amount_usd_complete =
            (self.amount_usd_complete.as_ref() == Some(&true) && usage.amount_usd.is_some()).into();
        if let Some(amount) = usage.amount_usd {
            self.amount_usd = serde_json::Number::from_f64(self.amount_usd() + amount).into();
        }
    }
}

impl From<&str> for Field<String> {
    fn from(value: &str) -> Self {
        Self::Present(value.to_owned())
    }
}

record!(JobUpdate {
    created_at: String,
    exit_code: i64,
    job_id: String,
    name: String,
    request_id: String,
    service: bool,
    settled_at: String,
    state: String,
    task_id: String,
});

#[derive(Serialize)]
pub(super) struct RequestDetail<'a> {
    pub record: &'a RequestRecord,
    pub questions: Vec<&'a Question>,
    pub results: Vec<ResultRecord>,
}
