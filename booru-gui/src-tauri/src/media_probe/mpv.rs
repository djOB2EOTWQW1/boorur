//! Bindings for the subset of libmpv 2 used by the Linux probe.
use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::ptr::{NonNull, null_mut};

type Handle = c_void;
type Render = c_void;

#[repr(C)]
struct Param {
    kind: c_int,
    value: *mut c_void,
}

impl Param {
    fn new<T>(kind: c_int, value: &mut T) -> Self {
        Self {
            kind,
            value: (value as *mut T).cast(),
        }
    }

    fn text(kind: c_int, value: &CStr) -> Self {
        Self {
            kind,
            value: value.as_ptr().cast_mut().cast(),
        }
    }

    const END: Self = Self {
        kind: 0,
        value: null_mut(),
    };
}

#[repr(C)]
struct GlInit {
    get_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    user: *mut c_void,
}

#[repr(C)]
struct Framebuffer {
    id: c_int,
    width: c_int,
    height: c_int,
    format: c_int,
}

const FORMAT_FLAG: c_int = 3;
const FORMAT_DOUBLE: c_int = 5;
const EVENT_SET_PROPERTY_REPLY: c_int = 4;
const EVENT_COMMAND_REPLY: c_int = 5;
const EVENT_END_FILE: c_int = 7;
const EVENT_PROPERTY_CHANGE: c_int = 22;
const OBSERVE_POSITION: u64 = 1;
const OBSERVE_AUDIO: u64 = 2;

#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    tag: u64,
    data: *mut c_void,
}

#[repr(C)]
struct Property {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[derive(Default)]
pub struct Clocks {
    pub position: Option<f64>,
    pub audio: Option<f64>,
}

#[link(name = "mpv")]
unsafe extern "C" {
    fn mpv_create() -> *mut Handle;
    fn mpv_initialize(handle: *mut Handle) -> c_int;
    fn mpv_terminate_destroy(handle: *mut Handle);
    fn mpv_set_option_string(
        handle: *mut Handle,
        name: *const c_char,
        value: *const c_char,
    ) -> c_int;
    fn mpv_set_property_async(
        handle: *mut Handle,
        tag: u64,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int;
    fn mpv_observe_property(
        handle: *mut Handle,
        tag: u64,
        name: *const c_char,
        format: c_int,
    ) -> c_int;
    fn mpv_wait_event(handle: *mut Handle, timeout: c_double) -> *const Event;
    fn mpv_command_async(handle: *mut Handle, tag: u64, args: *const *const c_char) -> c_int;
    fn mpv_error_string(code: c_int) -> *const c_char;
    fn mpv_render_context_create(
        context: *mut *mut Render,
        handle: *mut Handle,
        params: *mut Param,
    ) -> c_int;
    fn mpv_render_context_render(context: *mut Render, params: *mut Param) -> c_int;
    fn mpv_render_context_free(context: *mut Render);
}

#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetProcAddress(name: *const c_char) -> *mut c_void;
}

#[link(name = "GL")]
unsafe extern "C" {
    fn glGetIntegerv(name: u32, result: *mut c_int);
    fn glBindFramebuffer(target: u32, id: u32);
    fn glReadPixels(
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        format: u32,
        kind: u32,
        output: *mut c_void,
    );
}

unsafe extern "C" fn gl_address(_data: *mut c_void, name: *const c_char) -> *mut c_void {
    // EGL resolves entry points for the context GTK has made current.
    unsafe { eglGetProcAddress(name) }
}

fn check(code: c_int) -> Result<(), String> {
    if code >= 0 {
        return Ok(());
    }
    // libmpv returns a static error message. It carries no input URL or path.
    Err(unsafe { CStr::from_ptr(mpv_error_string(code)) }
        .to_string_lossy()
        .into_owned())
}

pub struct Player {
    handle: NonNull<Handle>,
    render: Option<NonNull<Render>>,
    source: Option<File>,
}

impl Player {
    pub fn new() -> Result<Self, String> {
        // The player and render context are owned by the GTK thread.
        let handle = NonNull::new(unsafe { mpv_create() }).ok_or("mpv_create failed")?;
        let player = Self {
            handle,
            render: None,
            source: None,
        };
        for (name, value) in [
            (c"config", c"no"),
            (c"load-scripts", c"no"),
            (c"load-console", c"no"),
            (c"load-select", c"no"),
            (c"load-positioning", c"no"),
            (c"load-stats-overlay", c"no"),
            (c"load-commands", c"no"),
            (c"load-context-menu", c"no"),
            (c"input-builtin-drag-and-drop", c"no"),
            (c"ytdl", c"no"),
            (c"autoload-files", c"no"),
            (c"sub-auto", c"no"),
            (c"audio-file-auto", c"no"),
            (c"resume-playback", c"no"),
            (c"save-position-on-quit", c"no"),
            (c"cache", c"no"),
            (c"cache-on-disk", c"no"),
            (c"demuxer-max-bytes", c"8MiB"),
            (c"demuxer-max-back-bytes", c"0"),
            (c"hwdec", c"no"),
            (c"vo", c"libmpv"),
            (c"input-default-bindings", c"no"),
            (c"osc", c"no"),
            (c"audio-display", c"no"),
            (c"ao", c"pulse"),
            (c"mute", c"yes"),
            (c"loop-file", c"inf"),
        ] {
            check(unsafe {
                mpv_set_option_string(handle.as_ptr(), name.as_ptr(), value.as_ptr())
            })?;
        }
        check(unsafe { mpv_initialize(handle.as_ptr()) })?;
        for (tag, name) in [
            (OBSERVE_POSITION, c"time-pos"),
            (OBSERVE_AUDIO, c"audio-pts"),
        ] {
            check(unsafe {
                mpv_observe_property(handle.as_ptr(), tag, name.as_ptr(), FORMAT_DOUBLE)
            })?;
        }
        Ok(player)
    }

    pub fn init_render(&mut self, gl: bool) -> Result<(), String> {
        let mut gl_init = GlInit {
            get_address: gl_address,
            user: null_mut(),
        };
        let mut params = [
            Param::text(1, if gl { c"opengl" } else { c"sw" }),
            if gl {
                Param::new(2, &mut gl_init)
            } else {
                Param::END
            },
            Param::END,
        ];
        let mut context = null_mut();
        check(unsafe {
            mpv_render_context_create(&mut context, self.handle.as_ptr(), params.as_mut_ptr())
        })?;
        self.render = NonNull::new(context);
        self.render.ok_or("no render context".into()).map(|_| ())
    }

    pub fn open(&mut self, input: File) -> Result<(), String> {
        // Holding this descriptor keeps the source stable for all libmpv reads.
        // The alias is used inside this process only and never sent to WebKit.
        let alias = CString::new(format!("/proc/self/fd/{}", input.as_raw_fd()))
            .map_err(|_| "invalid descriptor")?;
        self.command(&[c"loadfile", &alias, c"replace"])?;
        self.source = Some(input);
        Ok(())
    }

    pub fn command(&self, args: &[&CStr]) -> Result<(), String> {
        let argv: Vec<_> = args
            .iter()
            .map(|arg| arg.as_ptr())
            .chain([std::ptr::null()])
            .collect();
        check(unsafe { mpv_command_async(self.handle.as_ptr(), 0, argv.as_ptr()) })
    }

    pub fn switch(&self, name: &CStr, value: bool) -> Result<(), String> {
        let mut flag = c_int::from(value);
        check(unsafe {
            mpv_set_property_async(
                self.handle.as_ptr(),
                0,
                name.as_ptr(),
                FORMAT_FLAG,
                (&mut flag as *mut c_int).cast(),
            )
        })
    }

    pub fn poll(&self, clocks: &mut Clocks) -> Result<(), String> {
        loop {
            // Event data remains owned by libmpv until the next wait_event.
            let event = unsafe { &*mpv_wait_event(self.handle.as_ptr(), 0.0) };
            match event.id {
                0 => return Ok(()),
                EVENT_SET_PROPERTY_REPLY | EVENT_COMMAND_REPLY => check(event.error)?,
                EVENT_END_FILE if !event.data.is_null() => {
                    // The initial fields of mpv_event_end_file are two C ints.
                    let fields = unsafe { &*event.data.cast::<[c_int; 2]>() };
                    check(fields[1])?;
                }
                EVENT_PROPERTY_CHANGE if !event.data.is_null() => {
                    let property = unsafe { &*event.data.cast::<Property>() };
                    let value = if property.format == FORMAT_DOUBLE && !property.data.is_null() {
                        let value = unsafe { *property.data.cast::<c_double>() };
                        value.is_finite().then_some(value)
                    } else {
                        None
                    };
                    match event.tag {
                        OBSERVE_POSITION => clocks.position = value,
                        OBSERVE_AUDIO => clocks.audio = value,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    pub fn draw_gl(&self, width: i32, height: i32, sample: bool) -> Result<Option<bool>, String> {
        let mut framebuffer = Framebuffer {
            id: 0,
            width,
            height,
            format: 0,
        };
        // GL_DRAW_FRAMEBUFFER_BINDING. GTK binds its own framebuffer before render.
        unsafe { glGetIntegerv(0x8CA6, &mut framebuffer.id) };
        let mut flip = 1;
        let mut block = 0;
        self.draw(&mut [
            Param::new(3, &mut framebuffer),
            Param::new(4, &mut flip),
            Param::new(12, &mut block),
            Param::END,
        ])?;
        // libmpv leaves default GL bindings. GTK must composite its GLArea
        // attachment, and the diagnostic must read that same attachment.
        unsafe { glBindFramebuffer(0x8D40, framebuffer.id as u32) };
        Ok(sample.then(|| {
            let mut rgbx = [0_u8; 4];
            // GL_RGBA / GL_UNSIGNED_BYTE. Synthetic clips have a colored center.
            unsafe {
                glReadPixels(
                    width / 2,
                    height / 2,
                    1,
                    1,
                    0x1908,
                    0x1401,
                    rgbx.as_mut_ptr().cast(),
                )
            };
            rgbx[..3].iter().any(|&value| value > 24)
        }))
    }

    pub fn draw_sw(
        &self,
        width: i32,
        height: i32,
        mut stride: usize,
        pixels: &mut [u8],
    ) -> Result<(), String> {
        let mut size = [width, height];
        let mut block = 0;
        let format = if cfg!(target_endian = "little") {
            c"bgr0"
        } else {
            c"0rgb"
        };
        self.draw(&mut [
            Param::new(17, &mut size),
            Param::text(18, format),
            Param::new(19, &mut stride),
            Param {
                kind: 20,
                value: pixels.as_mut_ptr().cast(),
            },
            Param::new(12, &mut block),
            Param::END,
        ])
    }

    fn draw(&self, params: &mut [Param]) -> Result<(), String> {
        let render = self.render.ok_or("uninitialized renderer")?;
        check(unsafe { mpv_render_context_render(render.as_ptr(), params.as_mut_ptr()) })
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // The GTK caller makes the original GL context current before dropping.
        if let Some(render) = self.render {
            unsafe { mpv_render_context_free(render.as_ptr()) };
        }
        unsafe { mpv_terminate_destroy(self.handle.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libmpv_initializes_with_probe_options() {
        let mut player = Player::new().unwrap();
        player.init_render(false).unwrap();
    }
}
