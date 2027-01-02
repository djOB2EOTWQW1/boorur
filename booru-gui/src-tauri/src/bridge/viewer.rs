use super::super::Bridge;
use super::{
    Session, Subscription,
    dto::{Error, Event, Reply, Result},
};
use crate::bridge::{
    capabilities::{Availability, Capabilities},
    media::{Bounds, Menu},
};
use crate::playback::{self, Input};
use crate::viewer_surface as surface;
use booru_api::playback::Media;
use booru_core::{ViewerError, ViewerImage, ViewerRequest, ViewerStep};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tauri::{Manager, WebviewWindow};

#[derive(Clone)]
pub(crate) struct Lease(
    Arc<AtomicBool>,
    Option<std::sync::Weak<AtomicBool>>,
    Arc<AtomicBool>,
);
impl Lease {
    // Surface commands expire on every transition. Only an unchanged selection
    // can transfer the decoder, without a second request or a fresh audio device.
    pub(crate) fn media_valid(&self) -> bool {
        self.2.load(Ordering::Acquire)
    }

    pub(crate) fn valid(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    pub(crate) fn replaces(&self, other: &Self) -> bool {
        self.1
            .as_ref()
            .is_some_and(|prev| prev.ptr_eq(&Arc::downgrade(&other.0)))
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
pub(super) struct Owner {
    lease: Lease,
    task: Option<Subscription>,
    revision: u32,
    replacing: bool,
    transfer: bool,
    inline: Option<bool>,
    selection: String,
    detached: bool,
}
impl Drop for Owner {
    fn drop(&mut self) {
        if !self.transfer {
            self.lease.2.store(false, Ordering::Release)
        }
        self.lease.0.store(false, Ordering::Release);
        let lease = self.lease.clone();
        if !self.replacing {
            gtk::glib::idle_add_once(move || surface::close(&lease));
        }
    }
}

impl Session {
    pub(in crate::bridge) fn end_view(&mut self) {
        self.native = None
    }
    pub(super) fn end_bookmark_view(&mut self, token: &str) {
        if self
            .native
            .as_ref()
            .is_some_and(|owner| owner.selection == token)
        {
            self.end_view();
        }
    }

    pub(in crate::bridge) fn start_view(&mut self, key: &str) -> Result<Lease> {
        if key.starts_with("bookmark:") {
            self.live_bookmark(key)?;
        } else {
            let selected = self.downloadable(key)?;
            self.facade
                .session_bookmark_post(self.id()?, selected)
                .map_err(|_| Error::UnknownSelection)?;
        }
        Ok(self.claim_view(key))
    }

    pub(super) fn end_local_player(&mut self) {
        if self
            .native
            .as_ref()
            .is_some_and(|o| o.selection.starts_with("local:"))
        {
            self.end_view();
        }
    }

    fn claim_view(&mut self, key: &str) -> Lease {
        let lease = Lease(
            Arc::new(AtomicBool::new(true)),
            self.native.as_ref().map(|old| Arc::downgrade(&old.lease.0)),
            self.native
                .as_ref()
                .filter(|o| o.selection == key)
                .map(|o| o.lease.2.clone())
                .unwrap_or_else(|| Arc::new(AtomicBool::new(true))),
        );
        if let Some(old) = self.native.as_mut() {
            old.replacing = true;
            old.transfer = old.selection == key;
        }
        self.native = Some(Owner {
            revision: 0,
            replacing: false,
            transfer: false,
            inline: None,
            selection: key.to_owned(),
            detached: false,
            lease: lease.clone(),
            task: None,
        });
        lease
    }

    pub(super) fn update_viewer_preferences(
        &mut self,
        old: booru_storage::ViewerPreferences,
        prefs: &booru_storage::GuiPreferences,
    ) {
        let next = prefs.viewer;
        let Some(owner) = self.native.as_ref() else {
            return;
        };
        if old.quality != next.quality {
            let action = Event::ViewerAction {
                revision: owner.revision,
                selection: owner.selection.clone(),
                detached: owner.detached,
                action: "reload".into(),
            };
            self.end_view();
            if let Some(events) = &self.events {
                let _ = events.send(action);
            }
        } else {
            let style = surface::NativeStyle::new(prefs);
            let lease = owner.lease.clone();
            gtk::glib::idle_add_once(move || surface::preferences(&lease, next, style));
        }
    }

    pub(super) fn update_playback(
        &self,
        before: booru_storage::PlaybackPreferences,
        next: booru_storage::PlaybackPreferences,
    ) {
        if before == next {
            return;
        }
        if let Some(o) = &self.native {
            let lease = o.lease.clone();
            gtk::glib::idle_add_once(move || surface::configure(&lease, next));
        }
    }
    pub(super) fn check_inline(&mut self, visible: &[String], focus: Option<&str>) {
        if let Some(o) = &self.native
            && !o.selection.starts_with("local:")
            && let Some(feed) = o.inline
            && (!visible.contains(&o.selection)
                || if feed {
                    focus.is_some()
                } else {
                    focus != Some(o.selection.as_str())
                })
        {
            self.end_view();
        }
    }
    pub(super) fn inline_action(
        &mut self,
        key: String,
        revision: u32,
        bounds: Option<Bounds>,
    ) -> Result<Reply> {
        let o = self
            .native
            .as_ref()
            .filter(|o| o.selection == key && o.revision == revision && o.inline.is_some())
            .ok_or(Error::Stale)?;
        if let Some(b) = bounds {
            if !b.valid() || o.inline != Some(b.feed) {
                return Err(Error::InvalidArguments);
            }
            let lease = o.lease.clone();
            gtk::glib::idle_add_once(move || surface::resize(&lease, b));
        } else {
            self.end_view();
        }
        Ok(Reply::Done)
    }
    fn image(
        &self,
        key: &str,
        step: ViewerStep,
    ) -> Result<impl Future<Output = Option<std::result::Result<Media, ViewerError>>> + Send + use<>>
    {
        type Read = std::pin::Pin<
            Box<dyn Future<Output = Option<std::result::Result<Media, ViewerError>>> + Send>,
        >;
        let read = move |body| async move {
            if step != ViewerStep::Original {
                return step.read(body).await.map(Media::Image);
            }
            booru_api::playback::read(body).await
        };
        let request: Read = if key.starts_with("bookmark:") {
            let post = self.live_bookmark(key)?;
            let mut revoked = self.bookmark_lifetime(key)?;
            let future = self.facade.read_post_media(post, step, read);
            Box::pin(async move {
                tokio::select! {
                    biased;
                    _ = revoked.changed() => None,
                    result = future => matches!(revoked.has_changed(), Ok(false)).then_some(result),
                }
            })
        } else {
            let selected = self.downloadable(key)?;
            Box::pin(
                self.facade
                    .session_media(self.id()?, selected, step, read)
                    .map_err(|_| Error::Stale)?,
            )
        };
        let cached = if step == ViewerStep::Original {
            None
        } else {
            self.previews
                .lock()
                .unwrap()
                .cached(key, step == ViewerStep::Sample)
        };
        Ok(async move {
            if let Some(data) = cached {
                return Some(Ok(Media::Image(ViewerImage {
                    bytes: data.to_vec(),
                    mime: None,
                })));
            }
            request.await
        })
    }
}

pub(crate) fn failure(error: &ViewerError) -> String {
    match error {
        ViewerError::TooLarge => {
            crate::diagnostics::event("ERROR", "viewer", "load", "too_large");
            "too_large".into()
        }
        ViewerError::Invalid => {
            crate::diagnostics::event("ERROR", "viewer", "load", "invalid_data");
            "invalid_data".into()
        }
        ViewerError::Source(e) => {
            let d = e.diagnostic();
            crate::diagnostics::record(d);
            let mut text = format!("{} · {}", d.source(), d.code());
            if let Some(status) = d.status {
                text.push_str(&format!(" · HTTP {status}"));
            }
            if let Some(after) = d.retry_after {
                text.push_str(&format!(" · {} s", after.as_secs()));
            }
            text
        }
    }
}

async fn local_movie(
    window: WebviewWindow,
    scope: String,
    token: &str,
    menu: Menu,
    bounds: Bounds,
) -> Result<Reply> {
    if !bounds.valid() || bounds.feed || !menu.items.is_empty() {
        return Err(Error::InvalidArguments);
    }
    Capabilities::current().video.require()?;
    let bridge = window.state::<Bridge>();
    let media = bridge.with_client(&scope, |s| s.previews.lock().unwrap().local_movie(token))?;
    let stream = super::bookmarks::worker(move || {
        playback::Stream::local(media).map_err(|_| Error::FileChanged)
    })
    .await?;
    let key = format!("local:{token}");
    let revision = menu.revision;
    let (owner, prefs, mut playback, events) = bridge.with_client(&scope, |s| {
        s.previews.lock().unwrap().local_movie(token)?;
        let events = s.events.clone().ok_or(Error::Stale)?;
        let settings = s.preferences.snapshot().preferences;
        s.end_local_player();
        let owner = s.claim_view(&key);
        let view = s.native.as_mut().unwrap();
        view.inline = Some(false);
        view.revision = revision;
        Ok((
            owner,
            (settings.viewer, surface::NativeStyle::new(&settings)),
            settings.playback,
            events,
        ))
    })?;
    playback.external = false;
    playback.controls = true;
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(8);
    let (send, recv) = tokio::sync::oneshot::channel();
    let main = window.clone();
    let lease = owner.clone();
    let target = key.clone();
    window
        .run_on_main_thread(move || {
            let ok = lease.valid()
                && surface::show(
                    &main,
                    lease.clone(),
                    target,
                    false,
                    prefs,
                    menu,
                    tx,
                    Some(bounds),
                )
                .is_some();
            if ok {
                surface::play(
                    &lease,
                    ViewerStep::Original,
                    Input::Movie(stream),
                    playback,
                    false,
                    true,
                );
            }
            let _ = send.send(ok);
        })
        .map_err(|_| Error::Unavailable)?;
    let shown = recv.await.unwrap_or(false);
    bridge.with_client(&scope, |s| {
        let view = s
            .native
            .as_mut()
            .filter(|o| o.lease.same(&owner))
            .ok_or(Error::Stale)?;
        if !shown {
            s.end_view();
            return Err(Error::Unavailable);
        }
        view.task = Some(Subscription(tokio::spawn(async move {
            while let Some(action) = rx.recv().await {
                if !owner.valid() {
                    break;
                }
                if matches!(
                    action.as_str(),
                    "close" | "previous" | "next" | "viewer" | "fullscreen"
                ) {
                    let _ = events.send(Event::ViewerAction {
                        revision,
                        selection: key.clone(),
                        action,
                        detached: false,
                    });
                }
            }
        })));
        Ok(Reply::Done)
    })
}

static DECODE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

pub(in crate::bridge) async fn open(
    window: WebviewWindow,
    scope: String,
    key: String,
    detached: bool,
    menu: Menu,
    original: bool,
    bounds: Option<Bounds>,
) -> Result<Reply> {
    #[cfg(feature = "bridge-offline")]
    eprintln!(
        "BRIDGE_TEST open inline={} detached={}",
        bounds.is_some(),
        detached
    );
    if !menu.valid() {
        return Err(Error::InvalidArguments);
    }
    if let Some(token) = key.strip_prefix("local:") {
        return local_movie(
            window,
            scope,
            token,
            menu,
            bounds.ok_or(Error::InvalidArguments)?,
        )
        .await;
    }
    let revision = menu.revision;
    let bridge = window.state::<Bridge>();
    let caps = Capabilities::current();
    let (lease, prefs, events, mut plan, preview, playback, private, index, auto) = bridge
        .with_client(&scope, |s| {
            let settings = s.preferences.snapshot();
            let prefs = settings.preferences.viewer;
            let playback = settings.preferences.playback;
            let index = bounds.map_or(2, |b| if b.feed { 0 } else { 1 });
            if let Some(b) = bounds
                && (!b.valid()
                    || detached
                    || s.native.as_ref().is_some_and(|o| o.inline.is_none())
                    || !s.previews.lock().unwrap().contains(&key)
                    || if b.feed {
                        s.tab.focus.is_some() || original
                    } else {
                        s.tab.focus.as_ref() != Some(&key)
                    })
            {
                return Err(Error::AccessDenied);
            }
            let post = if key.starts_with("bookmark:") {
                s.live_bookmark(&key)?
            } else {
                s.downloadable(&key)?.post()
            };
            let kind = booru_api::playback::kind(post);
            let video_support = if playback.external {
                caps.external_player
            } else {
                caps.video
            };
            let autoplay_requested = automatic(kind, playback, index);
            let auto = autoplay_requested
                && (kind != Some(booru_core::MediaKind::Video)
                    || video_support == Availability::Available);
            if bounds.is_some() {
                if !autoplay_requested && !original {
                    return Err(Error::AccessDenied);
                }
                if kind == Some(booru_core::MediaKind::Video) {
                    if playback.external && s.tab.private {
                        return Err(Error::AccessDenied);
                    }
                    video_support.require()?;
                }
                if post.download_url().is_err() {
                    return Err(Error::MissingOriginalUrl);
                }
            }
            let plan = ViewerRequest::new(
                post,
                if original || auto {
                    booru_core::ViewerQuality::Original
                } else {
                    prefs.quality.into()
                },
            );
            let preview = ViewerStep::Preview.url(post).is_some();
            let events = s.events.clone().ok_or(Error::Stale)?;
            let owner = s.start_view(&key)?;
            if let Some(view) = &mut s.native {
                view.inline = bounds.map(|b| b.feed);
                view.revision = revision;
                view.detached = detached
            }
            Ok((
                owner,
                (prefs, surface::NativeStyle::new(&settings.preferences)),
                events,
                plan,
                preview,
                playback,
                s.tab.private,
                index,
                auto,
            ))
        })?;
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(8);
    let (send, recv) = tokio::sync::oneshot::channel();
    let main = window.clone();
    let owner = lease.clone();
    let target = key.clone();
    window
        .run_on_main_thread(move || {
            let ok = if owner.valid() {
                surface::show(&main, owner, target, detached, prefs, menu, tx, bounds)
            } else {
                None
            };
            let _ = send.send(ok);
        })
        .map_err(|_| Error::Unavailable)?;
    let reused = recv.await.ok().flatten().ok_or(Error::Unavailable)?;
    if let Some(step) = reused {
        plan.reuse(step)
    }
    let app = window.app_handle().clone();
    let client = scope.clone();
    let active = lease.clone();
    let task = Subscription(tokio::spawn(async move {
        let (control, mut commands) = tokio::sync::mpsc::channel::<String>(2);
        let valid = active.clone();
        let selection = key.clone();
        let handle = app.clone();
        let caller = client.clone();
        let _controls = Subscription(tokio::spawn(async move {
            while let Some(action) = rx.recv().await {
                if !valid.valid() {
                    break;
                }
                if let Some(volume) = action
                    .strip_prefix("volume:")
                    .and_then(|v| v.parse::<u8>().ok())
                    .filter(|v| *v <= 100)
                {
                    let _ = handle.state::<Bridge>().with_client(&caller, |s| {
                        let snapshot = s.preferences.snapshot();
                        if valid.valid()
                            && !s.tab.private
                            && snapshot.preferences.playback.remember
                            && snapshot.preferences.playback.volume != volume
                        {
                            s.preferences
                                .apply(snapshot.revision, |p| p.playback.volume = volume)
                                .map_err(|_| Error::Stale)?;
                            s.broadcast_preferences();
                        }
                        Ok(())
                    });
                    continue;
                }
                if action == "close" && selection.starts_with("bookmark:") {
                    let app = handle.clone();
                    let client = caller.clone();
                    let key = selection.clone();
                    // End the owner outside its own event task.
                    gtk::glib::idle_add_once(move || {
                        let _ = app.state::<Bridge>().with_client(&client, |s| {
                            s.end_bookmark_view(&key);
                            Ok(())
                        });
                    });
                    break;
                }
                if matches!(
                    action.as_str(),
                    "original" | "retry" | "retry_sample" | "retry_preview" | "retry_original"
                ) {
                    let _ = control.try_send(action);
                    continue;
                }
                let _ = events.send(Event::ViewerAction {
                    revision,
                    selection: selection.clone(),
                    action,
                    detached,
                });
            }
        }));
        let mut ready = reused.is_some();
        let mut explicit = original;
        let mut failed = None;
        let mut fallback = preview;
        let mut pending = None;
        loop {
            if !active.valid() {
                break;
            }
            if let Some(step) = pending.take().or_else(|| plan.next()) {
                if step == ViewerStep::Preview {
                    fallback = false
                }
                let request = app
                    .state::<Bridge>()
                    .with_client(&client, |s| s.image(&key, step));
                let Ok(request) = request else { break };
                let Some(image) = request.await else { break };
                let result = match image {
                    Ok(Media::Video(_))
                        if !playback.external && caps.video != Availability::Available =>
                    {
                        Err("missing_libmpv".into())
                    }
                    Ok(Media::Video(video)) if !playback.external => {
                        match playback::Stream::new(video, private) {
                            Err(_) => Err("stream_storage".into()),
                            Ok(stream) => {
                                let current = active.clone();
                                gtk::glib::idle_add_once(move || {
                                    surface::play(
                                        &current,
                                        step,
                                        Input::Movie(stream),
                                        playback,
                                        private,
                                        !explicit && !auto && !playback.video[index],
                                    )
                                });
                                ready = true;
                                failed = None;
                                continue;
                            }
                        }
                    }
                    Ok(Media::Video(_))
                        if explicit
                            && !private
                            && caps.external_player != Availability::Available =>
                    {
                        Err("missing_external_mpv".into())
                    }
                    Ok(Media::Video(video)) if explicit && !private => {
                        use std::io::Write;
                        let file = match tempfile::tempfile() {
                            Ok(mut file) => video
                                .receive(|part| {
                                    file.write_all(part).map_err(|_| ViewerError::Invalid)
                                })
                                .await
                                .map(|()| file),
                            Err(_) => Err(ViewerError::Invalid),
                        };
                        match file {
                            Ok(file) => {
                                let current = active.clone();
                                gtk::glib::idle_add_once(move || {
                                    surface::play(
                                        &current,
                                        step,
                                        Input::External(file),
                                        playback,
                                        private,
                                        false,
                                    )
                                });
                                ready = true;
                                failed = None;
                                continue;
                            }
                            Err(e) => Err(failure(&e)),
                        }
                    }
                    Ok(Media::Video(_)) => Err(if private && explicit {
                        "external_private".into()
                    } else {
                        "external_explicit_only".into()
                    }),
                    Ok(Media::Image(image))
                        if playback::animation::candidate(&image.bytes)
                            && surface::animated(&image.bytes) =>
                    {
                        let current = active.clone();
                        gtk::glib::idle_add_once(move || {
                            surface::play(
                                &current,
                                step,
                                Input::Animation(image.bytes),
                                playback,
                                private,
                                !explicit && !playback.animation[index],
                            )
                        });
                        ready = true;
                        failed = None;
                        continue;
                    }
                    Ok(Media::Image(image)) => {
                        let Ok(permit) = DECODE.acquire().await else {
                            break;
                        };
                        if !active.valid() {
                            break;
                        }
                        tokio::task::spawn_blocking(move || {
                            let _permit = permit;
                            surface::decode(image)
                        })
                        .await
                        .ok()
                        .flatten()
                        .ok_or_else(|| {
                            let rendition = match step {
                                ViewerStep::Original => "original",
                                ViewerStep::Sample => "sample",
                                ViewerStep::Preview => "preview",
                            };
                            crate::diagnostics::event("ERROR", "viewer", rendition, "image_decode");
                            "decode".to_owned()
                        })
                    }
                    Err(e) => Err(failure(&e)),
                };
                if result.is_ok() {
                    ready = true;
                    if step != ViewerStep::Preview {
                        failed = None;
                    }
                } else if step != ViewerStep::Preview || failed.is_none() {
                    failed = Some(step)
                }
                let current = active.clone();
                gtk::glib::idle_add_once(move || surface::update(&current, step, failed, result));
                continue;
            }
            if !ready && fallback {
                pending = Some(ViewerStep::Preview);
                continue;
            }
            if !ready && failed.is_none() {
                let current = active.clone();
                gtk::glib::idle_add_once(move || {
                    surface::update(&current, ViewerStep::Preview, None, Err("missing".into()))
                });
            }
            let Some(action) = commands.recv().await else {
                break;
            };
            if !active.valid() {
                break;
            }
            match action.as_str() {
                "original" => {
                    explicit = true;
                    plan.request_original();
                }
                name => pending = retry_step(name, failed.take()),
            }
        }
    }));
    bridge.with_client(&scope, |s| {
        let owner = s
            .native
            .as_mut()
            .filter(|o| o.lease.same(&lease))
            .ok_or(Error::Stale)?;
        owner.task = Some(task);
        Ok(Reply::Done)
    })
}

#[test]
fn viewer_failure_keeps_safe_diagnostics() {
    let error = failure(&ViewerError::Source(booru_core::OriginalError::HttpStatus(
        429,
    )));
    assert!(error.contains("rate_limited") && error.contains("429"));
}
#[test]
fn playback_automatic_sources() {
    use booru_core::MediaKind::*;
    let mut prefs = booru_storage::PlaybackPreferences::default();
    assert!(!automatic(None, prefs, 1));
    assert!(automatic(Some(Video), prefs, 1));
    assert!(!automatic(Some(Video), prefs, 0));
    prefs.external = true;
    assert!(!automatic(Some(Video), prefs, 2));
    assert!(automatic(Some(Animation), prefs, 2));
}
fn automatic(
    kind: Option<booru_core::MediaKind>,
    p: booru_storage::PlaybackPreferences,
    i: usize,
) -> bool {
    match kind {
        Some(booru_core::MediaKind::Video) => p.video[i] && !p.external,
        Some(booru_core::MediaKind::Animation) => p.animation[i],
        _ => false,
    }
}
#[test]
fn playback_retry_stays_on_failed_rendition() {
    assert_eq!(retry_step("retry_preview", None), Some(ViewerStep::Preview));
    assert_eq!(retry_step("retry_sample", None), Some(ViewerStep::Sample));
    assert_eq!(retry_step("retry", None), None);
}

fn retry_step(name: &str, failed: Option<ViewerStep>) -> Option<ViewerStep> {
    match name {
        "retry_preview" => Some(ViewerStep::Preview),
        "retry_sample" => Some(ViewerStep::Sample),
        "retry_original" => Some(ViewerStep::Original),
        _ => failed,
    }
}

#[test]
#[ignore = "requires a synthetic fast-start 45s MP4 over 64 MiB"]
fn playback_large_local_seek_and_resume() {
    use crate::playback::{Stream, Transport, Update};
    use std::time::{Duration, Instant};
    let path = std::path::PathBuf::from(std::env::var("BOORU_TEST_CLIP").unwrap());
    let file = std::fs::File::open(&path).unwrap();
    let media = booru_storage::LocalMediaFile::capture(path, &file).unwrap();
    assert!(media.size > 64 << 20);
    let stream = Stream::local(media).unwrap();
    let owner = Lease(
        Arc::new(AtomicBool::new(true)),
        None,
        Arc::new(AtomicBool::new(true)),
    );
    let mut t = Transport::start(Input::Movie(stream), owner, Default::default(), false, true);
    t.controls.width = 1280;
    t.controls.height = 720;
    t.controls.mute = true;
    t.flush();
    let start = Instant::now();
    let mut seek = false;
    let mut playing = false;
    let mut frames = 0;
    let mut last = None;
    let mut max_gap = Duration::ZERO;
    loop {
        assert!(start.elapsed().as_secs() < 15);
        match t.updates.recv_timeout(Duration::from_secs(4)).unwrap() {
            Update::Error(e) => panic!("{e}"),
            Update::MovieFrame { .. } if playing => {
                frames += 1;
                if let Some(previous) = last.replace(Instant::now()) {
                    max_gap = max_gap.max(previous.elapsed());
                }
            }
            Update::Time(pos, len) if len > 44. => {
                if !seek {
                    seek = true;
                    t.controls.seek = Some(38.);
                    t.flush();
                } else if !playing && (pos - 38.).abs() < 0.2 {
                    playing = true;
                    t.controls.toggle();
                    t.flush();
                } else if playing && pos >= 42. {
                    eprintln!("1280x720 frames={frames} max_gap={max_gap:?} position={pos}");
                    assert!(frames > 0);
                    break;
                }
            }
            _ => (),
        }
    }
}
