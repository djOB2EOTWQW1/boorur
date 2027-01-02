use super::*;
use crate::playback::{Input, Transport, Update};
use booru_storage::PlaybackPreferences;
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
        c.decoder_failed = None;
        let transport = Transport::start(input, owner.clone(), p, private, paused);
        c.player = Some(transport);
    });
}
pub(crate) fn configure(owner: &Lease, p: PlaybackPreferences) {
    ACTIVE.with_borrow(|slot| {
        if let Some(s) = slot
            .as_ref()
            .filter(|s| s.owner.same(owner) && owner.valid())
            && let Some(t) = &mut s.canvas.borrow_mut().player
        {
            t.controls.configure(p);
            t.minimize = p.minimize;
            t.permanent = p.controls;
            t.visible = true;
            t.visibility.last_input = std::time::Instant::now();
            t.flush();
            s.area.queue_draw();
        }
    })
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
            if !owner.media_valid() {
                model.borrow_mut().player = None;
            }
            return Break;
        }
        let mut c = model.borrow_mut();
        let Some(t) = c.player.as_mut() else {
            return Continue;
        };
        let visible = t
            .visibility
            .show(t.controls.paused || t.controls.seek.is_some(), t.permanent);
        if t.visible != visible {
            t.visible = visible;
            area.queue_draw();
        }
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
        // Drain pending frames and clock updates together on the GTK tick.
        for _ in 0..2 {
            let Some(t) = c.player.as_mut() else { break };
            match t.updates.try_recv() {
                Ok(Update::MovieFrame {
                    pixels,
                    width,
                    height,
                    stride,
                }) => {
                    if let Ok(surface) = gtk::cairo::ImageSurface::create_for_data(
                        pixels,
                        gtk::cairo::Format::Rgb24,
                        width,
                        height,
                        stride,
                    ) {
                        c.frame = Some(RenderedFrame::Movie(surface));
                        area.queue_draw();
                    }
                }
                Ok(Update::Frame(f)) => {
                    c.frame = Some(RenderedFrame::Image(Pixbuf::from_mut_slice(
                        f.pixels,
                        Colorspace::Rgb,
                        f.alpha,
                        8,
                        f.width,
                        f.height,
                        f.stride,
                    )));
                    area.queue_draw();
                }
                Ok(Update::Time(v, d)) => {
                    t.position = v;
                    t.duration = d;
                    if t.visible {
                        area.queue_draw()
                    }
                }
                Ok(Update::End) => {
                    t.controls.at_end();
                    area.queue_draw();
                }
                Ok(Update::Error(code)) => {
                    let step = c.step.unwrap_or(ViewerStep::Preview);
                    c.decoder_failed = Some(step);
                    c.player = None;
                    drop(c);
                    update(&owner, step, Some(step), Err(code.into()));
                    return Continue;
                }
                Ok(Update::Finished) => {
                    let external = t.external;
                    c.player = None;
                    if external {
                        let _ = tx.try_send("close".into());
                    }
                }
                Err(_) => break,
            }
        }
        Continue
    });
}
fn action(c: &mut crate::playback::Controls, name: &str, position: f64, duration: f64) -> bool {
    match name {
        "video.pause" => c.toggle(),
        "video.forward" | "video.back"
            if duration > 0. && duration.is_finite() && position.is_finite() =>
        {
            c.seek =
                Some((position + if name == "video.back" { -5. } else { 5. }).clamp(0., duration))
        }
        // The chord still belongs to the player before duration is known.
        "video.forward" | "video.back" => {}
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
pub(super) fn key(t: &mut Transport, id: &str) -> bool {
    if t.external {
        return false;
    }
    if id == "video.toggleControls" {
        t.visibility.keyboard = !t.visibility.keyboard;
        if !t.visibility.keyboard {
            t.visibility.last_input = std::time::Instant::now() - std::time::Duration::from_secs(3);
        }
        return true;
    }
    t.visibility.last_input = std::time::Instant::now();
    action(&mut t.controls, id, t.position, t.duration)
}
struct Strip {
    x: f64,
    y: f64,
    w: f64,
}
#[derive(Debug, PartialEq)]
enum Hit {
    Seek(f64),
    Volume(u8),
    Previous,
    Pause,
    Next,
    Mute,
    Repeat,
    Speed,
    Fullscreen,
    Surface,
}
impl Strip {
    fn fit(width: f64, height: f64) -> Self {
        let w = (width * 0.88).min(820.);
        Self {
            x: (width - w) * 0.5,
            w,
            y: (height - 72. - (height * 0.04).clamp(14., 56.)).max(0.),
        }
    }
    fn new(area: &gtk::DrawingArea) -> Self {
        Self::fit(
            area.allocated_width() as f64,
            area.allocated_height() as f64,
        )
    }
    fn hit(&self, x: f64, y: f64) -> Option<Hit> {
        let x = x - self.x;
        let y = y - self.y;
        let w = self.w;
        if !(0. ..=w).contains(&x) || !(0. ..=72.).contains(&y) || w < 150. {
            return None;
        }
        if y < 30. {
            return Some(Hit::Seek(((x - 17.) / (w - 34.)).clamp(0., 1.)));
        }
        let right = w - x;
        Some(if w >= 510. {
            if x < 45. {
                Hit::Previous
            } else if x < 85. {
                Hit::Pause
            } else if x < 125. {
                Hit::Next
            } else if right < 44. {
                Hit::Fullscreen
            } else if right < 84. {
                Hit::Repeat
            } else if right < 144. {
                Hit::Speed
            } else if right < 240. {
                Hit::Volume((((230. - right) / 80.).clamp(0., 1.) * 100.).round() as u8)
            } else if right < 276. {
                Hit::Mute
            } else {
                Hit::Surface
            }
        } else {
            match (x / w * 5.) as usize {
                0 => Hit::Pause,
                1 => Hit::Mute,
                2 => Hit::Speed,
                3 => Hit::Repeat,
                _ => Hit::Fullscreen,
            }
        })
    }
}
pub(super) fn draw(
    t: &Transport,
    area: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
    style: &super::NativeStyle,
) {
    let strip = Strip::new(area);
    let w = strip.w;
    if !t.visible || t.external || w < 150. {
        return;
    }
    let _ = cr.save();
    cr.translate(strip.x, strip.y);
    let c = t.controls;
    let rgb = |(r, g, b)| cr.set_source_rgb(r, g, b);
    let accent = || rgb(style.accent);
    let text = || rgb(style.text);
    let line = |x, y, x2, y2| {
        cr.move_to(x, y);
        cr.line_to(x2, y2);
        let _ = cr.stroke();
    };
    let bar = |x, y, width, ratio: f64| {
        let end = x + width * ratio.clamp(0., 1.);
        cr.set_source_rgb(0.29, 0.3, 0.34);
        cr.set_line_width(4.);
        line(x, y, x + width, y);
        accent();
        line(x, y, end, y);
        cr.arc(end, y, 6., 0., std::f64::consts::TAU);
        let _ = cr.fill();
    };
    rgb(style.surface);
    cr.rectangle(0., 0., w, 72.);
    let _ = cr.fill_preserve();
    cr.set_line_width(1.);
    cr.set_source_rgb(0.24, 0.26, 0.28);
    let _ = cr.stroke();
    bar(
        17.,
        17.,
        w - 34.,
        if t.duration > 0. {
            t.position / t.duration
        } else {
            0.
        },
    );
    text();
    cr.set_line_width(2.);
    cr.set_font_size(14.);
    let tri = |x: f64, sign: f64| {
        cr.move_to(x - 5. * sign, 40.);
        cr.line_to(x + 7. * sign, 48.);
        cr.line_to(x - 5. * sign, 56.);
        cr.close_path();
        let _ = cr.fill();
    };
    let (pause, mute, speed, repeat, full) = if w >= 510. {
        tri(29., -1.);
        line(20., 40., 20., 56.);
        tri(103., 1.);
        line(112., 40., 112., 56.);
        let clock = |s: f64| format!("{}:{:02}", s as u64 / 60, s as u64 % 60);
        cr.move_to(135., 53.);
        let _ = cr.show_text(&format!("{} / {}", clock(t.position), clock(t.duration)));
        bar(
            w - 230.,
            48.,
            80.,
            if c.mute {
                0.
            } else {
                f64::from(c.volume) / 100.
            },
        );
        text();
        cr.set_line_width(2.);
        (66., w - 257., w - 115., w - 64., w - 24.)
    } else {
        (w * 0.1, w * 0.3, w * 0.5, w * 0.7, w * 0.9)
    };
    if c.paused {
        tri(pause, 1.)
    } else {
        for dx in [-5., 1.] {
            cr.rectangle(pause + dx, 40., 4., 16.);
            let _ = cr.fill();
        }
    }
    cr.move_to(mute - 10., 45.);
    for (dx, dy) in [(-6., -3.), (0., -8.), (0., 8.), (-6., 3.), (-10., 3.)] {
        cr.line_to(mute + dx, 48. + dy);
    }
    cr.close_path();
    let _ = cr.fill();
    if c.mute {
        line(mute + 4., 45., mute + 10., 51.);
        line(mute + 10., 45., mute + 4., 51.);
    } else {
        cr.arc(mute, 48., 8., -0.8, 0.8);
        let _ = cr.stroke();
    }
    cr.move_to(speed - 15., 53.);
    let _ = cr.show_text(&format!("{:.1}×", c.speed));
    if c.repeat {
        accent()
    }
    for sign in [-1., 1.] {
        let y = 48. + sign * 6.;
        let x = repeat - sign * 8.;
        line(x, y, repeat + sign * 8., y);
        line(repeat + sign * 8., y, repeat + sign * 8., 48. - sign * 2.);
        line(x, y, x + sign * 4., y - sign * 4.);
    }
    text();
    for dx in [-1., 1.] {
        for dy in [-1., 1.] {
            line(full + 8. * dx, 48. + 8. * dy, full + 2. * dx, 48. + 8. * dy);
            line(full + 8. * dx, 48. + 8. * dy, full + 8. * dx, 48. + 2. * dy);
        }
    }
    let _ = cr.restore();
}
pub(super) fn pointer(t: &mut Transport, area: &gtk::DrawingArea, (x, y): Point) -> bool {
    t.visibility.last_input = std::time::Instant::now();
    t.visibility.keyboard = false;
    t.visibility.hover = !t.external && Strip::new(area).hit(x, y).is_some();
    t.visible = true;
    t.visibility.hover
}

pub(super) fn click(
    t: &mut Transport,
    area: &gtk::DrawingArea,
    (x, y): Point,
    tx: &Sender<String>,
    local: bool,
) -> bool {
    if !t.visible || t.external {
        return false;
    }
    let Some(hit) = Strip::new(area).hit(x, y) else {
        return false;
    };
    t.visibility.pressed = true;
    let c = &mut t.controls;
    match hit {
        Hit::Seek(f) if t.duration > 0. => c.seek = Some(f * t.duration),
        Hit::Volume(v) => {
            c.volume = v;
            c.mute = false
        }
        Hit::Pause => c.toggle(),
        Hit::Repeat => c.repeat = !c.repeat,
        Hit::Mute => c.mute = !c.mute,
        Hit::Speed => c.speed = if c.speed >= 2. { 0.5 } else { c.speed + 0.1 },
        Hit::Previous | Hit::Next => {
            let _ = tx.try_send(
                if hit == Hit::Previous {
                    "previous"
                } else {
                    "next"
                }
                .into(),
            );
        }
        Hit::Fullscreen if local => {
            let _ = tx.try_send("fullscreen".into());
        }
        Hit::Fullscreen => {
            if let Some(top) = area
                .toplevel()
                .and_then(|w| w.downcast::<gtk::Window>().ok())
            {
                if top
                    .window()
                    .is_some_and(|w| w.state().contains(gdk::WindowState::FULLSCREEN))
                {
                    top.unfullscreen()
                } else {
                    top.fullscreen()
                }
            }
        }
        _ => {}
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
        ended: false,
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
    assert!(action(&mut c, "video.forward", 0., 0.));
    assert!(c.seek.is_none());
    assert!(action(&mut c, "video.forward", 8., 10.));
    assert_eq!(c.seek, Some(10.));
    assert!(!action(&mut c, "loadfile", 0., 0.));
}
#[test]
fn playback_strip_follows_viewer_size() {
    let strip = Strip::fit(1200., 800.);
    assert_eq!((strip.x, strip.w, strip.y), (190., 820., 696.));
    assert_eq!(strip.hit(190. + 17., 712.), Some(Hit::Seek(0.)));
    assert_eq!(strip.hit(190. + 803., 712.), Some(Hit::Seek(1.)));
    assert_eq!(strip.hit(0., 0.), None);
    assert!(Strip::fit(300., 200.).w <= 300.);
}
