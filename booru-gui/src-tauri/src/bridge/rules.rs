use super::{
    Session,
    dto::{Error, Event, Reply, Result},
    preferences::site_id,
};
use booru_core::blacklist::{Expression, RuleId, Scope};
use booru_storage::{RuleDocument, RulesError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::bridge) enum Edit {
    Text {
        scope: String,
        text: String,
        apply: bool,
    },
    Enabled {
        id: String,
        enabled: bool,
    },
    Globals {
        site: String,
        enabled: bool,
    },
    Except {
        site: String,
        id: String,
        excluded: bool,
    },
}
#[derive(Debug, Serialize)]
pub(in crate::bridge) struct Row {
    id: String,
    scope: String,
    line: usize,
    text: String,
    enabled: bool,
    except: Vec<String>,
    duplicate: bool,
    count: Option<usize>,
}
#[derive(Debug, Serialize)]
pub(in crate::bridge) struct Document {
    revision: String,
    texts: BTreeMap<String, String>,
    globals: BTreeMap<String, bool>,
    rows: Vec<Row>,
    site: Option<String>,
    total: Option<usize>,
    matched: usize,
}
fn scope(name: &str) -> Result<Scope> {
    if name.is_empty() {
        Ok(Scope::Global)
    } else {
        Ok(Scope::Site(site_id(name)?))
    }
}
fn id(key: &str) -> Result<RuleId> {
    key.parse().map(RuleId).map_err(|_| Error::InvalidArguments)
}
fn rows(doc: &RuleDocument) -> Vec<Row> {
    let duplicates = doc
        .duplicates()
        .into_iter()
        .map(|(_, b)| b)
        .collect::<HashSet<_>>();
    let mut rows = vec![];
    for name in ["", "yande.re", "gelbooru", "danbooru"] {
        let area = scope(name).unwrap();
        let lines = doc
            .text(&area)
            .split('\n')
            .enumerate()
            .filter(|(_, l)| matches!(Expression::parse(l), Ok(Some(_))));
        for (r, (n, line)) in doc.rules().iter().filter(|r| r.scope == area).zip(lines) {
            rows.push(Row {
                id: r.id.0.to_string(),
                scope: name.into(),
                line: n + 1,
                text: line.into(),
                enabled: r.enabled,
                except: r.except.iter().map(ToString::to_string).collect(),
                duplicate: duplicates.contains(&r.id),
                count: None,
            });
        }
    }
    rows
}

impl Session {
    pub(in crate::bridge) fn export_text(&self, name: &str, revision: &str) -> Result<String> {
        if self.rule_revision.to_string() != revision {
            return Err(Error::Stale);
        }
        Ok(self.rules.current().text(&scope(name)?).into())
    }
    pub(super) fn document(&mut self) -> Result<Reply> {
        let doc = self.rules.current();
        let mut texts = BTreeMap::new();
        let mut globals = BTreeMap::new();
        for name in ["", "yande.re", "gelbooru", "danbooru"] {
            texts.insert(name.into(), doc.text(&scope(name)?).to_owned());
            if !name.is_empty() {
                globals.insert(name.into(), doc.globals(&site_id(name)?));
            }
        }
        let mut rows = rows(doc);
        let site = self.tab.site.as_ref().map(ToString::to_string);
        let mut total = None;
        let mut matched = 0;
        if let Ok(session) = self.site() {
            let feed = session.feed();
            total = Some(feed.total_count());
            matched = feed.matched_count();
            for row in &mut rows {
                if row.scope.is_empty() || Some(&row.scope) == site.as_ref() {
                    row.count = Some(feed.rule_count(id(&row.id)?));
                }
            }
        }
        Ok(Reply::Rules(Box::new(Document {
            revision: self.rule_revision.to_string(),
            texts,
            globals,
            rows,
            site,
            total,
            matched,
        })))
    }
    pub(super) fn edit_rules(&mut self, revision: &str, edit: Edit) -> Result<Reply> {
        if self.rule_revision.to_string() != revision {
            return Err(Error::Stale);
        }
        let mut draft = self.rules.draft();
        match edit {
            Edit::Text {
                scope: name,
                text,
                apply,
            } => match draft.set_text(scope(&name)?, &text) {
                Err(RulesError::Syntax { line, source }) => {
                    return Ok(Reply::Syntax {
                        line,
                        column: source.column,
                        reason: source.reason,
                    });
                }
                Err(_) => return Err(Error::InvalidArguments),
                Ok(()) if !apply => return Ok(Reply::Checked { checked: true }),
                Ok(()) => (),
            },
            Edit::Enabled { id: key, enabled } => draft
                .set_enabled(id(&key)?, enabled)
                .map_err(|_| Error::InvalidArguments)?,
            Edit::Globals { site, enabled } => draft.set_globals(&site_id(&site)?, enabled),
            Edit::Except {
                site,
                id: key,
                excluded,
            } => draft
                .exclude(id(&key)?, &site_id(&site)?, excluded)
                .map_err(|_| Error::InvalidArguments)?,
        }
        let changed = self
            .tab
            .site
            .as_ref()
            .is_some_and(|s| draft.active(s) != self.rules.current().active(s));
        self.rules.save(draft).map_err(|e| {
            if matches!(e, RulesError::Conflict) {
                Error::Stale
            } else {
                Error::Unavailable
            }
        })?;
        self.rule_revision += 1;
        // Parked feeds have no live permissions. Activation reapplies the current document.
        if changed && let Some(site) = self.tab.site.clone() {
            let rules = self.rules.current().active(&site);
            if let Ok(session) = self.site() {
                session.replace_filtered_rules(rules);
                self.refilter();
            }
        }
        self.document()
    }
    pub(super) fn token(&self) -> String {
        format!(
            "{}-{}-{}",
            self.tab.context, self.tab.feed_revision, self.tab.filter
        )
    }
    pub(super) fn reveal(&mut self, token: &str, shown: bool) -> Result<Reply> {
        if token != self.token() {
            return Err(Error::Stale);
        }
        self.site()?.reveal_filtered(shown);
        self.refilter();
        Ok(Reply::Done)
    }
    fn refilter(&mut self) {
        self.release();
        self.tab.filter += 1;
        self.tab.selected.clear();
        self.tab.seen.clear();
        self.filtered_event();
    }
    pub(super) fn filtered_event(&self) {
        if let Some(events) = &self.events {
            let _ = events.send(Event::Filtered {
                context: self.tab.context.to_string(),
            });
        }
    }
    pub(super) fn reasons(&mut self, key: &str) -> Result<Vec<Row>> {
        let post = self
            .tab
            .selected
            .get(key)
            .cloned()
            .ok_or(Error::UnknownSelection)?;
        let matches = self
            .site()?
            .feed()
            .reasons(&post)
            .ok_or(Error::UnknownSelection)?
            .iter()
            .map(|r| r.0.to_string())
            .collect::<HashSet<_>>();
        Ok(rows(self.rules.current())
            .into_iter()
            .filter(|r| matches.contains(&r.id))
            .collect())
    }
    pub(in crate::bridge) fn locate(&mut self, selection: &str, key: String) -> Result<()> {
        if matches!(key.as_str(), "new" | "editor") {
            self.downloadable(selection)?;
        } else if !self.reasons(selection)?.iter().any(|r| r.id == key) {
            return Err(Error::Stale);
        }
        self.locate_rule = Some(key);
        self.windows.send_settings(Event::LocateRule);
        Ok(())
    }
}
