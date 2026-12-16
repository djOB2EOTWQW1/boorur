//! English UI copy. Keep labels and formatted messages independent of input handling.
use booru_core::{
    AutocompleteState, CancelResult, DownloadJob, DownloadState, Post, Rating, RatingSelection,
    ThumbnailCard, ThumbnailState,
};

pub const INPUT_CLOSED: &str = "Terminal input closed";
pub const TTY_REQUIRED: &str = "TUI requires a terminal on stdin and stdout";
pub const GLOBAL: &str = "F2 Site   F3 Ratings   F4 Search/Queue   F10 Quit";
pub const INPUT: &str = "Type tags   Up/Down Suggestion   Tab Accept   Enter Search";
pub const RESULTS: &str = "Up/Down Select   D Download   PgUp/PgDn Page   / Edit tags";
pub const QUEUE: &str = "Queue";
pub const QUEUE_KEYS: &str = "Up/Down Select   C Cancel   R Retry   Left/Right Scroll details";
pub const EMPTY_QUEUE: &str = "Queue is empty";
pub const EMPTY: &str = "No matching posts";
pub const IDLE: &str = "Enter tags or search by ratings";
pub const SEARCHING: &str = "Searching...";
pub const ORIGINAL_MISSING: &str = "Original unavailable";
pub const RATING_KEYS: &str = "1-5 Toggle   0 Default   Enter Done";
pub const EXIT_KEYS: &str = "Active downloads: Esc Return   X Cancel downloads and exit";
pub const DRAINING: &str = "Waiting for downloads to finish cleanup...";
pub const SMALL: &str = "Enlarge terminal";
pub const RETRY: &str = "Retry requested";
pub const ADDED: &str = "Download in queue";

pub const RATINGS: [(Rating, &str); 5] = [
    (Rating::Safe, "Safe"),
    (Rating::General, "General"),
    (Rating::Sensitive, "Sensitive"),
    (Rating::Questionable, "Questionable"),
    (Rating::Explicit, "Explicit"),
];

pub fn rating_name(value: Rating) -> &'static str {
    RATINGS.iter().find(|(r, _)| *r == value).unwrap().1
}

pub fn ratings(selection: &RatingSelection) -> String {
    let names = match selection {
        RatingSelection::Default => "Default (Safe, General)".into(),
        RatingSelection::Explicit(set) if set.is_empty() => "None".into(),
        RatingSelection::Explicit(set) => set
            .iter()
            .map(|r| rating_name(*r))
            .collect::<Vec<_>>()
            .join(", "),
    };
    format!("Ratings: {names}")
}

pub fn title(site: &str, selection: &RatingSelection) -> String {
    format!("Search | {site} | {}", ratings(selection))
}

pub fn input(tags: &str) -> String {
    format!("Tags: {tags}")
}

pub fn suggestion(state: &AutocompleteState, index: usize) -> String {
    match state {
        AutocompleteState::Pending => "Suggestions: ...".into(),
        AutocompleteState::Ready(Err(e)) => format!("Suggestions: {e}"),
        AutocompleteState::Ready(Ok(items)) => items.get(index).map_or_else(String::new, |s| {
            format!(
                "Suggestion: {} ({}/{})",
                s.name.as_str(),
                index + 1,
                items.len()
            )
        }),
    }
}

pub fn page(number: u32, skipped: usize, next: bool) -> String {
    let suffix = if next { " | Next page available" } else { "" };
    format!("Page {number} | Skipped: {skipped}{suffix}")
}

pub fn post(post: &Post, card: Option<&ThumbnailCard>) -> String {
    let preview = match card.map(|c| &c.state) {
        Some(ThumbnailState::Ready(_)) => "ready",
        Some(ThumbnailState::Failed(_)) => "failed",
        Some(ThumbnailState::MissingPreview) => "missing",
        _ => "loading",
    };
    let original = if post.download_url().is_ok() {
        "available"
    } else {
        "unavailable"
    };
    let tags = post
        .tags
        .iter()
        .map(|tag| tag.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "{} #{} | {} | Preview: {preview} | Original: {original} | {tags}",
        post.id.site.as_str(),
        post.id.number,
        rating_name(post.rating)
    )
}

pub fn job(job: &DownloadJob) -> String {
    let state = match &job.state {
        DownloadState::Queued => "Queued".into(),
        DownloadState::Running => "Running".into(),
        DownloadState::Cancelling => "Cancelling".into(),
        DownloadState::Cancelled => "Cancelled".into(),
        DownloadState::WaitingRetry { delay } => {
            format!("Waiting for retry ({}s)", delay.as_secs())
        }
        DownloadState::Succeeded => "Succeeded".into(),
        DownloadState::Failed(_) => "Failed".into(),
    };
    let total = job.total_bytes.map(|n| format!("/{n}")).unwrap_or_default();
    format!(
        "{} #{} | {state} | Attempt {} | {}{total} bytes",
        job.post.site.as_str(),
        job.post.number,
        job.attempt,
        job.bytes_written
    )
}

pub fn job_details(job: &DownloadJob) -> [String; 2] {
    let file = job
        .saved_file
        .as_ref()
        .map(|f| format!("Saved: {} ({} bytes)", f.path.display(), f.bytes_written))
        .unwrap_or_default();
    let error = match &job.state {
        DownloadState::Failed(e) => format!("Error: {e}"),
        _ => String::new(),
    };
    [file, error]
}

pub fn cancel(result: CancelResult) -> &'static str {
    match result {
        CancelResult::Requested => "Cancellation requested",
        CancelResult::TooLate => "Too late to cancel",
        CancelResult::UnknownJob => "Unknown job",
    }
}
