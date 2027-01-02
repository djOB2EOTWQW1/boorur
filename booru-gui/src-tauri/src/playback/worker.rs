use super::{animation, external::External, mpv};
use crate::{bridge::Lease, viewer_surface::Frame};
use booru_core::playback::{Context, Playback, PlaybackEvent as Event, State};
use booru_storage::PlaybackPreferences;
use std::{
    ffi::CString,
    fs::File,
    sync::{
        Mutex,
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};

pub enum Input {
    Movie(super::Stream),
    External(File),
    Animation(Vec<u8>),
}
pub enum Update {
    Frame(Frame),
    MovieFrame {
        pixels: Vec<u8>,
        width: i32,
        height: i32,
        stride: i32,
    },
    Time(f64, f64),
    Error(&'static str),
    Finished,
    End,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Controls {
    pub paused: bool,
    pub ended: bool,
    pub background: bool,
    pub mute: bool,
    pub repeat: bool,
    pub volume: u8,
    pub speed: f64,
    pub seek: Option<f64>,
    pub width: i32,
    pub height: i32,
}
impl Controls {
    pub fn configure(&mut self, p: PlaybackPreferences) {
        self.volume = p.volume;
        self.mute = p.mute;
        self.repeat = p.repeat;
    }
    pub fn at_end(&mut self) {
        self.ended = true;
        self.paused = true
    }
    pub fn toggle(&mut self) {
        if self.ended {
            self.ended = false;
            self.seek = Some(0.);
        }
        self.paused = !self.paused
    }
}
pub struct Visibility {
    pub last_input: Instant,
    pub hover: bool,
    pub pressed: bool,
    pub keyboard: bool,
}
impl Default for Visibility {
    fn default() -> Self {
        Self {
            last_input: Instant::now(),
            hover: false,
            pressed: false,
            keyboard: false,
        }
    }
}
impl Visibility {
    pub fn show(&self, paused: bool, permanent: bool) -> bool {
        permanent
            || paused
            || self.hover
            || self.pressed
            || self.keyboard
            || self.last_input.elapsed() < Duration::from_millis(2500)
    }
}
#[test]
fn transport_stays_visible_during_interaction() {
    let mut v = Visibility::default();
    assert!(v.show(false, false));
    v.last_input -= Duration::from_secs(3);
    assert!(!v.show(false, false));
    assert!(v.show(true, false));
    assert!(v.show(false, true));
    v.hover = true;
    assert!(v.show(false, false));
    v.hover = false;
    v.pressed = true;
    assert!(v.show(false, false));
    v.pressed = false;
    v.keyboard = true;
    assert!(v.show(false, false));
}

pub struct Transport {
    pub visibility: Visibility,
    pub controls: Controls,
    pub position: f64,
    pub duration: f64,
    pub visible: bool,
    pub external: bool,
    pub minimize: bool,
    pub permanent: bool,
    pub updates: Receiver<Update>,
    tx: SyncSender<Controls>,
    last: Option<Controls>,
}
impl Transport {
    pub fn start(
        input: Input,
        owner: Lease,
        p: PlaybackPreferences,
        private: bool,
        paused: bool,
    ) -> Self {
        let external = matches!(input, Input::External(_));
        let (send, updates) = mpsc::sync_channel(2);
        let (tx, rx) = mpsc::sync_channel(2);
        std::thread::spawn(move || {
            // Release the previous decoder and audio device before opening the next one.
            static EXCLUSIVE: Mutex<()> = Mutex::new(());
            let Ok(_lock) = EXCLUSIVE.lock() else { return };
            if !owner.media_valid() {
                return;
            }
            let mut run = Run {
                owner,
                send,
                rx,
                model: Playback::default(),
            };
            run.model.apply(Event::Open(1, Context::Viewer));
            #[cfg(feature = "bridge-offline")]
            eprintln!("BRIDGE_TEST worker start");
            let result = match input {
                Input::Animation(b) => run.animate(&b),
                Input::External(f) => run.external(f, private, p),
                Input::Movie(f) => run.movie(f, p),
            };
            run.model.apply(Event::Revoke);
            #[cfg(feature = "bridge-offline")]
            eprintln!("BRIDGE_TEST worker stop {:?}", result);
            let _ = run.send.send(match result {
                Ok(()) => Update::Finished,
                Err("closed" | "revoked") => Update::Finished,
                Err(e) => {
                    crate::diagnostics::event("ERROR", "video", "playback", e);
                    Update::Error(e)
                }
            });
        });
        Self {
            controls: Controls {
                paused,
                ended: false,
                background: false,
                mute: p.mute,
                repeat: p.repeat,
                volume: p.volume,
                speed: 1.,
                seek: None,
                width: 640,
                height: 360,
            },
            position: 0.,
            duration: 0.,
            visible: true,
            visibility: Default::default(),
            external,
            minimize: p.minimize,
            permanent: p.controls,
            updates,
            tx,
            last: None,
        }
    }
    pub fn volume_changed(&self) -> bool {
        self.last
            .is_some_and(|old| self.controls.volume != old.volume)
    }
    pub fn flush(&mut self) {
        if self.last != Some(self.controls) && self.tx.try_send(self.controls).is_ok() {
            self.controls.seek = None;
            self.last = Some(self.controls)
        }
    }
}
struct Run {
    owner: Lease,
    send: SyncSender<Update>,
    rx: Receiver<Controls>,
    model: Playback,
}
type Result<T> = std::result::Result<T, &'static str>;
impl Run {
    fn controls(&mut self, old: Option<Controls>) -> Result<Controls> {
        if !self.owner.media_valid() {
            return Err("revoked");
        }
        let mut c = match old {
            None => self.rx.recv().map_err(|_| "closed")?,
            Some(c) => match self.rx.try_recv() {
                Ok(next) => next,
                Err(mpsc::TryRecvError::Empty) => Controls { seek: None, ..c },
                Err(_) => return Err("closed"),
            },
        };
        if old.is_none() {
            self.model.apply(Event::Ready(1));
        }
        self.model.apply(Event::Manual(c.paused));
        self.model.apply(Event::Background(c.background));
        c.paused = self.model.state() == State::Paused;
        Ok(c)
    }
    fn external(&mut self, f: File, private: bool, p: PlaybackPreferences) -> Result<()> {
        if private {
            return Err("external_private");
        }
        let mut child = External::start(f, private, p).map_err(|_| "mpv_unavailable")?;
        let mut last = None;
        while child.running().map_err(|_| "external_failed")? {
            let c = self.controls(last)?;
            if last.is_none_or(|v| v.paused != c.paused) {
                child.pause(c.paused).map_err(|_| "external_failed")?;
            }
            last = Some(c);
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
    fn movie(&mut self, f: super::Stream, prefs: PlaybackPreferences) -> Result<()> {
        let mut p = mpv::Player::new(prefs).map_err(|_| "mpv_unavailable")?;
        p.init_render().map_err(|_| "mpv_render")?;
        p.open_stream(f).map_err(|_| "mpv_load")?;
        crate::diagnostics::event("DEBUG", "video", "playback", "stream_opened");
        let mut ready = false;
        let mut clocks = mpv::Clocks::default();
        let mut last = None;
        let mut tick = Instant::now();
        let start = tick;
        let mut ended = false;
        let mut pending = None;
        loop {
            let c = self.controls(last)?;
            let resize = last.is_none_or(|v| (v.width, v.height) != (c.width, c.height));
            if last != Some(c) {
                let set = |name: &std::ffi::CStr, value: String| {
                    p.command(&[c"set", name, &CString::new(value).unwrap()])
                        .map_err(|_| "mpv_control")
                };
                p.switch(c"mute", c.mute).map_err(|_| "mpv_mute")?;
                set(c"volume", c.volume.to_string())?;
                set(c"speed", c.speed.to_string())?;
                set(c"loop-file", if c.repeat { "inf" } else { "no" }.into())?;
                if let Some(t) = c.seek {
                    #[cfg(feature = "bridge-offline")]
                    eprintln!("BRIDGE_TEST seek {t:.2}");
                    p.command(&[
                        c"seek",
                        &CString::new(t.to_string()).unwrap(),
                        c"absolute+exact",
                    ])
                    .map_err(|_| "mpv_seek")?;
                }
                p.switch(c"pause", c.paused).map_err(|_| "mpv_pause")?;
                last = Some(Controls { seek: None, ..c });
            }
            p.poll(&mut clocks).map_err(|_| "mpv_decode")?;
            if !ready && clocks.position.is_some() {
                ready = true;
                #[cfg(feature = "bridge-offline")]
                eprintln!(
                    "BRIDGE_TEST ready duration={:?} paused={}",
                    clocks.duration, c.paused
                );
                crate::diagnostics::event("INFO", "video", "playback", "ready");
            }
            if clocks.ended && !ended && !c.repeat {
                self.send.send(Update::End).map_err(|_| "closed")?;
            }
            ended = clocks.ended;
            if clocks.position.is_none() && start.elapsed().as_secs() > 30 {
                return Err("mpv_timeout");
            }
            if p.dirty() || resize {
                let stride = c.width * 4;
                let mut pixels = vec![0; (stride * c.height) as usize];
                p.draw_sw(c.width, c.height, stride as usize, &mut pixels)
                    .map_err(|_| "mpv_draw")?;
                // libmpv already renders native-endian Cairo RGB24. Avoid
                // swizzling and copying every pixel through a GdkPixbuf.
                pending = Some(Update::MovieFrame {
                    pixels,
                    width: c.width,
                    height: c.height,
                    stride,
                });
            }
            // Keep the newest frame until GTK accepts it, including a final paused seek.
            if let Some(frame) = pending.take() {
                match self.send.try_send(frame) {
                    Ok(()) => (),
                    Err(mpsc::TrySendError::Full(frame)) => pending = Some(frame),
                    Err(mpsc::TrySendError::Disconnected(_)) => return Err("closed"),
                }
            }
            if tick.elapsed().as_millis() >= 150 {
                // Do not starve duration updates behind a continuous stream of frames.
                self.send
                    .send(Update::Time(
                        clocks.position.unwrap_or_default(),
                        clocks.duration.unwrap_or_default(),
                    ))
                    .map_err(|_| "closed")?;
                tick = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
    fn animate(&mut self, bytes: &[u8]) -> Result<()> {
        let mut c = self.controls(None)?;
        loop {
            let mut count = 0;
            for frame in animation::frames(bytes).ok_or("animation_decode")? {
                let frame = frame.map_err(|_| "animation_frame")?;
                let (n, d) = frame.delay().numer_denom_ms();
                let mut remaining = (n as f64 / d as f64).max(10.);
                let buf = frame.into_buffer();
                let (w, h) = (buf.width() as i32, buf.height() as i32);
                self.send
                    .send(Update::Frame(Frame {
                        pixels: buf.into_raw(),
                        width: w,
                        height: h,
                        stride: w * 4,
                        alpha: true,
                    }))
                    .map_err(|_| "closed")?;
                count += 1;
                while remaining > 0. {
                    c = self.controls(Some(c))?;
                    std::thread::sleep(Duration::from_millis(10));
                    if !c.paused {
                        remaining -= 10. * c.speed;
                    }
                }
            }
            if !c.repeat || count < 2 {
                return Ok(());
            }
        }
    }
}
#[test]
fn playback_live_preferences_and_eof() {
    let mut c = Controls {
        paused: false,
        ended: false,
        background: false,
        mute: false,
        repeat: true,
        volume: 22,
        speed: 1.,
        seek: None,
        width: 1,
        height: 1,
    };
    let p = PlaybackPreferences {
        volume: 32,
        mute: true,
        repeat: false,
        ..Default::default()
    };
    c.configure(p);
    assert!(c.mute && !c.repeat && c.volume == 32);
    c.at_end();
    assert!(c.paused);
    c.toggle();
    assert!(!c.paused && c.seek == Some(0.));
}
