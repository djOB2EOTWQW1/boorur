use super::*;
use booru_core::{Privacy, TabPhase};
use booru_storage::Startup;
use std::num::NonZeroU32;

#[derive(Default)]
pub(super) struct Layout {
    serial: u64,
    pub(super) order: Vec<String>,
    pub(super) last: Option<String>,
    pressure: u8,
    pub(super) memory_generation: u64,
    initialized: bool,
}
impl Layout {
    pub(super) fn allocate(&mut self) -> u64 {
        self.serial += 1;
        self.order.push(self.serial.to_string());
        self.serial
    }

    pub(super) fn reset_pressure(&mut self) {
        self.pressure = 0;
        self.memory_generation += 1;
    }
}
impl Session {
    fn lookup(&self, key: &str) -> Option<&Tab> {
        if self.active.to_string() == key {
            Some(&self.tab)
        } else {
            self.parked.get(key)
        }
    }
    pub(super) fn entries(&self) -> Vec<dto::Entry> {
        self.layout
            .order
            .iter()
            .filter_map(|key| {
                let t = self.lookup(key)?;
                let draft = t.id.and_then(|id| self.facade.session_draft(id));
                Some(dto::Entry {
                    key: key.clone(),
                    private: t.private,
                    site: t.site.as_ref().map(|s| s.as_str().to_string()),
                    tags: draft
                        .map(|d| d.query.tags.iter().map(|t| t.as_str().to_owned()).collect())
                        .unwrap_or_default(),
                    pending: t.auto,
                    unloaded: t
                        .id
                        .is_some_and(|id| self.facade.tab_phase(id) == Some(TabPhase::Unloaded)),
                })
            })
            .collect()
    }
    pub(super) fn reorder(&mut self, keys: Vec<String>) -> Result<Reply> {
        let mut a = self.layout.order.clone();
        let mut b = keys.clone();
        a.sort();
        b.sort();
        if a != b {
            return Err(Error::Stale);
        }
        self.layout.order = keys;
        Ok(Reply::Done)
    }
    pub(super) fn draft(
        &mut self,
        site: String,
        tags: Vec<String>,
        private: bool,
    ) -> Result<Reply> {
        let site = preferences::site_id(&site)?;
        let tags = tags
            .iter()
            .map(|s| Tag::new(s))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| Error::InvalidArguments)?;
        let auto = !tags.is_empty();
        let private = private || (auto && self.tab.private);
        let ratings = self
            .preferences
            .snapshot()
            .ratings(&site, supported(site.as_str()));
        let query = SearchQuery {
            tags,
            ratings: ratings.clone(),
        };
        let id = if private {
            self.facade.create_private_session(site.clone(), query)
        } else {
            self.facade.create_session(site.clone(), query)
        };
        let key = self.layout.allocate();
        self.parked.insert(
            key.to_string(),
            Tab {
                id: Some(id),
                site: Some(site),
                private,
                ratings,
                auto,
                ..Default::default()
            },
        );
        Ok(Reply::Entries {
            entries: self.entries(),
        })
    }
    fn detached(&self, id: SessionId) -> Result<Tab> {
        let draft = self.facade.session_draft(id).ok_or(Error::Stale)?;
        let site = draft.site;
        let mut tab = Tab {
            id: Some(id),
            private: self.facade.privacy(id) == Some(Privacy::Private),
            defaults: self.preferences.snapshot().uses_default_ratings(&site),
            ratings: draft.query.ratings,
            site: Some(site.clone()),
            ..Default::default()
        };
        if self.facade.tab_phase(id) != Some(TabPhase::Draft) {
            tab.source = Some((self.provider)(site.as_str())?);
            tab.size = NonZeroU32::new(50);
        }
        Ok(tab)
    }
    pub(super) fn duplicate(&mut self, source: Option<String>) -> Result<Reply> {
        self.ensure_id()?;
        let source = source.unwrap_or_else(|| self.active.to_string());
        let original = self.lookup(&source).ok_or(Error::Stale)?;
        let original_id = original.id.ok_or(Error::Stale)?;
        let mut tab = Tab {
            source: original.source.clone(),
            size: original.size,
            site: original.site.clone(),
            private: original.private,
            auto: original.auto,
            ratings: original.ratings.clone(),
            defaults: original.defaults,
            next: original.next,
            search_revision: original.search_revision,
            ..Default::default()
        };
        tab.id = Some(
            self.facade
                .duplicate_session(original_id)
                .ok_or(Error::Stale)?,
        );
        let key = self.layout.allocate();
        self.switch(key, tab)
    }
    pub(super) fn reopen(&mut self) -> Result<Reply> {
        let id = self.facade.reopen_closed().ok_or(Error::Stale)?;
        let tab = match self.detached(id) {
            Ok(t) => t,
            Err(e) => {
                self.facade.close_detached(id, 10);
                return Err(e);
            }
        };
        let key = self.layout.allocate();
        self.switch(key, tab)
    }
    pub(super) fn close_parked(&mut self, key: String) -> Result<Reply> {
        let tab = self.parked.get(&key).ok_or(Error::Stale)?;
        let truncated = if let Some(id) = tab.id {
            self.snapshots
                .close_bounded(&mut self.facade, id, 10, 32 * 1024 * 1024)
                .map_err(|_| Error::Unavailable)?
        } else {
            false
        };
        self.parked.remove(&key);
        self.layout.order.retain(|k| k != &key);
        Ok(Reply::Closed { truncated })
    }
    pub(super) fn ensure_id(&mut self) -> Result<()> {
        if self.tab.id.is_none() {
            let site =
                self.tab.site.clone().unwrap_or_else(|| {
                    self.preferences.snapshot().preferences.default_site.clone()
                });
            let prefs = self.preferences.snapshot();
            let ratings = prefs.ratings(&site, supported(site.as_str()));
            let query = SearchQuery {
                tags: vec![],
                ratings: ratings.clone(),
            };
            self.tab.id = Some(if self.tab.private {
                self.facade.create_private_session(site.clone(), query)
            } else {
                self.facade.create_session(site.clone(), query)
            });
            self.tab.defaults = prefs.uses_default_ratings(&site);
            self.tab.site = Some(site);
            self.tab.ratings = ratings;
        }
        Ok(())
    }
    pub(super) fn save_tabs(&mut self) -> Result<()> {
        if !self.layout.initialized {
            return Ok(());
        }
        self.ensure_id()?;
        let ids = self
            .layout
            .order
            .iter()
            .filter_map(|key| self.lookup(key)?.id)
            .collect::<Vec<_>>();
        let current = if self.tab.private {
            self.layout.last.as_ref().and_then(|k| self.lookup(k)?.id)
        } else {
            self.tab.id
        };
        self.snapshots
            .keep_reveal(!self.preferences.snapshot().preferences.reset_restart);
        self.snapshots
            .save_active(
                &self.facade,
                &ids,
                self.preferences.snapshot().preferences.startup,
                current,
            )
            .map_err(|_| Error::Unavailable)
    }
    pub(super) fn startup(&mut self) -> Result<Reply> {
        if self.layout.initialized {
            return Ok(self.resume());
        }
        let prefs = self.preferences.snapshot();
        if !prefs.preferences.welcome_completed {
            return Err(Error::AccessDenied);
        }
        self.layout.initialized = true;
        self.tab.site = Some(prefs.preferences.default_site.clone());
        if prefs.preferences.startup == Startup::RestoreSession {
            self.snapshots.keep_reveal(!prefs.preferences.reset_restart);
            let (ids, current) = self
                .snapshots
                .restore_active(&mut self.facade, Startup::RestoreSession, |s| {
                    preferences::site_id(s.as_str()).ok()?;
                    Some(prefs.ratings(s, supported(s.as_str())))
                })
                .map_err(|_| Error::Unavailable)?;
            let current = current.or_else(|| ids.first().copied());
            for id in ids {
                let t = self.detached(id)?;
                let k = self.layout.allocate();
                if Some(id) == current {
                    self.tab = t;
                    self.active = k;
                } else {
                    self.parked.insert(k.to_string(), t);
                }
            }
            if current.is_some() {
                self.layout.order.remove(0);
                if let Some(size) = self.tab.size {
                    self.activate(size)?;
                    self.cursor();
                }
            }
        }
        self.broadcast_preferences();
        Ok(self.resume())
    }
    pub(super) fn cursor(&mut self) {
        if self.tab.next.is_none() && self.site().is_ok_and(|s| s.has_continuation()) {
            self.tab.search_revision = self.tab.search_revision.max(1);
            self.tab.next = Some(self.tab.search_revision);
        }
    }
    pub(super) fn remember(
        &mut self,
        anchor: Option<String>,
        offset: i64,
        width: u32,
        d: super::dto::DisplayOptions,
    ) -> Result<Reply> {
        let id = anchor
            .map(|s| {
                self.tab
                    .selected
                    .get(&s)
                    .map(|p| p.post().id.clone())
                    .ok_or(Error::UnknownSelection)
            })
            .transpose()?;
        let s = self.site()?;
        s.view.anchor = id;
        s.view.offset = offset;
        s.view.panel_width = Some(width);
        s.view.layout = d.layout.min(2);
        s.view.card_size = d.card_size.map(|n| n.clamp(60, 200));
        s.view.image_height = d.image_height;
        s.view.pinned = d.pinned;
        s.view.wrap_tags = d.wrap_tags;
        s.view.image_collapsed = d.image_collapsed;
        s.view.info_collapsed = d.info_collapsed;
        s.view.panel_open = d.pinned || s.selected_post().is_some();
        Ok(Reply::Done)
    }
    pub(in crate::bridge) fn sweep(&mut self, used: Option<u64>) -> Result<Reply> {
        let policy = self.preferences.snapshot().preferences.unload_policy();
        self.layout.pressure = if policy
            .memory_bytes
            .zip(used)
            .is_some_and(|(limit, n)| n > limit)
        {
            self.layout.pressure + 1
        } else {
            0
        };
        let bytes = if self.layout.pressure >= 3 {
            self.layout.pressure = 0;
            used.unwrap_or_default()
        } else {
            0
        };
        let id = self
            .snapshots
            .tick(&mut self.facade, policy, bytes)
            .map_err(|_| Error::Unavailable)?;
        Ok(Reply::Swept {
            tab: id.and_then(|id| {
                self.parked
                    .iter()
                    .find(|(_, t)| t.id == Some(id))
                    .map(|(k, _)| k.clone())
            }),
        })
    }
}
