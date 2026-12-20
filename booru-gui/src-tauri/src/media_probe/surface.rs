use super::mpv::{Clocks, Player};
use gtk::glib::{self, ControlFlow, Propagation};
use gtk::prelude::*;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs::File;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tauri::WebviewWindow;

#[derive(Default)]
struct Playback {
    player: Option<Player>,
    // The sample is taken after libmpv reports a playback position.
    first: Option<f64>,
    opened: Option<Instant>,
    color: bool,
    muted: bool,
    paused: bool,
    focused: bool,
    error: Option<String>,
    size: (i32, i32),
    clocks: Clocks,
    gl_context: Option<gtk::gdk::GLContext>,
}

pub struct Surface {
    playback: Rc<RefCell<Playback>>,
    area: gtk::Widget,
    viewer: Option<gtk::ApplicationWindow>,
    panel: gtk::Box,
}

impl Surface {
    pub fn new(
        main: &WebviewWindow,
        gl: bool,
        detached: bool,
        source: File,
    ) -> Result<Self, String> {
        let panel = main.default_vbox().map_err(|error| error.to_string())?;
        let gtk_main = main.gtk_window().map_err(|error| error.to_string())?;
        let playback = Rc::new(RefCell::new(Playback {
            muted: true,
            ..Default::default()
        }));
        let frames = Rc::clone(&playback);
        let area: gtk::Widget = if gl {
            let area = gtk::GLArea::new();
            area.set_required_version(3, 2);
            area.set_auto_render(false);
            area.connect_render(move |area, _| {
                let mut playback = frames.borrow_mut();
                let (width, height) = physical_size(area);
                let Some(player) = &playback.player else {
                    return Propagation::Proceed;
                };
                if !valid_size(width, height) {
                    return Propagation::Stop;
                }
                let sample = !playback.color && playback.clocks.position.is_some();
                let result = player.draw_gl(width, height, sample);
                record_frame(&mut playback, width, height, result);
                Propagation::Stop
            });
            let playback = Rc::clone(&playback);
            area.connect_unrealize(move |_| {
                dispose_player(&mut playback.borrow_mut());
            });
            area.upcast()
        } else {
            let area = gtk::DrawingArea::new();
            area.connect_draw(move |area, cairo| {
                let (width, height) = physical_size(area);
                let mut playback = frames.borrow_mut();
                let Some(player) = &playback.player else {
                    return Propagation::Proceed;
                };
                if !valid_size(width, height) {
                    return Propagation::Stop;
                }
                let result = draw_software(
                    area,
                    cairo,
                    player,
                    width,
                    height,
                    playback.clocks.position.is_some(),
                );
                record_frame(&mut playback, width, height, result);
                Propagation::Stop
            });
            area.upcast()
        };
        area.set_size_request(if detached { 320 } else { 360 }, 220);
        area.set_can_focus(true);
        area.add_events(gtk::gdk::EventMask::BUTTON_PRESS_MASK);
        area.connect_button_press_event(|area, _| {
            area.grab_focus();
            Propagation::Proceed
        });
        let focused = Rc::clone(&playback);
        area.connect_has_focus_notify(move |area| focused.borrow_mut().focused = area.has_focus());
        let keys = Rc::clone(&playback);
        area.connect_key_press_event(move |_, key| {
            if key.keyval() != gtk::gdk::keys::constants::space {
                return Propagation::Proceed;
            }
            let mut playback = keys.borrow_mut();
            let paused = !playback.paused;
            if let Some(player) = &playback.player
                && player.switch(c"pause", paused).is_ok()
            {
                playback.paused = paused;
            }
            Propagation::Stop
        });

        let viewer = if detached {
            let app = gtk_main.application().ok_or("missing GTK application")?;
            let viewer = gtk::ApplicationWindow::new(&app);
            viewer.set_title("boorur media probe viewer");
            viewer.set_default_size(720, 440);
            viewer.add(&area);
            let player = Rc::clone(&playback);
            viewer.connect_delete_event(move |_, _| {
                dispose_player(&mut player.borrow_mut());
                Propagation::Proceed
            });
            let player = Rc::clone(&playback);
            viewer.connect_window_state_event(move |_, event| {
                if event
                    .new_window_state()
                    .contains(gtk::gdk::WindowState::ICONIFIED)
                {
                    let mut playback = player.borrow_mut();
                    if let Some(player) = &playback.player
                        && player.switch(c"pause", true).is_ok()
                    {
                        playback.paused = true;
                    }
                }
                Propagation::Proceed
            });
            viewer.show_all();
            Some(viewer)
        } else {
            panel.set_orientation(gtk::Orientation::Horizontal);
            panel.pack_end(&area, false, false, 0);
            area.show();
            None
        };
        let surface = Self {
            playback,
            area,
            viewer,
            panel,
        };
        let gl_context = if let Some(area) = surface.area.downcast_ref::<gtk::GLArea>() {
            area.make_current();
            if let Some(error) = area.error() {
                return Err(error.to_string());
            }
            let context = area.context().ok_or("missing GTK GL context")?;
            if gtk::gdk::GLContext::current().as_ref() != Some(&context) {
                return Err("GTK GL context is not current".into());
            }
            Some(context)
        } else {
            None
        };

        let mut player = Player::new()?;
        player.init_render(gl)?;
        let opened = Instant::now();
        player.open(source)?;
        let mut playback = surface.playback.borrow_mut();
        playback.opened = Some(opened);
        playback.gl_context = gl_context;
        playback.player = Some(player);
        drop(playback);

        let weak = surface.area.downgrade();
        let playback = Rc::downgrade(&surface.playback);
        glib::timeout_add_local(Duration::from_millis(16), move || {
            let Some((area, playback)) = weak.upgrade().zip(playback.upgrade()) else {
                return ControlFlow::Break;
            };
            {
                let mut playback = playback.borrow_mut();
                let Playback {
                    player,
                    clocks,
                    error,
                    ..
                } = &mut *playback;
                let Some(player) = player else {
                    return ControlFlow::Break;
                };
                if let Err(message) = player.poll(clocks) {
                    *error = Some(message);
                }
            }
            if let Some(gl_area) = area.downcast_ref::<gtk::GLArea>() {
                gl_area.queue_render();
            } else {
                area.queue_draw();
            }
            ControlFlow::Continue
        });
        Ok(surface)
    }

    pub fn action(&self, action: &str) -> Result<(), String> {
        let mut playback = self.playback.borrow_mut();
        let player = playback.player.as_ref().ok_or("no current player")?;
        match action {
            "pause" | "play" => {
                let paused = action == "pause";
                player.switch(c"pause", paused)?;
                playback.paused = paused;
            }
            "mute" | "unmute" => {
                let muted = action == "mute";
                player.switch(c"mute", muted)?;
                playback.muted = muted;
            }
            "seek" => player.command(&[c"seek", c"3", c"absolute+exact"])?,
            "focus" => {
                drop(playback);
                self.area.grab_focus();
            }
            "closeviewer" => {
                drop(playback);
                self.viewer.as_ref().ok_or("no detached viewer")?.close();
            }
            "resize" => {
                drop(playback);
                if let Some(viewer) = &self.viewer {
                    viewer.resize(960, 600);
                } else {
                    self.area.set_size_request(440, 300);
                }
            }
            _ => return Err("unknown playback action".into()),
        }
        Ok(())
    }

    pub fn stats(&self) -> Value {
        let playback = self.playback.borrow();
        let player = playback.player.as_ref();
        json!({
            "videoActive": player.is_some(),
            "firstMs": playback.first,
            "color": playback.color,
            "error": playback.error,
            "paused": playback.paused,
            "muted": playback.muted,
            "focused": playback.focused,
            "position": playback.clocks.position,
            "audioPts": playback.clocks.audio,
            "physicalSize": playback.size,
            "frameBytes": i64::from(playback.size.0) * i64::from(playback.size.1) * 4,
            "gtkScale": self.area.scale_factor()
        })
    }

    pub fn visible(&self) -> bool {
        self.area.is_mapped()
    }

    pub fn detached(&self) -> bool {
        self.viewer.is_some()
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        dispose_player(&mut self.playback.borrow_mut());
        if let Some(viewer) = &self.viewer {
            viewer.close();
        } else if self.area.parent().is_some() {
            self.panel.remove(&self.area);
        }
    }
}

fn dispose_player(playback: &mut Playback) {
    if playback.player.is_none() {
        return;
    }
    if let Some(context) = &playback.gl_context {
        context.make_current();
        if gtk::gdk::GLContext::current().as_ref() != Some(context) {
            // libmpv mandates the original current context for disposal. Exit
            // the isolated probe without running invalid GL cleanup or a core dump.
            eprintln!("media probe: lost OpenGL context during disposal");
            std::process::exit(2);
        }
    }
    playback.player.take();
    playback.gl_context.take();
}

fn physical_size(area: &impl IsA<gtk::Widget>) -> (i32, i32) {
    (
        area.allocated_width() * area.scale_factor(),
        area.allocated_height() * area.scale_factor(),
    )
}

fn valid_size(width: i32, height: i32) -> bool {
    width > 1 && height > 1 && i64::from(width) * i64::from(height) <= 3840 * 2160
}

fn record_frame(
    playback: &mut Playback,
    width: i32,
    height: i32,
    result: Result<Option<bool>, String>,
) {
    playback.size = (width, height);
    match result {
        Ok(Some(true)) => {
            playback.color = true;
            if playback.first.is_none() {
                playback.first = playback
                    .opened
                    .map(|at| at.elapsed().as_secs_f64() * 1000.0);
            }
        }
        Ok(_) => {}
        Err(error) => playback.error = Some(error),
    }
}

fn draw_software(
    area: &gtk::DrawingArea,
    cairo: &gtk::cairo::Context,
    player: &Player,
    width: i32,
    height: i32,
    has_video: bool,
) -> Result<Option<bool>, String> {
    let mut surface = gtk::cairo::ImageSurface::create(gtk::cairo::Format::Rgb24, width, height)
        .map_err(|error| error.to_string())?;
    let stride = surface.stride() as usize;
    let color = {
        let mut bytes = surface.data().map_err(|error| error.to_string())?;
        player.draw_sw(width, height, stride, &mut bytes)?;
        let center = height as usize / 2 * stride + width as usize / 2 * 4;
        let rgb = if cfg!(target_endian = "little") {
            center..center + 3
        } else {
            center + 1..center + 4
        };
        has_video.then(|| bytes[rgb].iter().any(|&value| value > 24))
    };
    let scale = f64::from(area.scale_factor());
    cairo.save().map_err(|error| error.to_string())?;
    cairo.scale(1.0 / scale, 1.0 / scale);
    let result = cairo
        .set_source_surface(&surface, 0.0, 0.0)
        .and_then(|()| cairo.paint());
    cairo.restore().map_err(|error| error.to_string())?;
    result.map_err(|error| error.to_string())?;
    Ok(color)
}
