use std::{fmt, io};

#[derive(Debug)]
pub(crate) enum RequestError {
    Missing,
    DamagedField(&'static str),
    ProviderBudget(Option<f64>),
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("The requested work was not found."),
            Self::DamagedField(key) => write!(f, "Damaged request field {key}."),
            Self::ProviderBudget(Some(cap)) => write!(
                f,
                "This request exceeded its ${cap} provider budget in Settings → Automations → Limits."
            ),
            Self::ProviderBudget(None) => f.write_str(
                "This request exceeded its recorded provider budget in Settings → Automations → Limits."
            ),
        }
    }
}

impl std::error::Error for RequestError {}

impl From<RequestError> for io::Error {
    fn from(error: RequestError) -> Self {
        let kind = match error {
            RequestError::Missing => io::ErrorKind::NotFound,
            RequestError::DamagedField(_) => io::ErrorKind::InvalidData,
            RequestError::ProviderBudget(_) => io::ErrorKind::InvalidInput,
        };
        Self::new(kind, error)
    }
}
