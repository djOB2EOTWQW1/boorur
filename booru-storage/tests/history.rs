use booru_core::{SiteId, Tag};
use booru_storage::{AppPaths, History, HistoryPolicy::*};

#[test]
fn favorites_survive_history_clear_and_policy_changes() {
    let root = tempfile::tempdir().unwrap();
    let p = AppPaths::new(root.path(), root.path(), root.path());
    let site = SiteId::new("one").unwrap();
    let tag = Tag::new("star").unwrap();
    for policy in [Days7, Days30, Days90] {
        let mut h = History::open(&p, policy, 100).unwrap();
        h.favorite(&site, &tag, true).unwrap();
        assert_eq!(h.favorites(&site).unwrap(), vec![tag.clone()]);
        h.clear().unwrap();
    }
    let mut h = History::open(&p, Never, 0).unwrap();
    assert_eq!(h.favorites(&site).unwrap(), vec![tag.clone()]);
    h.favorite(&site, &tag, false).unwrap();
    assert!(h.favorites(&site).unwrap().is_empty());
}
