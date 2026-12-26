use super::*;
use crate::playback::{Input, Transport, Update};
use booru_storage::PlaybackPreferences;
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bounds {
    pub feed: bool,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    viewport: i32,
}
impl Bounds {
    pub fn valid(self) -> bool {
        (1..=32768).contains(&self.viewport)
            && (0..self.viewport).contains(&self.x)
            && (0..32768).contains(&self.y)
            && (1..=self.viewport - self.x).contains(&self.width)
            && (1..=32768 - self.y).contains(&self.height)
    }
}
pub(super) fn attach(
    panel: &gtk::Box,
    area: &gtk::DrawingArea,
    b: Bounds,
) -> Option<Rc<std::cell::Cell<Bounds>>> {
    let child = panel.children().into_iter().next()?;
    let overlay = if let Some(existing) = child.downcast_ref::<gtk::Overlay>() {
        existing.clone()
    } else {
        let overlay = gtk::Overlay::new();
        panel.remove(&child);
        overlay.add(&child);
        panel.pack_start(&overlay, true, true, 0);
        overlay.show_all();
        overlay
    };
    let bounds = Rc::new(std::cell::Cell::new(b));
    let rect = bounds.clone();
    let weak = area.downgrade();
    let signal = overlay.connect_get_child_position(move |host, widget| {
        if weak.upgrade()?.upcast::<gtk::Widget>() != *widget {
            return None;
        }
        let b = rect.get();
        let scale = host.allocated_width() as f64 / b.viewport as f64;
        let px = |n: i32| (n as f64 * scale).round() as i32;
        Some(gdk::Rectangle::new(
            px(b.x),
            px(b.y),
            px(b.width).max(1),
            px(b.height).max(1),
        ))
    });
    let weak = overlay.downgrade();
    let signal = RefCell::new(Some(signal));
    area.connect_destroy(move |_| {
        if let Some(host) = weak.upgrade()
            && let Some(id) = signal.take()
        {
            host.disconnect(id)
        }
    });
    overlay.add_overlay(area);
    overlay.set_overlay_pass_through(area, b.feed);
    Some(bounds)
}
pub(crate) fn resize(owner: &Lease, b: Bounds) {
    ACTIVE.with_borrow(|slot| {
        if let Some(s) = slot
            .as_ref()
            .filter(|s| s.owner.same(owner) && owner.valid())
            && let Some(rect) = &s.bounds
        {
            rect.set(b);
            if let Some(parent) = s.area.parent() {
                parent.queue_resize();
            }
        }
    })
}
pub(crate) fn animated(b: &[u8]) -> bool {
    dimensions(b, None).is_none()
}
pub(crate) fn play(
    owner: &Lease,
    step: ViewerStep,
    input: Input,
    p: PlaybackPreferences,
    private: bool,
    paused: bool,
) {
    ACTIVE.with_borrow(|slot| {
        let Some(s) = slot
            .as_ref()
            .filter(|s| s.owner.same(owner) && owner.valid())
        else {
            return;
        };
        let mut c = s.canvas.borrow_mut();
        c.player.take();
        c.step = Some(step);
        c.details.clear();
        c.status.clear();
        let mut transport = Transport::start(input, owner.clone(), p, private, paused);
        if let Some((pos, paused)) = c.resume.take() {
            transport.controls.paused = paused;
            if pos > 0. {
                transport.controls.seek = Some(pos)
            }
        }
        c.player = Some(transport);
    });
}
pub(super) fn poll(
    area: &gtk::DrawingArea,
    model: &Rc<RefCell<Canvas>>,
    owner: Lease,
    top: &gtk::Window,
    tx: Sender<String>,
) {
    let model = Rc::downgrade(model);
    let wayland = area.display().type_().name() == "GdkWaylandDisplay";
    let top = top.downgrade();
    let weak = area.downgrade();
    gtk::glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
        use gtk::glib::ControlFlow::*;
        let (Some(model), Some(top), Some(area)) = (model.upgrade(), top.upgrade(), weak.upgrade())
        else {
            return Break;
        };
        if !owner.valid() {
            model.borrow_mut().player = None;
            return Break;
        }
        let mut c = model.borrow_mut();
        let Some(t) = c.player.as_mut() else {
            return Continue;
        };
        t.controls.background = !area.is_mapped()
            || t.minimize && wayland && !t.external && !top.is_active()
            || t.minimize
                && top
                    .window()
                    .is_some_and(|w| w.state().contains(gdk::WindowState::ICONIFIED));
        t.controls.width = area.allocated_width().clamp(2, 3840);
        t.controls.height = area.allocated_height().clamp(2, 2160);
        if t.volume_changed() {
            let _ = tx.try_send(format!("volume:{}", t.controls.volume));
        }
        t.flush();
        match t.updates.try_recv() {
            Ok(Update::Frame(f)) => {
                c.frame = Some(Pixbuf::from_mut_slice(
                    f.pixels,
                    Colorspace::Rgb,
                    f.alpha,
                    8,
                    f.width,
                    f.height,
                    f.stride,
                ));
                area.queue_draw();
            }
            Ok(Update::Time(v, d)) => {
                t.position = v;
                t.duration = d;
                if t.visible {
                    area.queue_draw()
                }
            }
            Ok(Update::Error(code)) => {
                c.player = None;
                drop(c);
                update(
                    &owner,
                    ViewerStep::Original,
                    Some(ViewerStep::Original),
                    Err(code.into()),
                );
            }
            Ok(Update::Finished) => {
                let external = t.external;
                c.player = None;
                if external {
                    let _ = tx.try_send("close".into());
                }
            }
            Err(_) => {}
        }
        Continue
    });
}
fn action(c: &mut crate::playback::Controls, name: &str, position: f64, duration: f64) -> bool {
    match name {
        "video.pause" => c.paused = !c.paused,
        "video.forward" | "video.back"
            if duration > 0. && duration.is_finite() && position.is_finite() =>
        {
            c.seek =
                Some((position + if name == "video.back" { -5. } else { 5. }).clamp(0., duration))
        }
        "video.louder" => c.volume = (c.volume + 5).min(100),
        "video.quieter" => c.volume = c.volume.saturating_sub(5),
        "video.mute" => c.mute = !c.mute,
        "video.slower" => c.speed = (c.speed - 0.1).max(0.5),
        "video.faster" => c.speed = (c.speed + 0.1).min(4.),
        "video.reset" => c.speed = 1.,
        _ => return false,
    }
    true
}
pub(super) fn key(
    t: &mut Transport,
    e: &gdk::EventKey,
    keys: &std::collections::BTreeMap<String, String>,
) -> bool {
    use gdk::keys::constants as k;
    if t.external
        || e.state().intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::MOD1_MASK
                | gdk::ModifierType::SUPER_MASK,
        )
    {
        return false;
    }
    let name = match e.keyval() {
        k::Tab => "Tab".to_string(),
        k::Left => "ArrowLeft".into(),
        k::Right => "ArrowRight".into(),
        k::Up => "ArrowUp".into(),
        k::Down => "ArrowDown".into(),
        k::BackSpace => "Backspace".into(),
        other => match other.to_unicode() {
            Some(c) => c.to_ascii_lowercase().to_string(),
            None => return false,
        },
    };
    let name = if e.state().contains(gdk::ModifierType::SHIFT_MASK) {
        format!("Shift+{name}")
    } else {
        name
    };
    let Some(id) = keys.get(&name) else {
        return false;
    };
    if id == "video.toggleControls" {
        t.visible = t.permanent || !t.visible;
        return true;
    }
    action(&mut t.controls, id, t.position, t.duration)
}
pub(super) fn draw(t: &Transport, area: &gtk::DrawingArea, cr: &gtk::cairo::Context) {
    if !t.visible || t.external {
        return;
    }
    let w = area.allocated_width() as f64;
    let y = area.allocated_height() as f64 - 62.;
    let c = t.controls;
    cr.set_source_rgb(0.114, 0.125, 0.141);
    cr.rectangle(0., y, w, 62.);
    let _ = cr.fill();
    cr.set_source_rgb(0.28, 0.30, 0.34);
    cr.rectangle(12., y + 10., w - 24., 4.);
    let _ = cr.fill();
    cr.set_source_rgb(0.52, 0.77, 0.97);
    if t.duration > 0. {
        cr.rectangle(
            12.,
            y + 10.,
            (w - 24.) * (t.position / t.duration).clamp(0., 1.),
            4.,
        );
        let _ = cr.fill();
    }
    cr.set_font_size((w / 32.).clamp(9., 15.));
    let clock = |s: f64| format!("{}:{:02}", s as u64 / 60, s as u64 % 60);
    for (i, label) in [
        if c.paused { "▶" } else { "Ⅱ" }.to_owned(),
        if c.repeat { "↻ ✓" } else { "↻" }.into(),
        format!("{} / {}", clock(t.position), clock(t.duration)),
        if c.mute {
            "M".into()
        } else {
            format!("{}%", c.volume)
        },
        format!("{:.1}×", c.speed),
    ]
    .iter()
    .enumerate()
    {
        let x = [0.06, 0.2, 0.44, 0.72, 0.9][i] * w;
        let width = cr
            .text_extents(label)
            .map(|t| t.width())
            .unwrap_or_default();
        cr.move_to(x - width / 2., y + 44.);
        let _ = cr.show_text(label);
    }
}
pub(super) fn click(t: &mut Transport, area: &gtk::DrawingArea, (x, y): Point) -> bool {
    let w = area.allocated_width() as f64;
    let y = y - area.allocated_height() as f64 + 62.;
    if !t.visible || t.external || y < 0. {
        return false;
    }
    let c = &mut t.controls;
    if y < 24. && w > 24. && t.duration > 0. {
        c.seek = Some(((x - 12.) / (w - 24.)).clamp(0., 1.) * t.duration);
    } else if x < w * 0.13 {
        c.paused = !c.paused
    } else if x < w * 0.28 {
        c.repeat = !c.repeat
    } else if x > w * 0.82 {
        c.speed = if c.speed >= 2. { 0.5 } else { c.speed + 0.25 }
    } else if x > w * 0.6 {
        c.mute = !c.mute
    }
    true
}
#[test]
fn playback_rejects_empty_or_outside_rectangles() {
    let b = Bounds {
        feed: true,
        x: 10,
        y: 15,
        width: 310,
        height: 120,
        viewport: 320,
    };
    assert!(b.valid());
    assert!(!Bounds { width: 311, ..b }.valid());
    assert!(!Bounds { y: -1, ..b }.valid());
}
#[test]
fn playback_uses_only_registered_binding_and_finite_seek() {
    let mut c = crate::playback::Controls {
        paused: false,
        background: false,
        mute: true,
        repeat: true,
        volume: 99,
        speed: 1.,
        seek: None,
        width: 640,
        height: 360,
    };
    assert!(action(&mut c, "video.louder", 0., 0.));
    assert_eq!(c.volume, 100);
    assert!(!action(&mut c, "video.forward", 0., 0.));
    assert!(action(&mut c, "video.forward", 8., 10.));
    assert_eq!(c.seek, Some(10.));
    assert!(!action(&mut c, "loadfile", 0., 0.));
}
