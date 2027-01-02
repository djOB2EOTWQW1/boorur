//! Check the encoded canvas before invoking GDK. Its size-prepared signal may
//! arrive after the system decoder has allocated a full-size intermediate.
use gtk::gdk_pixbuf::PixbufLoader;
use gtk::prelude::*;

fn le(b: &[u8], i: usize) -> Option<u32> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?).into())
}
fn be(b: &[u8], i: usize) -> Option<u32> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?).into())
}
fn word(b: &[u8], i: usize) -> Option<[u8; 4]> {
    b.get(i..i + 4)?.try_into().ok()
}

fn jpeg(mut b: &[u8]) -> Option<(u32, u32)> {
    loop {
        b = b.strip_prefix(&[255])?;
        while b.first() == Some(&255) {
            b = &b[1..];
        }
        let marker = *b.first()?;
        b = &b[1..];
        let len = be(b, 0)? as usize;
        if len < 2 {
            return None;
        }
        let segment = b.get(..len)?;
        match marker {
            0xc0..=0xc2 => return Some((be(segment, 5)?, be(segment, 3)?)),
            0xe0..=0xef | 0xfe | 0xdb | 0xc4 | 0xdd => b = &b[len..],
            _ => return None,
        }
    }
}

fn webp(b: &[u8]) -> Option<(u32, u32)> {
    let len = u32::from_le_bytes(word(b, 4)?) as usize;
    let mut chunks = b.get(12..len.checked_add(8)?)?;
    let mut canvas = None;
    while !chunks.is_empty() {
        let n = u32::from_le_bytes(word(chunks, 4)?) as usize;
        let body = chunks.get(8..8usize.checked_add(n)?)?;
        let size = match chunks.get(..4)? {
            b"VP8X" if canvas.is_none() && n == 10 && body[0] & 2 == 0 => {
                canvas = Some((
                    1 + (u32::from_le_bytes(word(body, 4)?) & 0xffffff),
                    1 + (u32::from_le_bytes(word(body, 6)?) >> 8),
                ));
                None
            }
            b"VP8 " if body.get(3..6)? == [157, 1, 42] => {
                Some((le(body, 6)? & 16383, le(body, 8)? & 16383))
            }
            b"VP8L" if body.first() == Some(&47) => {
                let bits = u32::from_le_bytes(word(body, 1)?);
                Some((1 + (bits & 16383), 1 + ((bits >> 14) & 16383)))
            }
            b"ICCP" | b"ALPH" => None,
            _ => return None,
        };
        if let Some(size) = size {
            return canvas.is_none_or(|v| v == size).then_some(size);
        }
        chunks = chunks.get(8 + n + n % 2..)?;
    }
    None
}

pub(crate) fn gif_canvas(b: &[u8], multiple: bool) -> Option<(u32, u32)> {
    let size = (le(b, 6)?, le(b, 8)?);
    let palette = |flags: u8| {
        if flags & 128 == 0 {
            0
        } else {
            6usize << (flags & 7)
        }
    };
    let mut rest = b.get(13 + palette(*b.get(10)?)..)?;
    let mut frame = false;
    loop {
        match *rest.first()? {
            0x3b => return frame.then_some(size),
            0x21 => rest = rest.get(2..)?,
            0x2c if !frame || multiple => {
                if le(rest, 1)? + le(rest, 5)? > size.0 || le(rest, 3)? + le(rest, 7)? > size.1 {
                    return None;
                }
                frame = true;
                rest = rest.get(11 + palette(*rest.get(9)?)..)?;
            }
            _ => return None,
        }
        loop {
            let n = *rest.first()? as usize;
            rest = rest.get(1 + n..)?;
            if n == 0 {
                break;
            }
        }
    }
}

fn png(b: &[u8]) -> Option<(u32, u32)> {
    let size = (
        u32::from_be_bytes(word(b, 16)?),
        u32::from_be_bytes(word(b, 20)?),
    );
    let mut chunks = b.get(33..)?;
    loop {
        let n = u32::from_be_bytes(word(chunks, 0)?) as usize;
        match chunks.get(4..8)? {
            b"acTL" | b"fcTL" | b"fdAT" | b"IHDR" => return None,
            b"IDAT" => return Some(size),
            _ => chunks = chunks.get(n.checked_add(12)?..)?,
        }
    }
}

fn dimensions(b: &[u8], mime: Option<&str>) -> Option<(u32, u32)> {
    let kind = infer::get(b)?.mime_type();
    if mime.is_some_and(|s| {
        !s.eq_ignore_ascii_case(kind) && !s.eq_ignore_ascii_case("application/octet-stream")
    }) {
        return None;
    }
    let (w, h) = match kind {
        "image/jpeg" => jpeg(b.strip_prefix(&[255, 216])?)?,
        "image/png" if b.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") => png(b)?,
        "image/gif" => gif_canvas(b, false)?,
        "image/webp" if b.starts_with(b"RIFF") && b.get(8..12)? == b"WEBP" => webp(b)?,
        _ => return None,
    };
    (w > 0 && h > 0 && w.checked_mul(h)? <= 16_777_216).then_some((w, h))
}

pub(crate) struct Frame {
    pub pixels: Vec<u8>,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub alpha: bool,
}
pub(crate) fn decode(image: booru_core::ViewerImage) -> Option<Frame> {
    let expected = dimensions(&image.bytes, image.mime.as_deref())?;
    let loader = PixbufLoader::new();
    let result = loader.write(&image.bytes);
    loader.close().ok()?;
    result.ok()?;
    if !loader.animation()?.is_static_image() {
        return None;
    }
    let p = loader.pixbuf()?;
    if (p.width() as u32, p.height() as u32) != expected {
        return None;
    }
    let p = p.apply_embedded_orientation()?;
    Some(Frame {
        pixels: p.read_pixel_bytes().to_vec(),
        width: p.width(),
        height: p.height(),
        stride: p.rowstride(),
        alpha: p.has_alpha(),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_canvas_and_mime_before_decoding() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x10\0\0\0\x10\0".to_vec();
        png.extend([0; 9]);
        png.extend(b"\0\0\0\x01IDAT");
        assert_eq!(dimensions(&png, Some("image/png")), Some((4096, 4096)));
        assert_eq!(dimensions(&png, Some("image/jpeg")), None);
        png[23] = 1;
        assert_eq!(dimensions(&png, None), None);
        let webp = include_bytes!("bridge/samples/large-wide.webp");
        assert!(dimensions(webp, None).is_some());
        for len in 0..30 {
            assert!(dimensions(&webp[..len], None).is_none());
        }
    }
}

#[test]
fn decode_static_and_reject_corruption() {
    let data = include_bytes!("bridge/samples/large-wide.webp");
    let image = |bytes: &[u8]| booru_core::ViewerImage {
        bytes: bytes.to_vec(),
        mime: Some("image/webp".into()),
    };
    assert!(decode(image(&data[..64])).is_none());
    let frame = decode(image(data)).unwrap();
    assert_eq!((frame.width, frame.height), (768, 432));
    assert_eq!(frame.stride, frame.width * if frame.alpha { 4 } else { 3 });
    assert_eq!(frame.pixels.len(), (frame.stride * frame.height) as usize);
}
#[test]
fn pointer_zoom_is_anchored_and_pan_is_clamped() {
    let mut z = Zoom::default();
    z.layout((800., 500.), (1600., 1000.));
    assert_eq!(z.scale, 0.5);
    z.zoom(2., (300., 200.));
    assert_eq!(z.origin(), (-300., -200.));
    z.pan(900., -900.);
    assert_eq!(z.origin(), (0., -500.));
}

use crate::bridge::Lease;
use booru_core::ViewerStep;
use gtk::{
    gdk,
    gdk_pixbuf::{Colorspace, Pixbuf},
    glib::Propagation,
};
use std::{cell::RefCell, rc::Rc};
use tokio::sync::mpsc::Sender;
type Point = (f64, f64);
#[derive(Default, Copy, Clone, PartialEq)]
enum Mode {
    #[default]
    Fit,
    Width,
    Manual,
}
#[derive(Default, Copy, Clone)]
struct Zoom {
    mode: Mode,
    scale: f64,
    window: Point,
    image: Point,
    offset: Point,
}
impl Zoom {
    fn keyboard_zoom(&mut self, up: bool) {
        self.zoom(
            if up { 1.15 } else { 1. / 1.15 },
            (self.window.0 / 2., self.window.1 / 2.),
        )
    }

    fn layout(&mut self, window: Point, image: Point) {
        self.window = window;
        self.image = image;
        let width = window.0 / image.0;
        self.scale = match self.mode {
            Mode::Fit => width.min(window.1 / image.1),
            Mode::Width => width,
            Mode::Manual => self.scale,
        };
        self.pan(0., 0.);
    }
    fn origin(&self) -> Point {
        (
            (self.window.0 - self.image.0 * self.scale) / 2. + self.offset.0,
            (self.window.1 - self.image.1 * self.scale) / 2. + self.offset.1,
        )
    }
    fn pan(&mut self, x: f64, y: f64) {
        let clamp = |offset: f64, extent: f64| {
            let max = extent.max(0.) / 2.;
            offset.clamp(-max, max)
        };
        self.offset = (
            clamp(self.offset.0 + x, self.image.0 * self.scale - self.window.0),
            clamp(self.offset.1 + y, self.image.1 * self.scale - self.window.1),
        )
    }
    fn zoom(&mut self, factor: f64, at: Point) {
        if self.scale == 0. {
            return;
        }
        let next = (self.scale * factor).clamp(0.001, 128.);
        let k = next / self.scale;
        self.mode = Mode::Manual;
        self.scale = next;
        self.offset = (
            (self.offset.0 + self.window.0 / 2. - at.0) * k + at.0 - self.window.0 / 2.,
            (self.offset.1 + self.window.1 / 2. - at.1) * k + at.1 - self.window.1 / 2.,
        );
        self.pan(0., 0.);
    }
}
use crate::bridge::media::{Bounds, Item, Labels, Menu};
#[path = "playback/surface.rs"]
mod video;
pub(crate) use video::{animated, configure, play, resize};
#[derive(Clone)]
enum RenderedFrame {
    Image(Pixbuf),
    Movie(gtk::cairo::ImageSurface),
}

impl RenderedFrame {
    fn width(&self) -> i32 {
        match self {
            Self::Image(p) => p.width(),
            Self::Movie(s) => s.width(),
        }
    }
    fn height(&self) -> i32 {
        match self {
            Self::Image(p) => p.height(),
            Self::Movie(s) => s.height(),
        }
    }
}

struct Canvas {
    player: Option<crate::playback::Transport>,
    decoder_failed: Option<ViewerStep>,
    labels: Labels,
    details: String,
    expanded: bool,
    zoom: Zoom,
    frame: Option<RenderedFrame>,
    step: Option<ViewerStep>,
    drag: Option<Point>,
    pin: bool,
    style: NativeStyle,
    status: String,
}
struct Surface {
    bounds: Option<Rc<std::cell::Cell<Bounds>>>,
    owner: Lease,
    key: String,
    area: gtk::DrawingArea,
    hidden: Vec<gtk::Widget>,
    window: Option<gtk::Window>,
    delete: Option<gtk::glib::SignalHandlerId>,
    canvas: Rc<RefCell<Canvas>>,
    menu: gtk::Menu,
    hints: Vec<(gtk::MenuItem, String, String)>,
}
thread_local! {static ACTIVE:RefCell<Option<Surface>>=const{RefCell::new(None)};}
impl Drop for Surface {
    fn drop(&mut self) {
        self.canvas.borrow_mut().player = None;
        self.canvas.borrow_mut().frame = None;
        self.menu.popdown();
        self.area.hide();
        if let Some(window) = &self.window {
            if let Some(handler) = self.delete.take() {
                window.disconnect(handler);
            }
            window.close()
        }
        for child in &self.hidden {
            child.show();
            child.grab_focus();
        }
        if let Some(parent) = self
            .area
            .parent()
            .and_then(|w| w.downcast::<gtk::Container>().ok())
        {
            parent.remove(&self.area)
        }
    }
}
pub fn close(owner: &Lease) {
    ACTIVE.with_borrow_mut(|current| {
        if current
            .as_ref()
            .is_some_and(|s| s.owner.same(owner) || !s.owner.valid())
        {
            current.take();
        }
    });
}
pub fn preferences(owner: &Lease, prefs: booru_storage::ViewerPreferences, style: NativeStyle) {
    ACTIVE.with_borrow(|current| {
        if let Some(s) = current
            .as_ref()
            .filter(|s| owner.valid() && owner.same(&s.owner))
        {
            let mut c = s.canvas.borrow_mut();
            for (item, action, label) in &s.hints {
                item.set_label(&style.menu_label(action, label));
            }
            c.style = style;
            s.area.queue_draw();
            c.pin = prefs.pin;
        }
    });
}
fn retain_error(step: ViewerStep, failed: Option<ViewerStep>) -> bool {
    step == ViewerStep::Preview && failed.is_some_and(|s| s != ViewerStep::Preview)
}
pub fn update(
    owner: &Lease,
    step: ViewerStep,
    failed: Option<ViewerStep>,
    result: Result<Frame, String>,
) {
    ACTIVE.with_borrow(|current| {
        let Some(s) = current
            .as_ref()
            .filter(|s| owner.valid() && owner.same(&s.owner))
        else {
            return;
        };
        let mut c = s.canvas.borrow_mut();
        match result {
            Ok(f) => {
                if let Some(old) = &c.frame {
                    let ratio = old.width() as f64 / f.width as f64;
                    if c.zoom.mode == Mode::Manual {
                        c.zoom.scale *= ratio
                    }
                }
                c.player = None;
                c.decoder_failed = None;
                c.step = Some(step);
                if !retain_error(step, failed) {
                    c.status.clear();
                    c.details.clear();
                    c.expanded = false;
                }
                c.frame = Some(RenderedFrame::Image(Pixbuf::from_mut_slice(
                    f.pixels,
                    Colorspace::Rgb,
                    f.alpha,
                    8,
                    f.width,
                    f.height,
                    f.stride,
                )));
            }
            Err(reason) => {
                let l = &c.labels;
                let msg = match reason.as_str() {
                    "too_large" => &l.limit,
                    "decode" => &l.decode,
                    "missing" => &l.missing,
                    "missing_libmpv" => l.missing_libmpv.as_ref().unwrap_or(&l.failed),
                    "missing_external_mpv" => l.missing_external_mpv.as_ref().unwrap_or(&l.failed),
                    _ => &l.failed,
                };
                c.status = if reason == "missing" {
                    msg.clone()
                } else {
                    format!(
                        "{msg}    {} · {}    {} · {}    {} · {}",
                        c.style.hint("viewer.retry"),
                        l.retry,
                        c.style.hint("viewer.original"),
                        l.original,
                        c.style.hint("viewer.details"),
                        l.details
                    )
                };

                let stamp = gtk::glib::DateTime::now_local()
                    .and_then(|d| d.format("%F %T"))
                    .map(|d| d.to_string())
                    .unwrap_or_default();
                let source = if c.decoder_failed.is_some() {
                    "video"
                } else {
                    "viewer"
                };
                c.details = format!("{source} · {reason} · {stamp}");
            }
        }
        s.area.queue_draw();
    });
}
fn popup(
    items: Vec<Item>,
    tx: &Sender<String>,
    style: &NativeStyle,
    hints: &mut Vec<(gtk::MenuItem, String, String)>,
) -> gtk::Menu {
    let root = gtk::Menu::new();
    let mut previous = 0;
    let mut parents = std::collections::HashMap::new();
    for row in items {
        if row.group != previous {
            root.append(&gtk::SeparatorMenuItem::new());
            previous = row.group;
        }
        let menu = if row.parent.is_empty() {
            &root
        } else {
            parents.entry(row.parent.clone()).or_insert_with(|| {
                let item = gtk::MenuItem::with_label(&row.parent);
                let menu = gtk::Menu::new();
                item.set_submenu(Some(&menu));
                root.append(&item);
                menu
            })
        };
        let item = gtk::MenuItem::with_label(&style.menu_label(&row.action, &row.label));
        hints.push((item.clone(), row.action.clone(), row.label));
        item.set_tooltip_text(row.reason.as_deref());
        item.set_sensitive(row.enabled);
        let send = tx.clone();
        item.connect_activate(move |_| {
            let _ = send.try_send(row.action.clone());
        });
        menu.append(&item);
    }
    root.show_all();
    root
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    main: &tauri::WebviewWindow,
    owner: Lease,
    key: String,
    detached: bool,
    (prefs, style): (booru_storage::ViewerPreferences, NativeStyle),
    config: Menu,
    tx: Sender<String>,
    bounds: Option<Bounds>,
) -> Option<Option<ViewerStep>> {
    let (Ok(panel), Ok(host)) = (main.default_vbox(), main.gtk_window()) else {
        return None;
    };
    let local = key.starts_with("local:");
    let mut previous_window = None;
    let mut frame = None;
    let mut reused = None;
    let mut transfer = None;
    let mut zoom = Zoom::default();
    let mut pin = prefs.pin;
    ACTIVE.with_borrow_mut(|current| {
        if let Some(mut old) = current.take()
            && owner.replaces(&old.owner)
        {
            if detached && let Some(win) = old.window.take() {
                if let Some(handler) = old.delete.take() {
                    win.disconnect(handler)
                }
                previous_window = Some(win);
            }
            let mut c = old.canvas.borrow_mut();
            if old.key == key && c.details.is_empty() {
                frame = c.frame.take();
                transfer = c.player.take();
                reused = c.step;
            }
            pin = c.pin;
            if pin || old.key == key {
                zoom = c.zoom
            }
        }
    });
    let area = gtk::DrawingArea::new();
    area.set_can_focus(true);
    area.add_events(
        gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK
            | gdk::EventMask::ENTER_NOTIFY_MASK
            | gdk::EventMask::LEAVE_NOTIFY_MASK
            | gdk::EventMask::POINTER_MOTION_MASK
            | gdk::EventMask::SCROLL_MASK
            | gdk::EventMask::SMOOTH_SCROLL_MASK,
    );
    let mut window = None;
    let mut delete = None;
    let mut hidden = vec![];
    let mut rect = None;
    let top: gtk::Window = if let Some(b) = bounds {
        rect = Some(video::attach(&panel, &area, b)?);
        host.upcast()
    } else if detached {
        let win = previous_window.unwrap_or_else(|| {
            let win = gtk::Window::new(gtk::WindowType::Toplevel);
            win.set_title("boorur");
            win.set_default_size(1000, 700);
            win
        });
        win.add(&area);
        let send = tx.clone();
        let valid = owner.clone();
        delete = Some(win.connect_delete_event(move |_, _| {
            if valid.valid() {
                let _ = send.try_send("close".into());
                Propagation::Stop
            } else {
                Propagation::Proceed
            }
        }));
        window = Some(win.clone());
        win
    } else {
        for child in panel.children() {
            if child.is_visible() {
                child.hide();
                hidden.push(child)
            }
        }
        panel.pack_start(&area, true, true, 0);
        host.upcast()
    };
    let canvas = Rc::new(RefCell::new(Canvas {
        player: transfer,
        decoder_failed: None,
        zoom,
        pin,
        style,
        frame,
        step: reused,
        drag: None,
        status: if reused.is_some() {
            String::new()
        } else {
            config.text.loading.clone()
        },
        labels: config.text,
        details: String::new(),
        expanded: false,
    }));
    let model = canvas.clone();
    let valid = owner.clone();
    area.connect_draw(move |area, cr| {
        let (r, g, b) = model.borrow().style.background;
        cr.set_source_rgb(r, g, b);
        let _ = cr.paint();
        if !valid.valid() {
            return Propagation::Stop;
        }
        let mut c = model.borrow_mut();
        if let Some(frame) = c.frame.clone() {
            #[cfg(feature = "bridge-offline")]
            if std::env::var_os("BOORU_SETTINGS_REPORT").is_some() {
                eprintln!(
                    "BRIDGE_TEST native FRAME {} {} {}",
                    detached,
                    frame.width(),
                    frame.height()
                );
            }
            c.zoom.layout(
                (
                    area.allocated_width() as f64,
                    area.allocated_height() as f64,
                ),
                (frame.width() as f64, frame.height() as f64),
            );
            let (x, y) = c.zoom.origin();
            let _ = cr.save();
            cr.translate(x, y);
            cr.scale(c.zoom.scale, c.zoom.scale);
            match &frame {
                RenderedFrame::Image(image) => cr.set_source_pixbuf(image, 0., 0.),
                RenderedFrame::Movie(surface) => {
                    let _ = cr.set_source_surface(surface, 0., 0.);
                }
            }
            let _ = cr.paint();
            let _ = cr.restore();
        }
        if let Some(t) = &c.player {
            video::draw(t, area, cr, &c.style);
        }
        if !c.status.is_empty() {
            let (r, g, b) = c.style.surface;
            cr.set_source_rgb(r, g, b);
            cr.rectangle(
                0.,
                0.,
                area.allocated_width() as f64,
                if c.expanded { 62. } else { 36. },
            );
            let _ = cr.fill();
            let (r, g, b) = c.style.text;
            cr.set_source_rgb(r, g, b);
            cr.set_font_size(15.);
            cr.move_to(14., 23.);
            let _ = cr.show_text(&c.status);
            if c.expanded {
                cr.move_to(14., 48.);
                let _ = cr.show_text(&format!("{} · Ctrl+C", c.details));
            }
        }
        Propagation::Stop
    });
    let mut hints = vec![];
    let menu = popup(config.items, &tx, &canvas.borrow().style, &mut hints);
    let model = canvas.clone();
    let context = menu.clone();
    let click = tx.clone();
    area.connect_button_press_event(move |area, e| {
        area.grab_focus();
        let strip = model
            .borrow_mut()
            .player
            .as_mut()
            .is_some_and(|t| video::pointer(t, area, e.position()));
        if e.button() == 1 && e.event_type() == gdk::EventType::DoubleButtonPress {
            if !strip {
                let _ = click.try_send(if bounds.is_some() { "viewer" } else { "close" }.into());
            }
        } else if matches!(e.button(), 1 | 3)
            && model
                .borrow()
                .style
                .keys
                .get(&modified(
                    e.state(),
                    if e.button() == 3 {
                        "RightClick"
                    } else {
                        "Click"
                    },
                ))
                .is_some_and(|id| id == "viewer.menu")
        {
            context.popup_at_pointer(Some(e))
        } else if e.button() == 1 {
            let mut c = model.borrow_mut();
            if let Some(t) = &mut c.player
                && video::click(t, area, e.position(), &click, local)
            {
                area.queue_draw()
            } else if c
                .style
                .keys
                .get(&modified(e.state(), "Drag"))
                .is_some_and(|id| id == "viewer.pan")
            {
                c.drag = Some(e.position())
            }
        }
        Propagation::Stop
    });
    let model = canvas.clone();
    area.connect_button_release_event(move |_, _| {
        let mut c = model.borrow_mut();
        c.drag = None;
        if let Some(t) = &mut c.player {
            t.visibility.pressed = false;
            t.visibility.last_input = std::time::Instant::now();
        }
        Propagation::Stop
    });
    let model = canvas.clone();
    area.connect_enter_notify_event(move |area, e| {
        if let Some(t) = &mut model.borrow_mut().player {
            video::pointer(t, area, e.position());
            area.queue_draw();
        }
        Propagation::Proceed
    });
    let model = canvas.clone();
    area.connect_leave_notify_event(move |_, _| {
        if let Some(t) = &mut model.borrow_mut().player {
            t.visibility.hover = false;
        }
        Propagation::Proceed
    });
    let model = canvas.clone();
    area.connect_motion_notify_event(move |area, e| {
        let mut c = model.borrow_mut();
        if let Some(t) = &mut c.player {
            video::pointer(t, area, e.position());
            area.queue_draw();
        }
        if let Some((x, y)) = c.drag {
            let p = e.position();
            c.zoom.pan(p.0 - x, p.1 - y);
            c.drag = Some(p);
            area.queue_draw()
        }
        Propagation::Stop
    });
    let model = canvas.clone();
    let send = tx.clone();
    area.connect_scroll_event(move |area, e| {
        let up = match e.direction() {
            gdk::ScrollDirection::Up => true,
            gdk::ScrollDirection::Down => false,
            _ => {
                let y = e.delta().1;
                if y == 0. {
                    return Propagation::Stop;
                }
                y < 0.
            }
        };
        let mut c = model.borrow_mut();
        if let Some(t) = &mut c.player {
            video::pointer(t, area, e.position());
        }
        let key = modified(e.state(), if up { "WheelUp" } else { "WheelDown" });
        match c.style.keys.get(&key).map(String::as_str) {
            Some("viewer.previous") => {
                let _ = send.try_send("previous".into());
            }
            Some("viewer.next") => {
                let _ = send.try_send("next".into());
            }
            Some("viewer.zoomIn") => {
                c.zoom.zoom(1.15, e.position());
                area.queue_draw()
            }
            Some("viewer.zoomOut") => {
                c.zoom.zoom(1. / 1.15, e.position());
                area.queue_draw()
            }
            _ => (),
        }
        Propagation::Stop
    });
    let model = canvas.clone();
    let weak = top.downgrade();
    let context = menu.clone();
    video::poll(&area, &canvas, owner.clone(), &top, tx.clone());
    let held = Rc::new(RefCell::new(std::collections::BTreeSet::new()));
    let release = held.clone();
    area.connect_key_release_event(move |_, e| {
        release.borrow_mut().remove(&e.hardware_keycode());
        Propagation::Proceed
    });
    let reset = held.clone();
    area.connect_focus_out_event(move |_, _| {
        reset.borrow_mut().clear();
        Propagation::Proceed
    });
    area.connect_key_press_event(move |area, e| {
        let mut c = model.borrow_mut();
        if let Some(t) = &mut c.player {
            t.visibility.last_input = std::time::Instant::now();
        }
        let key = native_key(e);
        if c.expanded && key == "Ctrl+c" && !c.details.is_empty() {
            gtk::Clipboard::for_display(&area.display(), &gdk::SELECTION_CLIPBOARD)
                .set_text(&c.details);
            return Propagation::Stop;
        }
        let Canvas { player, style, .. } = &mut *c;
        let repeat = !held.borrow_mut().insert(e.hardware_keycode());
        if repeat
            && style
                .video
                .get(&key)
                .or_else(|| style.keys.get(&key))
                .is_some_and(|id| !repeatable(id))
        {
            return Propagation::Stop;
        }
        if let Some(t) = player
            && let Some(id) = style.video.get(&key)
            && video::key(t, id)
        {
            area.queue_draw();
            return Propagation::Stop;
        }
        let action = match style.keys.get(&key).cloned().unwrap_or_default().as_str() {
            "viewer.details" if !c.details.is_empty() => {
                c.expanded = !c.expanded;
                ""
            }
            "viewer.exit" if c.expanded => {
                c.expanded = false;
                ""
            }
            "viewer.exit" => "close",

            "viewer.previous" => "previous",
            "viewer.next" => "next",
            "viewer.original" if c.step != Some(ViewerStep::Original) => "original",
            "viewer.retry" if !c.details.is_empty() => match c.decoder_failed {
                Some(ViewerStep::Preview) => "retry_preview",
                Some(ViewerStep::Sample) => "retry_sample",
                Some(ViewerStep::Original) => "retry_original",
                None => "retry",
            },
            "viewer.bookmark" => "bookmark",
            "viewer.download" => "download",
            "viewer.fit" => {
                c.zoom = Zoom::default();
                ""
            }
            "viewer.actual" => {
                c.zoom.mode = Mode::Manual;
                c.zoom.scale = 1. / area.scale_factor() as f64;
                c.zoom.offset = (0., 0.);
                ""
            }
            "viewer.width" => {
                c.zoom.mode = Mode::Width;
                c.zoom.offset = (0., 0.);
                ""
            }
            id @ ("viewer.zoomIn" | "viewer.zoomOut") => {
                c.zoom.keyboard_zoom(id == "viewer.zoomIn");
                ""
            }
            "viewer.pin" => {
                c.pin = !c.pin;
                ""
            }
            "window.toggleFullscreen" if local => "fullscreen",
            "window.toggleFullscreen" => {
                if let Some(top) = weak.upgrade() {
                    if top
                        .window()
                        .is_some_and(|w| w.state().contains(gdk::WindowState::FULLSCREEN))
                    {
                        top.unfullscreen()
                    } else {
                        top.fullscreen()
                    }
                }
                ""
            }
            "viewer.menu" => {
                context.popup_at_widget(
                    area,
                    gdk::Gravity::Center,
                    gdk::Gravity::NorthWest,
                    Some(e),
                );
                ""
            }
            _ => return Propagation::Proceed,
        };
        if !action.is_empty() {
            let _ = tx.try_send(action.into());
        }
        area.queue_draw();
        Propagation::Stop
    });
    area.show();
    top.show();
    if bounds.is_none() {
        area.grab_focus();
    }
    ACTIVE.with_borrow_mut(|current| {
        *current = Some(Surface {
            bounds: rect,
            owner,
            key,
            area,
            hidden,
            window,
            delete,
            canvas,
            menu,
            hints,
        })
    });
    Some(reused)
}

#[test]
fn animation_is_rejected_before_decoder() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x10\0\0\0\x10\0".to_vec();
    png.extend([0; 9]);
    png.extend(b"\0\0\0\x08acTL");
    assert_eq!(dimensions(&png, None), None);
}
#[test]
fn successful_fallback_keeps_the_higher_quality_failure() {
    use booru_core::ViewerStep::*;
    assert!(retain_error(Preview, Some(Original)));
    assert!(retain_error(Preview, Some(Sample)));
    assert!(!retain_error(Original, None));
    assert!(!retain_error(Preview, None));
}

#[test]
fn remapped_native_controls_keep_modifiers_and_legacy_wheel() {
    let mut p = booru_storage::GuiPreferences::default();
    p.viewer.swap = true;
    p.personalization.profiles[0]
        .bindings
        .insert("video.forward".into(), vec!["Ctrl+j".into()]);
    let style = NativeStyle::new(&p);
    assert_eq!(style.video["Ctrl+j"], "video.forward");
    assert!(!style.video.contains_key("Shift+ArrowRight"));
    assert_eq!(style.keys["WheelUp"], "viewer.previous");
    assert_eq!(modified(gdk::ModifierType::CONTROL_MASK, "j"), "Ctrl+j");
}

type KeyMap = std::collections::BTreeMap<String, String>;
pub(crate) struct NativeStyle {
    keys: KeyMap,
    video: KeyMap,
    background: (f64, f64, f64),
    surface: (f64, f64, f64),
    text: (f64, f64, f64),
    accent: (f64, f64, f64),
}
impl NativeStyle {
    pub fn new(p: &booru_storage::GuiPreferences) -> Self {
        let v = &p.personalization;
        let profile = &v.profiles[v.active];
        let mut keys = profile.keys("viewer");
        keys.extend(
            profile
                .keys("global")
                .into_iter()
                .filter(|(_, id)| id == "window.toggleFullscreen"),
        );
        if p.viewer.swap {
            for (suffix, nav, zoom) in [("Up", "previous", "zoomIn"), ("Down", "next", "zoomOut")] {
                keys.insert(format!("Wheel{suffix}"), format!("viewer.{nav}"));
                keys.insert(format!("Ctrl+Wheel{suffix}"), format!("viewer.{zoom}"));
            }
        }
        let color = |token: usize, default| {
            v.selected
                .map(|index| {
                    let hex = &v.themes[index].colors[token];
                    let channel = |i: usize| {
                        f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap()) / 255.
                    };
                    (channel(1), channel(3), channel(5))
                })
                .unwrap_or(default)
        };
        Self {
            keys,
            video: profile.keys("video"),
            background: color(0, (0.06, 0.06, 0.06)),
            surface: color(1, (0.114, 0.125, 0.141)),
            text: color(3, (0.88, 0.9, 0.93)),
            accent: color(5, (0.52, 0.77, 0.97)),
        }
    }
    fn menu_label(&self, action: &str, label: &str) -> String {
        let id = match action {
            "download" => "viewer.download",
            "bookmark" => "viewer.bookmark",
            _ => return label.split('\t').next().unwrap_or_default().into(),
        };
        let base = label.split('\t').next().unwrap_or_default();
        let keys = self.hint(id);
        if keys.is_empty() {
            base.to_string()
        } else {
            format!("{base}\t{keys}")
        }
    }
    fn hint(&self, id: &str) -> String {
        self.keys
            .iter()
            .filter(|(_, v)| v.as_str() == id)
            .take(2)
            .map(|(k, _)| k.as_str())
            .collect::<Vec<_>>()
            .join(" / ")
    }
}
fn modified(state: gdk::ModifierType, k: &str) -> String {
    use gdk::ModifierType as M;
    let mut key = String::new();
    for (mask, label) in [
        (M::CONTROL_MASK, "Ctrl+"),
        (M::MOD1_MASK, "Alt+"),
        (M::SHIFT_MASK, "Shift+"),
        (M::SUPER_MASK, "Meta+"),
    ] {
        if state.contains(mask) && !(mask == M::SHIFT_MASK && k == "+") {
            key.push_str(label)
        }
    }
    key.push_str(k);
    key
}
fn native_key(e: &gdk::EventKey) -> String {
    use gdk::keys::constants as k;
    let key = e.keyval();
    let name = match key {
        k::Tab | k::ISO_Left_Tab => "Tab".into(),
        k::Left => "ArrowLeft".into(),
        k::Right => "ArrowRight".into(),
        k::Up => "ArrowUp".into(),
        k::Down => "ArrowDown".into(),
        k::Return | k::KP_Enter => "Enter".into(),
        k::BackSpace => "Backspace".into(),
        k::Page_Up => "PageUp".into(),
        k::Page_Down => "PageDown".into(),
        other => other
            .to_unicode()
            .filter(|c| !c.is_control())
            .map(|c| c.to_ascii_lowercase().to_string())
            .or_else(|| other.name().map(|n| n.to_string()))
            .unwrap_or_default(),
    };
    modified(e.state(), &name)
}
#[test]
fn keyboard_zoom_and_repeat() {
    let mut z = Zoom::default();
    z.layout((800., 600.), (800., 600.));
    z.keyboard_zoom(true);
    assert!(z.scale > 1.);
    assert_eq!(z.offset, (0., 0.));
    assert!(!repeatable("viewer.pin"));
    assert!(repeatable("video.forward"));
}

fn repeatable(id: &str) -> bool {
    matches!(
        id,
        "viewer.next"
            | "viewer.previous"
            | "viewer.zoomIn"
            | "viewer.zoomOut"
            | "video.back"
            | "video.forward"
            | "video.louder"
            | "video.quieter"
            | "video.slower"
            | "video.faster"
    )
}
#[test]
fn native_hints_follow_viewer_not_feed() {
    let mut p = booru_storage::GuiPreferences::default();
    p.personalization.profiles[0]
        .bindings
        .insert("viewer.download".into(), vec!["j".into()]);
    assert_eq!(
        NativeStyle::new(&p).menu_label("download", "Download\tCtrl+s"),
        "Download\tj"
    );
}
