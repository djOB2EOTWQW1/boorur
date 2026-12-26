//! Exclusive playback. IDs are unique per attempt, including retries.
pub type PlaybackId = u64;
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Context {
    Feed,
    Panel,
    Viewer,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum State {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
    Stopping,
    Ended,
    Error,
}
pub enum PlaybackEvent {
    Open(PlaybackId, Context),
    Ready(PlaybackId),
    Failed(PlaybackId),
    Ended(PlaybackId),
    Stopped(PlaybackId),
    Manual(bool),
    Background(bool),
    Revoke,
}
#[derive(Debug, PartialEq, Eq)]
pub enum PlaybackEffect {
    Start(PlaybackId),
    Stop(PlaybackId),
    Pause(PlaybackId, bool),
}
#[derive(Default)]
pub struct Playback {
    current: Option<(PlaybackId, Context)>,
    pending: Option<(PlaybackId, Context)>,
    state: State,
    manual: bool,
    background: bool,
}
impl Playback {
    pub fn state(&self) -> State {
        self.state
    }
    pub fn apply(&mut self, event: PlaybackEvent) -> Vec<PlaybackEffect> {
        use PlaybackEffect::*;
        use PlaybackEvent::*;
        let mut effects = vec![];
        let active = self.current.map(|v| v.0);
        match event {
            Open(id, context) => {
                if self
                    .pending
                    .or(self.current)
                    .is_some_and(|(_, c)| c > context)
                {
                    return effects;
                }
                self.pending = Some((id, context));
            }
            Revoke => self.pending = None,
            Stopped(id) if active == Some(id) && self.state == State::Stopping => {
                self.current = None;
                self.state = State::Idle;
            }
            _ if self.state == State::Stopping => return effects,
            Ready(id) if active == Some(id) && self.state == State::Loading => return self.sync(),
            Manual(value) => {
                self.manual = value;
                return self.sync_if_ready();
            }
            Background(value) => {
                self.background = value;
                return self.sync_if_ready();
            }
            Failed(id) if active == Some(id) => {
                self.state = State::Error;
                return effects;
            }
            Ended(id) if active == Some(id) => {
                self.state = State::Ended;
                return effects;
            }
            _ => return effects,
        }
        if let Some((id, _)) = self.current {
            if self.state != State::Stopping {
                self.state = State::Stopping;
                effects.push(Stop(id));
            }
        } else if let Some(next) = self.pending.take() {
            self.current = Some(next);
            self.manual = false;
            self.state = State::Loading;
            effects.push(Start(next.0));
        }
        effects
    }
    fn sync_if_ready(&mut self) -> Vec<PlaybackEffect> {
        if matches!(self.state, State::Paused | State::Playing) {
            self.sync()
        } else {
            vec![]
        }
    }
    fn sync(&mut self) -> Vec<PlaybackEffect> {
        let paused = self.manual || self.background;
        self.state = if paused {
            State::Paused
        } else {
            State::Playing
        };
        vec![PlaybackEffect::Pause(self.current.unwrap().0, paused)]
    }
}
