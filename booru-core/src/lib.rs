//! Domain models shared by booru adapters and clients.

mod autocomplete;
mod bookmarks;
pub use bookmarks::*;
pub mod blacklist;
mod capabilities;
mod download;
mod download_plan;
pub use download_plan::{
    DownloadClock, DownloadDate, DownloadDestination, DownloadOptions, DownloadPlanError,
    DownloadPreview, DownloadQuality, DownloadRoot, DownloadTemplate,
};
mod errors;
pub use errors::{Diagnostic, Operation, ResponseIssue, StoreIssue, TransportKind};
mod facade;
mod post;
mod provider;
mod rating;
mod search;
mod sessions;
mod site;
mod tag;

pub use autocomplete::{AutocompleteSession, AutocompleteState};
pub use capabilities::{LimitParameter, SearchTagLimit, SiteCapabilities};
pub use download::{
    DownloadControl, DownloadError, DownloadStore, DownloadStoreError, DownloadedPost, Original,
    OriginalBody, OriginalError, OriginalSource, PublishedFileIdentity, QueueDownloadStore,
    SavedFile, download_post,
};
pub use facade::{
    AppFacade, FilteredPage, FilteredPageSummary, FilteredSample, FilteredSearchError,
    HiddenSelection, SearchPage, SelectedPost, SessionDownloadError, SiteSession,
};
mod panel_preview;
pub use panel_preview::PanelPreviewQuality;
pub use post::{DownloadUnavailable, MediaFormat, MediaKind, MediaMetadata, Post, PostId};
pub use provider::{
    PageRequest, PostPage, Provider, ProviderError, SkipReason, SkippedPost, TagSuggestion,
};
pub use rating::{Rating, RatingSelection};
pub use search::{SearchQuery, search_posts};
pub use sessions::{AccountScope, SessionDraft, SessionError, SessionId, TabSession};
pub use site::{InvalidSiteId, SiteId};
pub use tag::{PostTag, Tag, TagCategory, TagError};

mod thumbnails;
pub use thumbnails::{
    MAX_THUMBNAIL_BYTES, ThumbnailCache, ThumbnailCacheError, ThumbnailCard, ThumbnailError,
    ThumbnailRequest, ThumbnailSession, ThumbnailSource, ThumbnailState,
};

mod download_queue;
pub use download_queue::{
    BatchEnqueue, CancelResult, DownloadJob, DownloadQueue, DownloadState, JobId, RetryError,
};

mod tab_state;
pub mod visibility;
pub use tab_state::UnloadPolicy;
pub use tab_state::{FeedImage, OrdinaryTab, Privacy, SavedFeed, TabPhase, TabView};

mod viewer;
pub use viewer::{ViewerError, ViewerImage, ViewerQuality, ViewerRequest, ViewerStep};
pub mod playback;
