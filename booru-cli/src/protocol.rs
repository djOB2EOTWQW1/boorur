use std::num::NonZeroU32;

use booru_core::{
    DownloadError, DownloadJob, DownloadState, PostId, ProviderError, Rating, RatingSelection,
    SavedFile, ThumbnailCard, ThumbnailState,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(tag = "command", deny_unknown_fields)]
pub enum Command {
    #[serde(rename = "site.open")]
    Open { site: String },
    #[serde(rename = "ratings.get")]
    Ratings {},
    #[serde(rename = "ratings.set")]
    SetRatings { ratings: Ratings },
    #[serde(rename = "tags.suggest")]
    Suggest {
        prefix: String,
        limit: Option<NonZeroU32>,
    },
    #[serde(rename = "posts.search")]
    Search {
        tags: Vec<String>,
        page: NonZeroU32,
        size: NonZeroU32,
    },
    #[serde(rename = "thumbnails.visible")]
    Visible { selections: Vec<u64> },
    #[serde(rename = "download.one")]
    Download { selection: u64 },
    #[serde(rename = "queue.add")]
    Add { selection: u64 },
    #[serde(rename = "queue.status")]
    Status {},
    #[serde(rename = "queue.cancel")]
    Cancel { job_id: u64 },
    #[serde(rename = "queue.retry")]
    Retry { job_id: u64 },
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DefaultMode {
    Default,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Ratings {
    Default(DefaultMode),
    Explicit(Vec<String>),
}

const RATINGS: [(Rating, &str); 5] = [
    (Rating::Safe, "safe"),
    (Rating::General, "general"),
    (Rating::Sensitive, "sensitive"),
    (Rating::Questionable, "questionable"),
    (Rating::Explicit, "explicit"),
];

pub fn rating_name(rating: Rating) -> &'static str {
    RATINGS.iter().find(|(r, _)| *r == rating).unwrap().1
}

impl Ratings {
    pub fn selection(self) -> Result<RatingSelection, Error> {
        match self {
            Self::Default(_) => Ok(RatingSelection::Default),
            Self::Explicit(names) => names
                .into_iter()
                .map(|name| {
                    RATINGS
                        .iter()
                        .find(|(_, n)| *n == name)
                        .map(|(r, _)| *r)
                        .ok_or_else(|| {
                            Error::new("invalid_arguments", format!("unknown rating {name}"))
                        })
                })
                .collect::<Result<_, _>>()
                .map(RatingSelection::Explicit),
        }
    }
}

pub fn ratings(selection: &RatingSelection) -> Value {
    match selection {
        RatingSelection::Default => json!({"ratings":"default"}),
        RatingSelection::Explicit(set) => {
            json!({"ratings":set.iter().copied().map(rating_name).collect::<Vec<_>>()})
        }
    }
}

#[derive(Serialize, Debug)]
pub struct Error {
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    saved_file: Option<Value>,
}

impl Error {
    pub fn new(code: &'static str, message: impl ToString) -> Self {
        Self {
            code,
            message: message.to_string(),
            saved_file: None,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<ProviderError> for Error {
    fn from(error: ProviderError) -> Self {
        let code = match error {
            ProviderError::LimitExceeded { .. } => "limit_exceeded",
            ProviderError::RateLimited { .. } => "rate_limited",
            ProviderError::AccessDenied { .. } => "access_denied",
            ProviderError::Transport(_) => "transport",
            _ => "provider_error",
        };
        Self::new(code, error)
    }
}

fn saved_file(file: &SavedFile) -> Value {
    json!({"path":file.path,"bytes_written":file.bytes_written})
}

pub fn download_error(error: &DownloadError) -> Error {
    let code = match error {
        DownloadError::Unavailable(_) => "missing_original_url",
        DownloadError::Metadata { .. } => "metadata_failed",
        DownloadError::File(_) => "file_failed",
        DownloadError::Original(_) => "original_failed",
        DownloadError::Cancelled => "cancelled",
        _ => "download_failed",
    };
    let mut result = Error::new(code, error);
    if let DownloadError::Metadata { file, .. } = error {
        result.saved_file = Some(saved_file(file));
    }
    result
}

pub fn post_id(id: &PostId) -> Value {
    json!({"site":id.site.as_str(),"number":id.number})
}

pub fn downloaded(id: &PostId, file: &SavedFile) -> Value {
    json!({"post":post_id(id),"file":saved_file(file)})
}

pub fn job(job_id: u64, job: &DownloadJob) -> Value {
    let state = match job.state {
        DownloadState::Queued => "queued",
        DownloadState::Running => "running",
        DownloadState::Cancelling => "cancelling",
        DownloadState::WaitingRetry { .. } => "waiting_retry",
        DownloadState::Cancelled => "cancelled",
        DownloadState::Failed(_) => "failed",
        DownloadState::Succeeded => "succeeded",
    };
    let mut value = json!({"job_id":job_id,"post":post_id(&job.post),"state":state,
        "attempt":job.attempt,"bytes_written":job.bytes_written,"total_bytes":job.total_bytes,
        "saved_file":job.saved_file.as_ref().map(saved_file)});
    match &job.state {
        DownloadState::Failed(error) => value["error"] = json!(download_error(error)),
        DownloadState::WaitingRetry { delay } => {
            value["retry_after_ms"] = json!(delay.as_millis() as u64)
        }
        _ => {}
    }
    value
}

pub fn card(card: &ThumbnailCard) -> Value {
    let (state, size) = match &card.state {
        ThumbnailState::Queued => ("queued", None),
        ThumbnailState::Loading => ("loading", None),
        ThumbnailState::MissingPreview => ("missing_preview", None),
        ThumbnailState::Ready(bytes) => ("ready", Some(bytes.len())),
        ThumbnailState::Failed(_) => ("failed", None),
    };
    let mut value = json!({"post":post_id(&card.post),"state":state,"size":size,
        "cache_errors":card.cache_errors.iter().map(ToString::to_string).collect::<Vec<_>>()});
    if let ThumbnailState::Failed(error) = &card.state {
        value["error"] = json!(Error::new("thumbnail_failed", error));
    }
    value
}

/// Retain a usable correlation ID even when decoding the rest of the command fails.
pub fn decode(line: &[u8]) -> (Value, Result<Command, Error>) {
    let mut value: Value = match serde_json::from_slice(line) {
        Ok(value) => value,
        Err(e) => return (Value::Null, Err(Error::new("invalid_json", e))),
    };
    let Some(fields) = value.as_object_mut() else {
        return (
            Value::Null,
            Err(Error::new("invalid_request", "expected a JSON object")),
        );
    };
    let Some(id) = fields
        .remove("id")
        .filter(|id| id.is_string() || id.is_u64())
    else {
        return (
            Value::Null,
            Err(Error::new(
                "invalid_request",
                "expected a string or unsigned integer id",
            )),
        );
    };
    if let Some(version) = fields.remove("version")
        && version.as_u64() != Some(u64::from(VERSION))
    {
        return (
            id,
            Err(Error::new(
                "unsupported_version",
                "expected protocol version 1",
            )),
        );
    }
    let command = serde_json::from_value(value).map_err(|e| Error::new("invalid_arguments", e));
    (id, command)
}
