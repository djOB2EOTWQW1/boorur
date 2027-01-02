//! Wire values contain no provider URLs. Decimal strings preserve u64 values in JS.
use super::session::preferences::{PreferenceEdit, Preferences};
use crate::diagnostics::{Entry as Detail, record};
use booru_core::{
    AutocompleteState, DownloadError, DownloadJob, DownloadState, PostId, ProviderError, Rating,
    RatingSelection, RetryError, SavedFile, SkipReason, SkippedPost, visibility::VisiblePost,
};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaTarget {
    pub id: String,
    pub binding: String,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    PanelPreviewDecoded {
        uri: String,
        success: bool,
    },
    RetryThumbnail {
        selection: String,
    },
    Service {
        action: super::session::storage::Action,
    },
    CopyPost {
        selection: String,
        field: super::clipboard::Field,
    },
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Viewer {
        selection: String,
        #[serde(default)]
        original: bool,
        detached: bool,
        menu: super::media::Menu,
    },
    CloseViewer,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    PlaybackOpen {
        selection: String,
        original: bool,
        bounds: super::media::Bounds,
        menu: super::media::Menu,
    },
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    PlaybackBounds {
        selection: String,
        revision: u32,
        bounds: super::media::Bounds,
    },
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    PlaybackClose {
        selection: String,
        revision: u32,
    },
    LocalMediaRemove {
        entries: Vec<MediaTarget>,
        delete_files: bool,
    },
    LocalMediaList {
        query: String,
        before: Option<String>,
    },
    LocalMediaPreview {
        id: String,
        binding: String,
    },
    LocalMediaRelease {
        key: String,
    },
    LocalMediaView {
        id: Option<String>,
    },
    LocalMediaOpen {
        id: String,
    },
    LocalMediaScan,
    LocalMediaDiscard {
        key: String,
    },
    LocalMediaImport {
        keys: Vec<String>,
    },
    LocalMediaRelink {
        id: String,
        key: Option<String>,
    },
    LocalMediaAddDownload {
        job_id: String,
    },
    BookmarkPrepare {
        selection: String,
    },
    BookmarkSave {
        selection: String,
        revision: String,
        folders: Vec<String>,
        drafts: Vec<String>,
    },
    BookmarkList {
        view: String,
        query: String,
        recent: bool,
        offset: usize,
    },
    BookmarkKeys {
        revision: String,
        view: String,
        query: String,
    },
    BookmarkRemove {
        revision: String,
        view: String,
        query: String,
        keys: Vec<String>,
        from_folder: bool,
    },
    BookmarkArt {
        selection: String,
    },
    BookmarkInspect {
        revision: String,
        key: Option<String>,
    },
    BookmarkVisible {
        revision: String,
        keys: Vec<String>,
    },
    BookmarkRelease,
    BookmarkEdit {
        revision: String,
        edit: super::session::bookmarks::Edit,
    },
    BookmarkImport {
        revision: String,
    },
    BookmarkExport {
        revision: String,
    },
    Rules,
    RuleTarget,
    EditRules {
        revision: String,
        edit: super::session::rules::Edit,
    },
    TransferStyle {
        theme: bool,
        document: Option<String>,
    },
    ImportRules,
    ExportRules {
        scope: String,
        revision: String,
    },
    Reveal {
        token: String,
        shown: bool,
    },
    Why {
        selection: String,
    },
    LocateRule {
        selection: String,
        id: String,
    },
    Preferences,
    EditPreferences {
        revision: String,
        edit: PreferenceEdit,
    },
    PickPreferenceFolder,
    ClearHistory,
    SearchChoices {
        context: String,
    },
    FavoriteTag {
        selection: String,
        tag: String,
    },
    OpenSettings,
    CloseSettings,
    SwitchSite {
        site: String,
    },
    GrantView {
        selection: String,
    },
    View,
    Resume,
    StartupTabs,
    DuplicateTab {
        tab: Option<String>,
    },
    ReopenTab,
    Sweep,
    DraftTab {
        site: String,
        tags: Vec<String>,
    },
    Reorder {
        keys: Vec<String>,
    },
    Remember {
        anchor: Option<String>,
        offset: i64,
        width: u32,
        #[serde(default)]
        display: DisplayOptions,
    },
    NewTab {},
    Activate {
        tab: String,
    },
    Unload {
        tab: String,
    },
    DropTab {
        tab: String,
    },
    Policy {
        site: String,
    },
    ChangePolicy {
        site: String,
        revision: String,
        ratings: Ratings,
    },
    ChooseSite {
        site: String,
    },
    Open {
        site: String,
    },
    SaveGelbooru {
        user_id: String,
        api_key: String,
    },
    Close,
    Ratings,
    SetRatings {
        ratings: Ratings,
    },
    Suggest {
        revision: u32,
        prefix: String,
        limit: Option<NonZeroU32>,
    },
    Search {
        context: String,
        revision: u32,
        tags: Vec<String>,
        #[serde(default)]
        record_history: bool,
        page: NonZeroU32,
        size: NonZeroU32,
    },
    LoadMore {
        context: String,
        revision: u32,
        after: u32,
    },
    Visible {
        #[serde(default)]
        retain_hidden: bool,
        revision: u32,
        selections: Vec<String>,
        focus: Option<String>,
    },
    DownloadPreview {
        selection: String,
    },
    Enqueue {
        selection: String,
    },
    EnqueueBatch {
        token: String,
        selections: Vec<String>,
        choose_folder: bool,
    },
    OpenSaved {
        job_id: String,
    },
    OpenPost {
        selection: String,
    },
    SaveAs {
        selection: String,
        permanent: bool,
    },
    TemplatePreview {
        folders: Vec<String>,
        filename: String,
    },
    CancelAndQuit,
    KeepRunning,
    Jobs,
    Cancel {
        job_id: String,
    },
    Retry {
        job_id: String,
    },
    Disconnect,
}

#[derive(Debug, Serialize)]
pub struct Entry {
    pub key: String,
    pub site: Option<String>,
    pub tags: Vec<String>,
    pub pending: bool,
    pub unloaded: bool,
}
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Reply {
    Service(serde_json::Value),
    Library(serde_json::Value),
    Rules(Box<super::session::rules::Document>),
    Target {
        id: Option<String>,
    },
    Syntax {
        line: usize,
        column: usize,
        reason: &'static str,
    },
    Checked {
        checked: bool,
    },
    Reasons {
        reasons: Vec<super::session::rules::Row>,
    },
    Imported {
        text: Option<String>,
    },
    Entries {
        entries: Vec<Entry>,
    },
    Closed {
        truncated: bool,
    },
    Swept {
        tab: Option<String>,
    },
    Preferences {
        preferences: Preferences,
    },
    PreferenceFolder {
        choice: Option<FolderChoice>,
    },
    View {
        post: Id,
        grant: String,
    },
    Policy {
        ratings: Ratings,
        revision: String,
    },
    Choices {
        favorites: Vec<String>,
        recent: Vec<Vec<String>>,
    },
    Resumed {
        display: DisplayOptions,
        hidden_selection: bool,
        hidden: usize,
        shown: bool,
        token: String,
        selection_scope: String,
        entries: Vec<Entry>,
        anchor: Option<String>,
        offset: i64,
        width: Option<u32>,
        selected: Option<String>,
        opened: bool,
        tab: String,
        tabs: Vec<String>,
        context: String,
        ratings: Ratings,
        posts: Vec<Post>,
        after: Option<u32>,
        revision: u32,
    },
    PreviewPath {
        path: String,
        quality: &'static str,
    },
    Context {
        context: String,
        ratings: Ratings,
    },
    Page {
        hidden: usize,
        shown: bool,
        token: String,
        selection_scope: String,
        posts: Vec<Post>,
        skipped: Vec<Skipped>,
        has_next: bool,
    },
    Job {
        job_id: String,
    },
    Batch {
        added: usize,
        active: usize,
        unavailable: Vec<String>,
    },
    Cancel {
        status: &'static str,
    },
    Jobs {
        jobs: Vec<Job>,
    },
    Done,
}

#[derive(Debug, Serialize)]
pub struct FolderChoice {
    pub token: String,
    pub path: String,
}

#[derive(Serialize, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    #[cfg(target_os = "linux")]
    ViewerAction {
        revision: u32,
        selection: String,
        action: String,
        detached: bool,
    },
    Filtered {
        context: String,
    },
    RuleCounts,
    LocateRule,
    SaveFailed,
    Preferences {
        preferences: Preferences,
    },
    SwitchSite {
        site: String,
    },
    AccountSaved,
    Revoked {
        grant: String,
    },
    Disconnected,
    Invalidated {
        context: String,
        ratings: Ratings,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        refresh: bool,
    },
    Sample {
        context: String,
        revision: u32,
        selection: String,
        uri: Option<String>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pending: bool,
    },
    ConfirmQuit,
    Suggestions {
        context: String,
        revision: u32,
        state: Suggestions,
    },
    Thumbnails {
        context: String,
        revision: u32,
        cards: Vec<Card>,
    },
    Queue {
        jobs: Vec<Job>,
    },
}

#[derive(Debug, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Error {
    InvalidArguments,
    CommandUnavailable {
        reason: super::capabilities::Availability,
    },
    Unavailable,
    UnknownSite,
    CredentialsRequired,
    CredentialStore,
    InvalidCredentials,
    SiteRequired,
    Stale,
    UnknownSelection,
    UnknownJob,
    InvalidJobState,
    PostActive,
    LimitExceeded {
        maximum: u32,
    },
    RateLimited {
        details: Box<Detail>,
        retry_after_ms: Option<u64>,
    },
    AccessDenied,
    Transport {
        details: Box<Detail>,
    },
    ProviderFailed {
        details: Box<Detail>,
    },
    MissingOriginalUrl,
    OriginalFailed {
        details: Box<Detail>,
    },
    FileFailed,
    CleanupFailed,
    WriteFailed {
        details: Box<Detail>,
    },
    InvalidFolder,
    DirectoryRequired,
    InvalidTemplate,
    OpenFailed,
    ClipboardBusy,
    ClipboardEmpty,
    ClipboardFailed,
    FileChanged,
    MetadataFailed {
        details: Box<Detail>,
        saved_file: File,
    },
    Cancelled,
    DownloadFailed,
    ThumbnailFailed {
        details: Box<Detail>,
    },
    UnsupportedImage,
    PreviewCapacity,
}
pub type Result<T> = std::result::Result<T, Error>;

impl From<ProviderError> for Error {
    fn from(error: ProviderError) -> Self {
        Self::provider(error, booru_core::Operation::Search)
    }
}
impl Error {
    fn provider(error: ProviderError, op: booru_core::Operation) -> Self {
        let details = Box::new(record(error.diagnostic(op)));
        match error {
            ProviderError::LimitExceeded { maximum, .. } => Self::LimitExceeded {
                maximum: maximum.get(),
            },
            ProviderError::RateLimited { retry_after } => Self::RateLimited {
                details,
                retry_after_ms: retry_after
                    .map(|d| d.as_millis().min(9_007_199_254_740_991) as u64),
            },
            ProviderError::AccessDenied { .. } => Self::AccessDenied,
            ProviderError::Transport(_) => Self::Transport { details },
            _ => Self::ProviderFailed { details },
        }
    }
}

impl From<&DownloadError> for Error {
    fn from(error: &DownloadError) -> Self {
        Self::download(error, None)
    }
}
impl Error {
    fn download(error: &DownloadError, at: Option<std::time::SystemTime>) -> Self {
        let details = Box::new(crate::diagnostics::describe(error.diagnostic(), at));
        match error {
            DownloadError::Unavailable(_) => Self::MissingOriginalUrl,
            DownloadError::Metadata { file, .. } => Self::MetadataFailed {
                details,
                saved_file: file.into(),
            },
            DownloadError::Plan(e) => (*e).into(),
            DownloadError::File(_) => Self::WriteFailed { details },
            DownloadError::Original(_) => Self::OriginalFailed { details },
            DownloadError::Cancelled => Self::Cancelled,
            _ => Self::DownloadFailed,
        }
    }
}

impl From<RetryError> for Error {
    fn from(error: RetryError) -> Self {
        match error {
            RetryError::InvalidState => Self::InvalidJobState,
            RetryError::PostActive(_) => Self::PostActive,
            RetryError::UnknownJob => Self::UnknownJob,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Ratings {
    Default(DefaultMode),
    Explicit(Vec<String>),
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DefaultMode {
    Default,
}

const RATINGS: [(Rating, &str); 5] = [
    (Rating::Safe, "safe"),
    (Rating::General, "general"),
    (Rating::Sensitive, "sensitive"),
    (Rating::Questionable, "questionable"),
    (Rating::Explicit, "explicit"),
];
pub(super) fn name(r: Rating) -> &'static str {
    RATINGS.iter().find(|(value, _)| *value == r).unwrap().1
}
impl From<&RatingSelection> for Ratings {
    fn from(value: &RatingSelection) -> Self {
        match value {
            RatingSelection::Default => Self::Default(DefaultMode::Default),
            RatingSelection::Explicit(set) => {
                Self::Explicit(set.iter().map(|r| name(*r).to_owned()).collect())
            }
        }
    }
}
impl TryFrom<Ratings> for RatingSelection {
    type Error = Error;
    fn try_from(value: Ratings) -> Result<Self> {
        match value {
            Ratings::Default(_) => Ok(Self::Default),
            Ratings::Explicit(names) => names
                .into_iter()
                .map(|n| {
                    RATINGS
                        .iter()
                        .find(|(_, s)| *s == n)
                        .map(|(r, _)| *r)
                        .ok_or(Error::InvalidArguments)
                })
                .collect::<Result<_>>()
                .map(Self::Explicit),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Id {
    site: String,
    number: String,
}
impl From<&PostId> for Id {
    fn from(id: &PostId) -> Self {
        Self {
            site: id.site.to_string(),
            number: id.number.to_string(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Post {
    pub selection: String,
    pub returned: bool,
    post: Id,
    tags: Vec<TagInfo>,
    media: Media,
    playback_kind: Option<&'static str>,
    rating: &'static str,
    has_preview: bool,
    has_original: bool,
    has_sample: bool,
}
impl Post {
    pub fn new(selection: String, selected: &VisiblePost) -> Self {
        let p = selected.post();
        Self {
            selection,
            returned: false,
            post: (&p.id).into(),
            tags: tags(p),
            media: (&p.media).into(),
            playback_kind: match booru_api::playback::kind(p) {
                Some(booru_core::MediaKind::Video) => Some("video"),
                Some(booru_core::MediaKind::Animation) => Some("animation"),
                _ => None,
            },
            rating: name(p.rating),
            has_preview: p.preview_url().is_some(),
            has_sample: p.sample_url().is_some(),
            has_original: p.download_url().is_ok(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Skipped {
    number: Option<String>,
    reason: &'static str,
    rating_code: String,
}
impl From<SkippedPost> for Skipped {
    fn from(value: SkippedPost) -> Self {
        let SkipReason::UnknownRating { code } = value.reason;
        Self {
            number: value.id.map(|v| v.to_string()),
            reason: "unknown_rating",
            rating_code: code,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Suggestion {
    category: Option<&'static str>,
    name: String,
    post_count: Option<String>,
}
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Suggestions {
    Pending,
    Ready { items: Vec<Suggestion> },
    Failed { error: Error },
}
impl From<AutocompleteState> for Suggestions {
    fn from(value: AutocompleteState) -> Self {
        match value {
            AutocompleteState::Pending => Self::Pending,
            AutocompleteState::Ready(Err(e)) => Self::Failed {
                error: Error::provider(e, booru_core::Operation::Suggest),
            },
            AutocompleteState::Ready(Ok(items)) => Self::Ready {
                items: items
                    .into_iter()
                    .map(|s| Suggestion {
                        category: category(s.category.as_ref()),
                        name: s.name.as_str().into(),
                        post_count: s.post_count.map(|v| v.to_string()),
                    })
                    .collect(),
            },
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Card {
    pub selection: String,
    pub post: Id,
    pub state: CardState,
    pub cache_errors: Vec<&'static str>,
}
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CardState {
    Queued,
    Loading,
    MissingPreview,
    Ready { uri: String },
    Failed { error: Error },
}

#[derive(Debug, Serialize)]
pub struct File {
    path: String,
    bytes_written: String,
}
impl From<&SavedFile> for File {
    fn from(f: &SavedFile) -> Self {
        Self {
            path: f.path.to_string_lossy().into_owned(),
            bytes_written: f.bytes_written.to_string(),
        }
    }
}
#[derive(Debug, Serialize)]
pub struct Job {
    job_id: String,
    post: Id,
    state: State,
    quality: &'static str,
    attempt: u8,
    bytes_written: String,
    total_bytes: Option<String>,
    saved_file: Option<File>,
    can_add_to_library: bool,
}
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum State {
    Queued,
    Running,
    Cancelling,
    WaitingRetry {
        retry_after_ms: u64,
    },
    Cancelled,
    Failed {
        error: Error,
        diagnostic: FailureDetails,
    },
    Succeeded,
}

#[derive(Debug, Serialize)]
struct FailureDetails {
    source: &'static str,
    code: &'static str,
    http: Option<u16>,
    time: Option<u64>,
    retry_after_ms: Option<u64>,
}

pub fn jobs(snapshot: &[DownloadJob]) -> Vec<Job> {
    // The facade retains jobs in insertion order, including terminal states.
    snapshot
        .iter()
        .enumerate()
        .map(|(index, j)| Job {
            job_id: (index + 1).to_string(),
            post: (&j.post).into(),
            quality: quality(j.quality),
            attempt: j.attempt,
            bytes_written: j.bytes_written.to_string(),
            total_bytes: j.total_bytes.map(|n| n.to_string()),
            saved_file: j.saved_file.as_ref().map(Into::into),
            can_add_to_library: j.can_add_to_library,
            state: match &j.state {
                DownloadState::Queued => State::Queued,
                DownloadState::Running => State::Running,
                DownloadState::Cancelling => State::Cancelling,
                DownloadState::WaitingRetry { delay } => State::WaitingRetry {
                    retry_after_ms: delay.as_millis() as u64,
                },
                DownloadState::Cancelled => State::Cancelled,
                DownloadState::Failed(e) => {
                    let info = e.diagnostic();
                    State::Failed {
                        error: Error::download(e, j.failed_at),
                        diagnostic: FailureDetails {
                            source: info.source(),
                            code: info.code(),
                            http: info.status,
                            time: j
                                .failed_at
                                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_secs()),
                            retry_after_ms: info
                                .retry_after
                                .and_then(|delay| delay.as_millis().try_into().ok()),
                        },
                    }
                }
                DownloadState::Succeeded => State::Succeeded,
            },
        })
        .collect()
}

impl From<booru_storage::CredentialError> for Error {
    fn from(error: booru_storage::CredentialError) -> Self {
        use booru_storage::CredentialError;
        match error {
            CredentialError::Missing => Self::CredentialsRequired,
            CredentialError::Invalid => Self::InvalidCredentials,
            CredentialError::Unavailable => Self::CredentialStore,
        }
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct DisplayOptions {
    pub layout: u8,
    pub card_size: Option<u32>,
    pub image_height: Option<u32>,
    pub pinned: bool,
    pub wrap_tags: bool,
    pub image_collapsed: bool,
    pub info_collapsed: bool,
}

impl From<&booru_core::TabView> for DisplayOptions {
    fn from(v: &booru_core::TabView) -> Self {
        Self {
            layout: v.layout.min(2),
            card_size: v.card_size.map(|n| n.clamp(60, 200)),
            image_height: v.image_height,
            pinned: v.pinned,
            wrap_tags: v.wrap_tags,
            image_collapsed: v.image_collapsed,
            info_collapsed: v.info_collapsed,
        }
    }
}

#[derive(Debug, Serialize)]
pub(super) struct TagInfo {
    name: String,
    category: Option<&'static str>,
}
pub(super) fn tags(post: &booru_core::Post) -> Vec<TagInfo> {
    post.tags
        .iter()
        .map(|t| TagInfo {
            name: t.as_str().to_owned(),
            category: category(t.category.as_ref()),
        })
        .collect()
}
fn category(c: Option<&booru_core::TagCategory>) -> Option<&'static str> {
    use booru_core::TagCategory::*;
    Some(match c? {
        Artist => "artist",
        Character => "character",
        Copyright => "copyright",
        General => "general",
        Meta => "meta",
        Other(_) => "other",
    })
}

#[derive(Debug, Serialize)]
struct Media {
    width: Option<u32>,
    height: Option<u32>,
    size: Option<String>,
    format: Option<String>,
    kind: Option<&'static str>,
}
impl From<&booru_core::MediaMetadata> for Media {
    fn from(m: &booru_core::MediaMetadata) -> Self {
        use booru_core::{MediaFormat::*, MediaKind::*};
        Self {
            width: m.width,
            height: m.height,
            size: m.size_bytes.map(|s| s.to_string()),
            format: m.format.as_ref().map(|f| {
                match f {
                    Jpeg => "JPEG",
                    Png => "PNG",
                    Gif => "GIF",
                    WebP => "WebP",
                    WebM => "WebM",
                    Mp4 => "MP4",
                    Other(_) => "Other",
                }
                .to_owned()
            }),
            kind: m.kind.map(|k| match k {
                Image => "image",
                Animation => "animation",
                Video => "video",
            }),
        }
    }
}

pub fn quality(value: booru_core::DownloadQuality) -> &'static str {
    match value {
        booru_core::DownloadQuality::Original => "original",
        booru_core::DownloadQuality::Sample => "sample",
    }
}
impl From<booru_core::DownloadPlanError> for Error {
    fn from(e: booru_core::DownloadPlanError) -> Self {
        use booru_core::DownloadPlanError::*;
        match e {
            DirectoryRequired => Self::DirectoryRequired,
            InvalidTemplate => Self::InvalidTemplate,
            MissingOriginal | MissingSampleAndOriginal => Self::MissingOriginalUrl,
            _ => Self::DownloadFailed,
        }
    }
}
impl From<booru_core::SessionDownloadError> for Error {
    fn from(e: booru_core::SessionDownloadError) -> Self {
        match e {
            booru_core::SessionDownloadError::Selection(_) => Self::UnknownSelection,
            booru_core::SessionDownloadError::Plan(e) => e.into(),
            _ => Self::DownloadFailed,
        }
    }
}
