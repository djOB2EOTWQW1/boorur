use super::{Session, dto::*};
use booru_core::{RatingSelection, SiteId};
use booru_storage::{
    AppPaths, DownloadPreferences, GuiPreferences, HistoryPolicy, InterfaceScale, Language,
    PreferenceError, PreferenceSnapshot, Startup, Theme,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const SITES: [&str; 3] = ["yande.re", "danbooru", "gelbooru"];

#[derive(Debug, Serialize)]
pub(in crate::bridge) struct SitePolicy {
    effective: Ratings,
    inherits: bool,
    supported: Ratings,
}

#[derive(Debug, Serialize)]
pub(in crate::bridge) struct Preferences {
    suggestions: bool,
    revision: String,
    personalization: Box<booru_storage::personalization::Personalization>,
    language: Language,
    default_site: String,
    startup: Startup,
    viewer: booru_storage::ViewerPreferences,
    #[serde(with = "booru_storage::StoredPanelPreviewQuality")]
    panel_preview_quality: booru_core::PanelPreviewQuality,
    playback: booru_storage::PlaybackPreferences,
    bookmark_original: bool,
    unload_minutes: Option<u32>,
    unload_mib: Option<u64>,
    theme: Theme,
    interface_scale: InterfaceScale,
    color_transitions: bool,
    reset_search: bool,
    reset_site: bool,
    reset_restart: bool,
    history: HistoryPolicy,
    history_unavailable: bool,
    welcome_completed: bool,
    download_folder: Option<String>,
    system_folder: bool,
    download_quality: &'static str,
    download_folders: Vec<String>,
    download_filename: String,
    active_site: Option<String>,
    sites: BTreeMap<&'static str, SitePolicy>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::bridge) enum PreferenceEdit {
    Language {
        language: Language,
    },
    Suggestions {
        enabled: bool,
    },
    Unload {
        minutes: Option<std::num::NonZeroU32>,
        mib: Option<std::num::NonZeroU32>,
    },
    Playback {
        playback: booru_storage::PlaybackPreferences,
    },
    Viewer {
        viewer: booru_storage::ViewerPreferences,
    },
    PanelPreviewQuality {
        #[serde(with = "booru_storage::StoredPanelPreviewQuality")]
        quality: booru_core::PanelPreviewQuality,
    },
    BookmarkOriginal {
        enabled: bool,
    },
    DefaultSite {
        site: String,
    },
    Startup {
        mode: Startup,
    },
    Theme {
        theme: Theme,
    },
    InterfaceScale {
        scale: InterfaceScale,
    },
    Resets {
        search: bool,
        site: bool,
        restart: bool,
    },
    ColorTransitions {
        enabled: bool,
    },
    History {
        policy: HistoryPolicy,
        confirm_prune: bool,
    },
    Ratings {
        site: String,
        ratings: Ratings,
    },
    DownloadFolder {
        folder_token: String,
    },
    ResetFolder,
    DownloadScheme {
        quality: String,
        folders: Vec<String>,
        filename: String,
    },
    Personalize {
        value: Box<booru_storage::personalization::Personalization>,
    },
    ResetPersonalization,
    ResetAppearance,
    Welcome {
        language: Option<Language>,
        site: String,
        theme: Option<Theme>,
        interface_scale: Option<InterfaceScale>,
        history: Option<HistoryPolicy>,
        #[serde(default)]
        confirm_prune: bool,
        ratings: Option<Ratings>,
        folder_token: Option<String>,
    },
}

#[derive(Default)]
pub(super) struct HistoryState {
    pub(super) store: Option<booru_storage::History>,
    pub(super) blocked: bool,
}

pub(super) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

pub(super) fn site_id(site: &str) -> Result<SiteId> {
    if !SITES.contains(&site) {
        return Err(Error::UnknownSite);
    }
    SiteId::new(site).map_err(|_| Error::UnknownSite)
}

fn rating_edit(prefs: &mut GuiPreferences, site: &SiteId, ratings: Ratings) -> Result<()> {
    let choice = match RatingSelection::try_from(ratings)? {
        RatingSelection::Default => None,
        RatingSelection::Explicit(set) => {
            if set
                .iter()
                .any(|r| !super::supported(site.as_str()).contains(r))
            {
                return Err(Error::InvalidArguments);
            }
            Some(set)
        }
    };
    prefs.set_ratings(site, choice);
    Ok(())
}

pub(super) fn history_prunes(previous: HistoryPolicy, next: HistoryPolicy) -> bool {
    use HistoryPolicy::*;
    let retention = |policy| match policy {
        Never => 0,
        Session => 1,
        Days7 => 7,
        Days30 => 30,
        Days90 => 90,
        Forever => u32::MAX,
    };
    retention(next) < retention(previous)
}

impl Session {
    fn preference_view(&self, snapshot: &PreferenceSnapshot) -> Preferences {
        let p = &snapshot.preferences;
        Preferences {
            suggestions: p.suggestions,
            revision: snapshot.revision.to_string(),
            personalization: Box::new(p.personalization.clone()),
            language: p.language,
            default_site: p.default_site.as_str().into(),
            startup: p.startup,
            viewer: p.viewer,
            panel_preview_quality: p.panel_preview_quality,
            playback: p.playback,
            bookmark_original: p.bookmark_original,
            unload_minutes: p.unload_minutes.map(|v| v.get()),
            unload_mib: p.unload_memory_bytes.map(|v| v.get() / 1048576),
            theme: p.theme,
            interface_scale: p.interface_scale,
            color_transitions: p.color_transitions,
            reset_search: p.reset_search,
            reset_site: p.reset_site,
            reset_restart: p.reset_restart,
            history: p.history,
            history_unavailable: self.history.blocked,
            welcome_completed: p.welcome_completed,
            download_folder: self
                .options(&p.downloads, None)
                .ok()
                .and_then(|o| o.root.directory().to_str().map(str::to_owned)),
            system_folder: p.downloads.directory().is_none(),
            download_quality: quality(p.downloads.quality()),
            download_folders: p.downloads.folders().to_vec(),
            download_filename: p.downloads.filename().into(),
            active_site: self.tab.site.as_ref().map(|s| s.as_str().into()),
            sites: SITES
                .into_iter()
                .map(|name| {
                    let site = site_id(name).unwrap();
                    let supported = super::supported(name);
                    let effective = snapshot.ratings(&site, supported);
                    let supported = RatingSelection::Explicit(supported.iter().copied().collect());
                    (
                        name,
                        SitePolicy {
                            effective: (&effective).into(),
                            inherits: !snapshot.has_ratings_override(&site),
                            supported: (&supported).into(),
                        },
                    )
                })
                .collect(),
        }
    }

    pub(super) fn preferences_reply(&self) -> Result<Reply> {
        let snapshot = self.preferences.snapshot();
        site_id(snapshot.preferences.default_site.as_str())?;
        Ok(Reply::Preferences {
            preferences: self.preference_view(&snapshot),
        })
    }

    pub(in crate::bridge) fn broadcast_preferences(&self) {
        let snapshot = self.preferences.snapshot();
        if site_id(snapshot.preferences.default_site.as_str()).is_err() {
            return;
        }
        if let Some(main) = &self.events {
            let _ = main.send(Event::Preferences {
                preferences: self.preference_view(&snapshot),
            });
        }
        self.windows.send_settings(Event::Preferences {
            preferences: self.preference_view(&snapshot),
        });
    }

    pub(super) fn select_preference_folder(
        &mut self,
        owner: &str,
        path: Option<PathBuf>,
    ) -> Result<Reply> {
        let Some(path) = path else {
            return Ok(Reply::PreferenceFolder { choice: None });
        };
        let display = path
            .to_str()
            .filter(|_| path.is_absolute())
            .ok_or(Error::InvalidFolder)?
            .to_owned();
        let token = self
            .preference_folder_serial
            .checked_add(1)
            .ok_or(Error::Unavailable)?;
        self.preference_folder_serial = token;
        let token = token.to_string();
        self.preference_folders
            .insert(owner.to_owned(), (token.clone(), path));
        Ok(Reply::PreferenceFolder {
            choice: Some(FolderChoice {
                token,
                path: display,
            }),
        })
    }

    fn set_preference_folder(
        &self,
        prefs: &mut GuiPreferences,
        owner: &str,
        token: &str,
    ) -> Result<()> {
        let (_, path) = self
            .preference_folders
            .get(owner)
            .filter(|(candidate, _)| candidate == token)
            .ok_or(Error::Stale)?;
        prefs.downloads = DownloadPreferences::new(
            Some(path.clone()),
            prefs.downloads.quality(),
            prefs.downloads.folders().to_vec(),
            prefs.downloads.filename().into(),
        )
        .map_err(|_| Error::InvalidFolder)?;
        Ok(())
    }

    pub(super) fn preference_edit(
        &mut self,
        owner: &str,
        is_main: bool,
        revision: &str,
        edit: PreferenceEdit,
    ) -> Result<Reply> {
        let before = self.preferences.snapshot();
        if before.revision.to_string() != revision {
            return Err(Error::Stale);
        }
        if (is_main && !matches!(edit, PreferenceEdit::Welcome { .. }))
            || (!is_main && !before.preferences.welcome_completed)
        {
            return Err(Error::AccessDenied);
        }
        let mut next = before.preferences.clone();
        let mut ratings_site = None;
        let mut used_folder = false;
        let mut confirm_prune = false;
        match edit {
            PreferenceEdit::Language { language } => next.language = language,
            PreferenceEdit::Suggestions { enabled } => next.suggestions = enabled,
            PreferenceEdit::Unload { minutes, mib } => {
                next.unload_minutes = minutes;
                next.unload_memory_bytes =
                    mib.and_then(|m| std::num::NonZeroU64::new(u64::from(m.get()) * 1048576));
            }
            PreferenceEdit::DefaultSite { site } => next.default_site = site_id(&site)?,
            PreferenceEdit::Viewer { viewer } => next.viewer = viewer,
            PreferenceEdit::PanelPreviewQuality { quality } => next.panel_preview_quality = quality,
            PreferenceEdit::Playback { playback } => next.playback = playback,
            PreferenceEdit::BookmarkOriginal { enabled } => next.bookmark_original = enabled,
            PreferenceEdit::Startup { mode } => next.startup = mode,
            PreferenceEdit::Theme { theme } => {
                next.theme = theme;
                next.personalization.selected = None;
            }
            PreferenceEdit::Personalize { value } => {
                value.validate().map_err(|_| Error::InvalidArguments)?;
                next.personalization = *value;
                next.viewer.swap = false;
            }
            PreferenceEdit::ResetPersonalization => {
                next.personalization = Default::default();
                next.viewer.swap = false;
                next.theme = Theme::A1;
                next.interface_scale = InterfaceScale::Normal;
                next.color_transitions = true;
            }
            PreferenceEdit::InterfaceScale { scale } => next.interface_scale = scale,
            PreferenceEdit::Resets {
                search,
                site,
                restart,
            } => {
                next.reset_search = search;
                next.reset_site = site;
                next.reset_restart = restart;
            }
            PreferenceEdit::ColorTransitions { enabled } => next.color_transitions = enabled,
            PreferenceEdit::History {
                policy,
                confirm_prune: confirm,
            } => {
                next.history = policy;
                confirm_prune = confirm;
            }
            PreferenceEdit::Ratings { site, ratings } => {
                let site = site_id(&site)?;
                rating_edit(&mut next, &site, ratings)?;
                ratings_site = Some(site);
            }
            PreferenceEdit::DownloadFolder { folder_token } => {
                self.set_preference_folder(&mut next, owner, &folder_token)?;
                used_folder = true;
            }
            PreferenceEdit::ResetFolder => {
                let d = &next.downloads;
                next.downloads = DownloadPreferences::new(
                    None,
                    d.quality(),
                    d.folders().to_vec(),
                    d.filename().into(),
                )?;
            }
            PreferenceEdit::DownloadScheme {
                quality,
                folders,
                filename,
            } => {
                let q = match quality.as_str() {
                    "original" => booru_core::DownloadQuality::Original,
                    "sample" => booru_core::DownloadQuality::Sample,
                    _ => return Err(Error::InvalidArguments),
                };
                next.downloads = DownloadPreferences::new(
                    next.downloads.directory().map(PathBuf::from),
                    q,
                    folders,
                    filename,
                )?;
            }
            PreferenceEdit::ResetAppearance => {
                let defaults = GuiPreferences::default();
                next.personalization.selected = None;
                next.theme = defaults.theme;
                next.interface_scale = defaults.interface_scale;
                next.color_transitions = defaults.color_transitions;
            }
            PreferenceEdit::Welcome {
                language,
                site,
                theme,
                interface_scale,
                history,
                confirm_prune: confirm,
                ratings,
                folder_token,
            } => {
                let site = site_id(&site)?;
                next.default_site = site.clone();
                next.language = language.unwrap_or(next.language);
                next.theme = theme.unwrap_or(next.theme);
                next.interface_scale = interface_scale.unwrap_or(next.interface_scale);
                next.history = history.unwrap_or(next.history);
                confirm_prune = confirm;
                if let Some(ratings) = ratings {
                    rating_edit(&mut next, &site, ratings)?;
                    ratings_site = Some(site);
                }
                if let Some(token) = folder_token {
                    self.set_preference_folder(&mut next, owner, &token)?;
                    used_folder = true;
                }
                next.welcome_completed = true;
            }
        }
        if history_prunes(before.preferences.history, next.history) && !confirm_prune {
            return Err(Error::InvalidArguments);
        }
        let snapshot = match self.preferences.apply(before.revision, |p| *p = next) {
            Ok(snapshot) => snapshot,
            Err(PreferenceError::Conflict) => {
                self.reload_preferences(&before)?;
                return Err(Error::Stale);
            }
            Err(_) => return Err(Error::Unavailable),
        };
        if used_folder {
            self.preference_folders.remove(owner);
        }
        if let Some(site) = ratings_site {
            self.apply_ratings(
                &site,
                snapshot.ratings(&site, super::supported(site.as_str())),
                snapshot.uses_default_ratings(&site),
                true,
            );
        }
        self.apply_local_preferences(&before, &snapshot)?;
        self.broadcast_preferences();
        self.preferences_reply()
    }

    pub(super) fn reload_preferences(&mut self, before: &PreferenceSnapshot) -> Result<()> {
        let fresh = self.preferences.refresh().map_err(|_| Error::Unavailable)?;
        if fresh.revision != before.revision {
            for name in SITES {
                let site = site_id(name)?;
                let supported = super::supported(name);
                let ratings = fresh.ratings(&site, supported);
                let default = fresh.uses_default_ratings(&site);
                if ratings != before.ratings(&site, supported)
                    || default != before.uses_default_ratings(&site)
                {
                    self.apply_ratings(&site, ratings, default, true);
                }
            }
            self.apply_local_preferences(before, &fresh)?;
            self.broadcast_preferences();
        }
        Ok(())
    }

    fn apply_local_preferences(
        &mut self,
        before: &PreferenceSnapshot,
        after: &PreferenceSnapshot,
    ) -> Result<()> {
        if before.preferences.panel_preview_quality != after.preferences.panel_preview_quality {
            self.refresh_panel_preview();
        }
        if before.preferences.unload_memory_bytes != after.preferences.unload_memory_bytes {
            self.layout.reset_pressure();
        }
        #[cfg(target_os = "linux")]
        if before.preferences.viewer != after.preferences.viewer
            || before.preferences.personalization != after.preferences.personalization
        {
            self.update_viewer_preferences(before.preferences.viewer, &after.preferences);
        }
        #[cfg(target_os = "linux")]
        self.update_playback(before.preferences.playback, after.preferences.playback);
        if before.preferences.startup == Startup::RestoreSession
            && after.preferences.startup != Startup::RestoreSession
        {
            self.snapshots
                .save(&self.facade, &[], after.preferences.startup)
                .map_err(|_| Error::Unavailable)?;
        }
        if before.preferences.history != after.preferences.history || self.history.blocked {
            let _ = self.reset_history(after.preferences.history);
        }
        Ok(())
    }

    fn reset_history(&mut self, policy: HistoryPolicy) -> Result<()> {
        self.history.store = None;
        let result = booru_storage::History::open(&self.paths, policy, now());
        self.history.blocked = result.is_err();
        self.history.store = Some(result.map_err(|_| Error::Unavailable)?);
        Ok(())
    }

    pub(super) fn clear_history(&mut self) -> Result<Reply> {
        if self.history.store.is_none() {
            self.reset_history(self.preferences.snapshot().preferences.history)?;
        }
        self.history
            .store
            .as_mut()
            .unwrap()
            .clear()
            .map_err(|_| Error::Unavailable)?;
        self.history.blocked = false;
        self.broadcast_preferences();
        Ok(Reply::Done)
    }

    pub(super) fn record_search(&mut self) {
        let policy = self.preferences.snapshot().preferences.history;
        if self.history.blocked || policy == HistoryPolicy::Never {
            return;
        }
        if self.history.store.is_none() && self.reset_history(policy).is_err() {
            self.broadcast_preferences();
            return;
        }
        if let (Some(store), Some(id)) = (&mut self.history.store, self.tab.id) {
            self.history.blocked = store.record_search(&self.facade, id, now()).is_err();
            if self.history.blocked {
                self.broadcast_preferences();
            }
        }
    }

    pub(super) fn request_site_change(&self, site: &str) -> Result<Reply> {
        let site = site_id(site)?;
        let main = self.events.as_ref().ok_or(Error::Stale)?;
        main.send(Event::SwitchSite {
            site: site.as_str().into(),
        })
        .map_err(|_| Error::Stale)?;
        Ok(Reply::Done)
    }

    pub(super) fn open_history_on_start(&mut self, paths: &AppPaths) {
        if paths.history_file().exists() {
            let _ = self.reset_history(self.preferences.snapshot().preferences.history);
        }
    }
}

impl Session {
    pub(super) fn tag_store(&mut self) -> Result<&mut booru_storage::History> {
        if self.history.blocked {
            return Err(Error::Unavailable);
        }
        if self.history.store.is_none() {
            self.reset_history(self.preferences.snapshot().preferences.history)?;
        }
        self.history.store.as_mut().ok_or(Error::Unavailable)
    }
    pub(super) fn search_choices(&mut self) -> Result<Reply> {
        let site = self
            .tab
            .site
            .clone()
            .unwrap_or_else(|| self.preferences.snapshot().preferences.default_site.clone());
        let private = self.tab.private;
        let store = self.tag_store()?;
        let favorites = store
            .favorites(&site)
            .map_err(|_| Error::Unavailable)?
            .into_iter()
            .map(|t| t.as_str().to_owned())
            .collect();
        let recent = if private {
            vec![]
        } else {
            store
                .recent(now())
                .map_err(|_| Error::Unavailable)?
                .into_iter()
                .filter(|r| r.site == site && !r.tags.is_empty())
                .take(20)
                .map(|r| r.tags.iter().map(|t| t.as_str().to_owned()).collect())
                .collect()
        };
        Ok(Reply::Choices { favorites, recent })
    }
    pub(super) fn favorite_tag(&mut self, selection: String, tag: String) -> Result<Reply> {
        let visible = self
            .tab
            .selected
            .get(&selection)
            .ok_or(Error::UnknownSelection)?
            .clone();
        let post = self
            .site()?
            .feed()
            .resolve(&visible)
            .ok_or(Error::UnknownSelection)?;
        let name = post
            .tags
            .iter()
            .find(|t| t.as_str() == tag)
            .ok_or(Error::InvalidArguments)?
            .name
            .clone();
        let site = post.id.site.clone();
        self.tag_store()?
            .favorite(&site, &name, true)
            .map_err(|_| Error::Unavailable)?;
        Ok(Reply::Done)
    }
}

use booru_storage::PreferenceStore;
use std::sync::{Arc, Mutex};

// Reads use the last published value even during a slow native directory edit.
// Session commands never wait for the background writer while holding the bridge lock.
pub(super) struct Access {
    pub(super) writer: Arc<Mutex<PreferenceStore>>,
    published: tokio::sync::watch::Receiver<PreferenceSnapshot>,
}
impl Access {
    pub(super) fn new(store: PreferenceStore) -> Self {
        Self {
            published: store.subscribe(),
            writer: Arc::new(Mutex::new(store)),
        }
    }
    pub(super) fn snapshot(&self) -> PreferenceSnapshot {
        self.published.borrow().clone()
    }
    pub(super) fn apply(
        &self,
        revision: u64,
        edit: impl FnOnce(&mut GuiPreferences),
    ) -> std::result::Result<PreferenceSnapshot, PreferenceError> {
        self.writer
            .try_lock()
            .map_err(|_| PreferenceError::Conflict)?
            .apply(revision, edit)
    }
    fn refresh(&self) -> std::result::Result<PreferenceSnapshot, PreferenceError> {
        self.writer
            .try_lock()
            .map_err(|_| PreferenceError::Conflict)?
            .refresh()
    }
}
pub(in crate::bridge) fn persist_directory(
    writer: &Mutex<PreferenceStore>,
    revision: &str,
    path: PathBuf,
) -> Result<String> {
    let mut store = writer.lock().map_err(|_| Error::Unavailable)?;
    let before = store.snapshot();
    if before.revision.to_string() != revision {
        return Err(Error::Stale);
    }
    let d = &before.preferences.downloads;
    let next = DownloadPreferences::new(
        Some(path),
        d.quality(),
        d.folders().to_vec(),
        d.filename().into(),
    )?;
    match store.apply(before.revision, |p| p.downloads = next) {
        Ok(saved) => Ok(saved.revision.to_string()),
        Err(PreferenceError::Conflict) => Err(Error::Stale),
        Err(_) => Err(Error::Unavailable),
    }
}
impl Session {
    pub(super) fn template_preview(&self, folders: Vec<String>, filename: String) -> Result<Reply> {
        use booru_core::{DownloadQuality, Post, PostId, Rating, Tag};
        let snapshot = self.preferences.snapshot();
        let draft = DownloadPreferences::new(
            snapshot
                .preferences
                .downloads
                .directory()
                .map(PathBuf::from),
            DownloadQuality::Original,
            folders,
            filename,
        )?;
        let opts = self.options(&draft, None)?;
        let post = Post::new(
            PostId {
                site: site_id("gelbooru")?,
                number: 5510179,
            },
            vec![],
            Rating::General,
            None,
            Some("https://example.invalid/example.png".into()),
        );
        let example = opts.preview(
            &post,
            Some(&[Tag::new("sky").unwrap()]),
            booru_storage::local_download_date().ok(),
        )?;
        Ok(Reply::PreviewPath {
            path: example.path.to_string_lossy().into_owned(),
            quality: quality(example.quality),
        })
    }
}
