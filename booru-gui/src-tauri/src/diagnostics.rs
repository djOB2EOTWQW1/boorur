//! Only closed codes and numeric fields cross this boundary.
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Entry {
    pub time_ms: u64,
    level: &'static str,
    source: &'static str,
    operation: String,
    reason: &'static str,
    status: Option<u16>,
    retry_seconds: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<usize>,
}
#[derive(Default)]
struct Journal {
    entries: VecDeque<(Entry, usize)>,
    bytes: usize,
}
static LOG: LazyLock<Mutex<Journal>> = LazyLock::new(Default::default);
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
impl Journal {
    fn push(&mut self, entry: Entry) -> Entry {
        let size = serde_json::to_vec(&entry).unwrap().len() + 1;
        self.bytes += size;
        self.entries.push_back((entry.clone(), size));
        while self.entries.len() > 5000 || self.bytes > 4 * 1024 * 1024 - 2 {
            self.bytes -= self.entries.pop_front().unwrap().1;
        }
        entry
    }
}
pub fn record(d: booru_core::Diagnostic) -> Entry {
    LOG.lock().unwrap().push(describe(d, None))
}
pub fn describe(d: booru_core::Diagnostic, at: Option<SystemTime>) -> Entry {
    Entry {
        time_ms: at
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or_else(now, |t| t.as_millis() as u64),
        level: "ERROR",
        source: d.source(),
        operation: format!("{:?}", d.operation),
        reason: d.code(),
        status: d.status,
        retry_seconds: d.retry_after.map(|d| d.as_secs()),
        count: None,
    }
}
pub enum Activity {
    Startup,
    Maintenance,
    Failure,
}
pub fn note(activity: Activity) {
    match activity {
        Activity::Startup => event("INFO", "application", "startup", "ready"),
        Activity::Maintenance => event("INFO", "storage", "maintenance", "started"),
        Activity::Failure => event("ERROR", "storage", "maintenance", "operation_failed"),
    }
}

pub fn event(
    level: &'static str,
    source: &'static str,
    operation: &'static str,
    reason: &'static str,
) {
    push(level, source, operation, reason, None);
}

pub fn search_page(source: &'static str, count: usize, skipped: usize) {
    push("DEBUG", source, "search", "page_loaded", Some(count));
    if skipped > 0 {
        push("WARN", source, "search", "skipped_records", Some(skipped));
    }
}

fn push(
    level: &'static str,
    source: &'static str,
    operation: &'static str,
    reason: &'static str,
    count: Option<usize>,
) {
    LOG.lock().unwrap().push(Entry {
        time_ms: now(),
        level,
        source,
        reason,
        operation: operation.into(),
        status: None,
        retry_seconds: None,
        count,
    });
}
pub fn clear() {
    *LOG.lock().unwrap() = Journal::default();
}
pub fn entries() -> Vec<Entry> {
    LOG.lock()
        .unwrap()
        .entries
        .iter()
        .map(|(entry, _)| entry.clone())
        .collect()
}
pub fn report(cache: Option<u64>) -> String {
    let (provider, media) = booru_api::request_counts();
    let data = serde_json::json!({
    "boorur":env!("CARGO_PKG_VERSION"),"tauri":tauri::VERSION,
    "os":std::env::consts::OS,"architecture":std::env::consts::ARCH,
    "available_threads":std::thread::available_parallelism().ok().map(|n|n.get()),
    "ram_pss_bytes":crate::memory::pss(),"cache_file_bytes":cache,
    "provider_requests":provider,"media_requests":media,
    "events":entries()
    });
    serde_json::to_string_pretty(&data).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_and_safe() {
        let mut journal = Journal::default();
        let err=booru_core::DownloadError::File(booru_core::StoreIssue::PermissionDenied.with_source(std::io::Error::other("account-marker key-marker query-marker tag-marker list-marker history-marker /home/path-marker https://url-marker")));
        let entry = record(err.diagnostic());
        for i in 0..6000 {
            journal.push(Entry {
                time_ms: i,
                ..entry.clone()
            });
        }
        assert_eq!(journal.entries.len(), 5000);
        assert_eq!(journal.entries.front().unwrap().0.time_ms, 1000);
        assert!(journal.bytes <= 4 * 1024 * 1024);
        let dump = serde_json::to_string(&journal.entries).unwrap();
        assert!(!dump.contains("marker"));
        assert!(dump.contains("permission_denied"));
        assert!(!format!("{entry:?}").contains("marker"));
    }
}
