//! Ordered search results and revocable selections. Bookmarks use site ratings directly.
use crate::{
    Post, PostId, PostPage, RatingSelection,
    blacklist::{ActiveRules, RuleId},
};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::watch;

type Permission = watch::Sender<()>;

#[derive(Clone, Debug)]
pub struct VisiblePost {
    post: Arc<Post>,
    permission: Arc<Permission>,
}
impl VisiblePost {
    /// Display data. Callers must resolve the handle again before taking action.
    pub fn post(&self) -> &Post {
        &self.post
    }
    pub(crate) fn same_permission(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.permission, &other.permission)
    }
    pub(crate) fn revoked(&self) -> watch::Receiver<()> {
        self.permission.subscribe()
    }
}

struct Entry {
    post: Arc<Post>,
    matches: Vec<RuleId>,
    permission: Option<Arc<Permission>>,
}
impl Entry {
    fn update(&mut self, visible: bool) {
        if visible {
            self.permission
                .get_or_insert_with(|| Arc::new(watch::channel(()).0));
        } else if let Some(permission) = self.permission.take() {
            permission.send_replace(());
        }
    }
}
impl Drop for Entry {
    fn drop(&mut self) {
        self.update(false);
    }
}

pub struct Feed {
    entries: Vec<Entry>,
    indexes: HashMap<PostId, usize>,
    rules: ActiveRules,
    ratings: RatingSelection,
    temporary: bool,
    counts: HashMap<RuleId, usize>,
    matched: usize,
}
impl Feed {
    pub(crate) fn posts(&self) -> Vec<Post> {
        self.entries.iter().map(|e| (*e.post).clone()).collect()
    }
    pub fn new(rules: ActiveRules, ratings: RatingSelection) -> Self {
        Self {
            entries: Vec::new(),
            indexes: HashMap::new(),
            rules,
            ratings,
            temporary: false,
            counts: HashMap::new(),
            matched: 0,
        }
    }
    /// Return the number of newly visible posts in this source page.
    pub fn append(&mut self, page: PostPage) -> usize {
        let mut visible = 0;
        for post in page.posts {
            if &post.id.site != self.rules.site()
                || !self.ratings.allows(post.rating)
                || self.indexes.contains_key(&post.id)
            {
                continue;
            }
            self.indexes.insert(post.id.clone(), self.entries.len());
            let matches = self.rules.matches(&post.tags);
            record(&mut self.counts, &mut self.matched, &matches);
            let mut entry = Entry {
                post: Arc::new(post),
                matches,
                permission: None,
            };
            entry.update(self.temporary || entry.matches.is_empty());
            visible += usize::from(entry.permission.is_some());
            self.entries.push(entry);
        }
        visible
    }
    pub fn visible(&self) -> impl Iterator<Item = VisiblePost> + '_ {
        self.entries.iter().filter_map(|entry| {
            Some(VisiblePost {
                post: Arc::clone(&entry.post),
                permission: Arc::clone(entry.permission.as_ref()?),
            })
        })
    }
    pub fn reveal(&mut self, temporary: bool) {
        self.temporary = temporary;
        for entry in &mut self.entries {
            entry.update(temporary || entry.matches.is_empty())
        }
    }
    pub(crate) fn rules(&self) -> &ActiveRules {
        &self.rules
    }
    pub fn temporary(&self) -> bool {
        self.temporary
    }
    pub fn replace_rules(&mut self, rules: ActiveRules) -> bool {
        if self.rules.site() != rules.site() {
            return false;
        }
        if self.rules == rules {
            return true;
        }
        self.rules = rules;
        self.counts.clear();
        self.matched = 0;
        for entry in &mut self.entries {
            entry.matches = self.rules.matches(&entry.post.tags);
            record(&mut self.counts, &mut self.matched, &entry.matches);
            entry.update(self.temporary || entry.matches.is_empty());
        }
        true
    }
    fn entry(&self, id: &PostId) -> Option<&Entry> {
        self.indexes.get(id).map(|&i| &self.entries[i])
    }
    pub fn hidden(&self, id: &PostId) -> bool {
        self.entry(id)
            .is_some_and(|entry| entry.permission.is_none())
    }
    pub fn resolve(&self, selection: &VisiblePost) -> Option<&Post> {
        let entry = self.entry(&selection.post.id)?;
        Arc::ptr_eq(entry.permission.as_ref()?, &selection.permission).then_some(&entry.post)
    }
    /// Explain only posts returned by temporary show, including every matching rule.
    pub fn reasons(&self, selection: &VisiblePost) -> Option<&[RuleId]> {
        let entry = self.entry(&self.resolve(selection)?.id)?;
        (!entry.matches.is_empty()).then_some(&entry.matches)
    }
    pub fn total_count(&self) -> usize {
        self.entries.len()
    }
    pub fn matched_count(&self) -> usize {
        self.matched
    }
    pub fn rule_count(&self, id: RuleId) -> usize {
        self.counts.get(&id).copied().unwrap_or(0)
    }
}

fn record(counts: &mut HashMap<RuleId, usize>, matched: &mut usize, hits: &[RuleId]) {
    *matched += usize::from(!hits.is_empty());
    for id in hits {
        *counts.entry(*id).or_default() += 1
    }
}
