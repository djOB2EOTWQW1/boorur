use booru_core::UnloadPolicy;
use std::time::Duration;

#[test]
fn timer_and_pressure_are_independent() {
    let mut p = UnloadPolicy::default();
    assert!(!p.due(Duration::from_secs(899), u64::MAX));
    assert!(p.due(Duration::from_secs(900), 0));
    p.memory_bytes = Some(100);
    assert!(p.due(Duration::ZERO, 101));
    assert!(!p.due(Duration::ZERO, 100));
    assert!(p.due(Duration::from_secs(900), 0));
    p.idle = None;
    assert!(!p.due(Duration::from_secs(900), 0));
    assert!(p.due(Duration::ZERO, 101));
    p.memory_bytes = None;
    assert!(!p.due(Duration::MAX, u64::MAX));
}
