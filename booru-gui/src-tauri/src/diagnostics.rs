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
    LOG.lock().unwrap().push(Entry {
        time_ms: now(),
        level: "ERROR",
        source: d.source(),
        operation: format!("{:?}", d.operation),
        reason: d.code(),
        status: d.status,
        retry_seconds: d.retry_after.map(|d| d.as_secs()),
    })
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
