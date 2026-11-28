//! Shared error type.

/// Errors that cross crate boundaries.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, serde::Serialize, serde::Deserialize)]
pub enum Error {
    /// A request was malformed or broke a rule.
    #[error("invalid input: {0}")]
    Invalid(String),
    /// The caller may not do this.
    #[error("not permitted: {0}")]
    Forbidden(String),
    /// Something was not found.
    #[error("not found: {0}")]
    NotFound(String),
    /// A budget, rate limit or kill switch refused the call.
    #[error("limit reached: {0}")]
    Limit(String),
    /// Unexpected internal failure.
    #[error("internal: {0}")]
    Internal(String),
}

/// Result alias using [`Error`].
pub type Result<T> = std::result::Result<T, Error>;
