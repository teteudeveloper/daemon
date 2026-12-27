use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Allowed,
    Confirmed,
    Cancelled,
    Expired,
    Forbidden,
    Verified,
    Unverified,
    Failed,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Confirmed => "confirmed",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
            Self::Forbidden => "forbidden",
            Self::Verified => "verified",
            Self::Unverified => "unverified",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AuditEntry<'a> {
    pub action: Option<u64>,
    pub tool: &'a str,
    pub args: &'a Value,
    pub stage: Stage,
    pub detail: Option<&'a str>,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct AuditError(pub String);

pub trait AuditTrail: Send + Sync {
    fn record(&self, entry: &AuditEntry<'_>) -> Result<(), AuditError>;
}
