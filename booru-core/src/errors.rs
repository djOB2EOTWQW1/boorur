//! Diagnostics cross a trust boundary. Only closed enums, static codes and
//! numeric values belong here. Keep raw errors and saved files separate.
use std::{error::Error, io, time::Duration};

use crate::{DownloadError, OriginalError, ProviderError, ThumbnailCacheError, ThumbnailError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Search,
    Suggest,
    Profile,
    Thumbnail,
    Original,
    CacheRead,
    CacheWrite,
    SaveFile,
    SaveMetadata,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TransportKind {
    #[error("DNS resolution failed")]
    Dns,
    #[error("request timed out")]
    Timeout,
    #[error("TLS failure")]
    Tls,
    #[error("network unavailable")]
    NetworkUnavailable,
    #[error("transport failed")]
    Other,
}

impl TransportKind {
    fn code(self) -> &'static str {
        match self {
            Self::Dns => "dns",
            Self::Timeout => "timeout",
            Self::Tls => "tls",
            Self::NetworkUnavailable => "network_unavailable",
            Self::Other => "transport",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ResponseIssue {
    #[error("invalid data")]
    Invalid,
    #[error("missing required field")]
    MissingField,
    #[error("decoding failed")]
    Decode,
    #[error("unexpected HTML")]
    Html,
}

impl ResponseIssue {
    fn code(self) -> &'static str {
        match self {
            Self::Invalid => "invalid_data",
            Self::MissingField => "missing_field",
            Self::Decode => "decode",
            Self::Html => "unexpected_html",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StoreIssue {
    #[error("permission denied")]
    PermissionDenied,
    #[error("out of space")]
    NoSpace,
    #[error("SQLite failure")]
    Sqlite,
    #[error("storage failure")]
    Other,
}

#[derive(Debug, thiserror::Error)]
#[error("{issue}")]
struct StoreFailure {
    issue: StoreIssue,
    #[source]
    source: crate::DownloadStoreError,
}

impl StoreIssue {
    /// Retain the storage backend error for local recovery without rendering its details.
    pub fn with_source(
        self,
        source: impl Into<crate::DownloadStoreError>,
    ) -> crate::DownloadStoreError {
        Box::new(StoreFailure {
            issue: self,
            source: source.into(),
        })
    }

    pub fn from_io(kind: io::ErrorKind) -> Self {
        match kind {
            io::ErrorKind::PermissionDenied => Self::PermissionDenied,
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::NoSpace,
            _ => Self::Other,
        }
    }

    pub(crate) fn from_source(mut error: &(dyn Error + 'static)) -> Self {
        loop {
            if let Some(failure) = error.downcast_ref::<StoreFailure>() {
                return failure.issue;
            }
            if let Some(issue) = error.downcast_ref::<StoreIssue>() {
                return *issue;
            }
            if let Some(io) = error.downcast_ref::<io::Error>() {
                return Self::from_io(io.kind());
            }
            let Some(source) = error.source() else {
                return Self::Other;
            };
            error = source;
        }
    }

    fn code(self, fallback: &'static str) -> &'static str {
        match self {
            Self::PermissionDenied => "permission_denied",
            Self::NoSpace => "no_space",
            Self::Sqlite => "sqlite",
            Self::Other => fallback,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Diagnostic {
    pub operation: Operation,
    code: &'static str,
    pub status: Option<u16>,
    pub retry_after: Option<Duration>,
}

impl Diagnostic {
    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn source(&self) -> &'static str {
        match self.operation {
            Operation::Search | Operation::Suggest | Operation::Profile => "provider",
            Operation::Thumbnail | Operation::Original => "media",
            Operation::CacheRead | Operation::CacheWrite => "cache",
            Operation::SaveFile => "file",
            Operation::SaveMetadata => "metadata",
        }
    }

    fn new(operation: Operation, code: &'static str) -> Self {
        Self {
            operation,
            code,
            status: None,
            retry_after: None,
        }
    }

    fn http(operation: Operation, status: u16, retry_after: Option<Duration>) -> Self {
        let code = match status {
            401 | 403 => "access_denied",
            429 => "rate_limited",
            500..=599 => "server",
            _ => "http",
        };
        Self {
            operation,
            code,
            status: Some(status),
            retry_after,
        }
    }
}

impl ProviderError {
    pub fn diagnostic(&self, operation: Operation) -> Diagnostic {
        let code = match self {
            Self::RequestFailed(_) => "unknown",
            Self::UnsupportedOperation { .. } => "unsupported",
            Self::LimitExceeded { .. } => "limit_exceeded",
            Self::RateLimited { retry_after } => {
                return Diagnostic::http(operation, 429, *retry_after);
            }
            Self::Http {
                status,
                retry_after,
            } => return Diagnostic::http(operation, *status, *retry_after),
            Self::AccessDenied { status } => {
                return Diagnostic {
                    status: *status,
                    ..Diagnostic::new(operation, "access_denied")
                };
            }
            Self::Transport(kind) => kind.code(),
            Self::InvalidResponse(issue) => issue.code(),
        };
        Diagnostic::new(operation, code)
    }
}

impl ThumbnailError {
    pub fn diagnostic(&self) -> Diagnostic {
        let op = Operation::Thumbnail;
        let code = match self {
            Self::Transport(kind) => kind.code(),
            Self::HttpStatus(status) => return Diagnostic::http(op, *status, None),
            Self::RetryAfter {
                status,
                retry_after,
            } => return Diagnostic::http(op, *status, Some(*retry_after)),
            Self::InvalidResponse(issue) => issue.code(),
            Self::InvalidUrl => "invalid_url",
            Self::Empty => "empty",
            Self::TooLarge => "too_large",
        };
        Diagnostic::new(op, code)
    }
}

impl ThumbnailCacheError {
    pub fn diagnostic(&self) -> Diagnostic {
        match self {
            Self::Read(issue) => Diagnostic::new(Operation::CacheRead, issue.code("read")),
            Self::Write(issue) => Diagnostic::new(Operation::CacheWrite, issue.code("write")),
        }
    }
}

impl OriginalError {
    pub fn diagnostic(&self) -> Diagnostic {
        let op = Operation::Original;
        let code = match self {
            Self::Transport(kind) => kind.code(),
            Self::HttpStatus(status) => return Diagnostic::http(op, *status, None),
            Self::RetryAfter {
                status,
                retry_after,
            } => return Diagnostic::http(op, *status, Some(*retry_after)),
            Self::InvalidResponse(issue) => issue.code(),
            Self::InvalidUrl => "invalid_url",
            Self::Request => "unknown",
            Self::Empty => "empty",
        };
        Diagnostic::new(op, code)
    }
}

impl DownloadError {
    pub fn diagnostic(&self) -> Diagnostic {
        match self {
            Self::Original(e) => e.diagnostic(),
            Self::File(e) => Diagnostic::new(
                Operation::SaveFile,
                StoreIssue::from_source(e.as_ref()).code("write"),
            ),
            Self::Metadata { source, .. } => Diagnostic::new(
                Operation::SaveMetadata,
                StoreIssue::from_source(source.as_ref()).code("write"),
            ),
            Self::Unavailable(_) => Diagnostic::new(Operation::Original, "missing_original_url"),
            Self::Plan(reason) => {
                let (operation, code) = match reason {
                    crate::DownloadPlanError::MissingOriginal => {
                        (Operation::Original, "missing_original_url")
                    }
                    crate::DownloadPlanError::MissingSampleAndOriginal => {
                        (Operation::Original, "missing_sample_and_original")
                    }
                    crate::DownloadPlanError::InvalidTemplate => {
                        (Operation::SaveFile, "invalid_download_template")
                    }
                    crate::DownloadPlanError::DirectoryRequired => {
                        (Operation::SaveFile, "download_directory_required")
                    }
                    crate::DownloadPlanError::LocalDateUnavailable => {
                        (Operation::SaveFile, "local_download_date_unavailable")
                    }
                    crate::DownloadPlanError::UnsupportedDestination => {
                        (Operation::SaveFile, "unsupported_download_destination")
                    }
                };
                Diagnostic::new(operation, code)
            }
            Self::Cancelled => Diagnostic::new(Operation::Original, "cancelled"),
        }
    }
}
