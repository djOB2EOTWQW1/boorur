use booru_core::playback::{Context, Playback, PlaybackEffect::*, PlaybackEvent::*, State};
#[test]
fn rapid_switch_waits_for_stop_and_discards_late_eof() {
    let mut p = Playback::default();
    assert_eq!(p.apply(Open(1, Context::Panel)), [Start(1)]);
    assert_eq!(p.apply(Open(2, Context::Viewer)), [Stop(1)]);
    assert!(p.apply(Open(3, Context::Viewer)).is_empty());
    assert!(p.apply(Ended(1)).is_empty());
    assert_eq!(p.apply(Stopped(1)), [Start(3)]);
    assert!(p.apply(Ready(1)).is_empty());
    assert_eq!(p.state(), State::Loading);
    assert_eq!(p.apply(Ready(3)), [Pause(3, false)]);
    assert!(p.apply(Open(4, Context::Feed)).is_empty());
    assert_eq!(p.apply(Revoke), [Stop(3)]);
    assert!(p.apply(Stopped(3)).is_empty());
    assert_eq!(p.state(), State::Idle);
}
#[test]
fn pause_and_errors() {
    let mut p = Playback::default();
    p.apply(Open(1, Context::Viewer));
    p.apply(Background(true));
    assert_eq!(p.apply(Ready(1)), [Pause(1, true)]);
    p.apply(Manual(true));
    p.apply(Background(false));
    assert_eq!(p.state(), State::Paused);
    assert_eq!(p.apply(Manual(false)), [Pause(1, false)]);
    p.apply(Ended(1));
    assert_eq!(p.state(), State::Ended);
    p.apply(Failed(1));
    assert_eq!(p.state(), State::Error);
    assert_eq!(p.apply(Open(2, Context::Viewer)), [Stop(1)]);
}
