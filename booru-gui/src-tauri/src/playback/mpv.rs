//! Bindings for the subset of libmpv 2 used by the software renderer.
use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::ptr::{NonNull, null_mut};
#[cfg(test)]
use std::{fs::File, os::fd::AsRawFd};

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

const ERROR_OPTION_NOT_FOUND: c_int = -5;
const FORMAT_FLAG: c_int = 3;
const FORMAT_DOUBLE: c_int = 5;
const EVENT_SET_PROPERTY_REPLY: c_int = 4;
const EVENT_COMMAND_REPLY: c_int = 5;
const EVENT_END_FILE: c_int = 7;
const EVENT_PROPERTY_CHANGE: c_int = 22;
const OBSERVE_POSITION: u64 = 1;
const OBSERVE_DURATION: u64 = 2;
const OBSERVE_EOF: u64 = 3;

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
    pub duration: Option<f64>,
    pub ended: bool,
}

// A process-lifetime library keeps function pointers valid through teardown.
macro_rules! api {
 ($($name:ident:$ty:ty,)*)=>{
 struct Api { $($name:$ty,)* _library:libloading::Library }
 fn load()->Result<Api,String>{
 // SAFETY: only the system soname with client ABI 2 and signatures from client.h/render.h.
 unsafe{
 let lib=libloading::Library::new("libmpv.so.2").map_err(|_|"mpv_unavailable")?;
 let version=lib.get::<unsafe extern "C" fn()->libc::c_ulong>(b"mpv_client_api_version").map_err(|_|"mpv_abi")?;
 if version()>>16!=2{return Err("mpv_abi".into())}
 Ok(Api{$($name:*lib.get::<$ty>(stringify!($name).as_bytes()).map_err(|_|"mpv_abi")?,)* _library:lib})
 }
 }
 }
}
api! {
    mpv_stream_cb_add_ro: unsafe extern "C" fn(
        handle: *mut Handle,
        protocol: *const c_char,
        context: *mut c_void,
        open: unsafe extern "C" fn(*mut c_void, *mut c_char, *mut super::stream::Callbacks) -> c_int,
    ) -> c_int,
    mpv_create: unsafe extern "C" fn() -> *mut Handle,
    mpv_initialize: unsafe extern "C" fn(handle: *mut Handle) -> c_int,
    mpv_terminate_destroy: unsafe extern "C" fn(handle: *mut Handle),
    mpv_set_option_string: unsafe extern "C" fn(
        handle: *mut Handle,
        name: *const c_char,
        value: *const c_char,
    ) -> c_int,
    mpv_set_property_async: unsafe extern "C" fn(
        handle: *mut Handle,
        tag: u64,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int,
    mpv_observe_property: unsafe extern "C" fn(
        handle: *mut Handle,
        tag: u64,
        name: *const c_char,
        format: c_int,
    ) -> c_int,
    mpv_wait_event: unsafe extern "C" fn(handle: *mut Handle, timeout: c_double) -> *const Event,
    mpv_command_async: unsafe extern "C" fn(handle: *mut Handle, tag: u64, args: *const *const c_char) -> c_int,
    mpv_error_string: unsafe extern "C" fn(code: c_int) -> *const c_char,
    mpv_render_context_create: unsafe extern "C" fn(
        context: *mut *mut Render,
        handle: *mut Handle,
        params: *mut Param,
    ) -> c_int,
    mpv_render_context_render: unsafe extern "C" fn(context: *mut Render, params: *mut Param) -> c_int,
    mpv_render_context_free: unsafe extern "C" fn(context: *mut Render),
mpv_render_context_update:unsafe extern "C" fn(*mut Render)->u64,
}
static API: std::sync::OnceLock<Result<Api, String>> = std::sync::OnceLock::new();
pub(super) fn available() -> bool {
    API.get_or_init(load).is_ok()
}

fn api() -> &'static Api {
    API.get().unwrap().as_ref().unwrap()
}
fn check(code: c_int) -> Result<(), String> {
    if code >= 0 {
        return Ok(());
    }
    // libmpv returns a static error message. It carries no input URL or path.
    Err(unsafe { CStr::from_ptr((api().mpv_error_string)(code)) }
        .to_string_lossy()
        .into_owned())
}

pub struct Player {
    handle: NonNull<Handle>,
    render: Option<NonNull<Render>>,
    #[cfg(test)]
    source: Option<File>,
    stream: Option<super::Stream>,
}

impl Player {
    pub fn new(prefs: booru_storage::PlaybackPreferences) -> Result<Self, String> {
        API.get_or_init(load).as_ref().map_err(Clone::clone)?;
        let cache = CString::new(format!("{}MiB", prefs.cache)).unwrap();
        // The player and render context are owned by the playback thread.
        let handle = NonNull::new(unsafe { (api().mpv_create)() }).ok_or("mpv_create failed")?;
        let player = Self {
            handle,
            render: None,
            #[cfg(test)]
            source: None,
            stream: None,
        };
        for (name, value) in [
            (c"config", c"no"),
            (c"load-scripts", c"no"),
            (c"load-stats-overlay", c"no"),
            (c"drag-and-drop", c"no"),
            (c"ytdl", c"no"),
            (c"autoload-files", c"no"),
            (c"sub-auto", c"no"),
            (c"audio-file-auto", c"no"),
            (c"resume-playback", c"no"),
            (c"save-position-on-quit", c"no"),
            (c"cache", c"no"),
            (c"cache-on-disk", c"no"),
            (c"demuxer-max-bytes", cache.as_c_str()),
            (c"demuxer-max-back-bytes", c"0"),
            (c"hwdec", c"no"),
            (c"vo", c"libmpv"),
            (c"input-default-bindings", c"no"),
            (c"osc", c"no"),
            (c"audio-display", c"no"),
            (c"access-references", c"no"),
            (c"demuxer-lavf-o", c"protocol_whitelist=fd"),
            (c"demuxer", c"lavf"),
            (c"keep-open", c"yes"),
            (c"pause", c"yes"),
            (c"mute", c"yes"),
            (c"loop-file", c"inf"),
        ] {
            check(unsafe {
                (api().mpv_set_option_string)(handle.as_ptr(), name.as_ptr(), value.as_ptr())
            })?;
        }
        let disable = |name: &CStr| unsafe {
            (api().mpv_set_option_string)(handle.as_ptr(), name.as_ptr(), c"no".as_ptr())
        };
        let console = disable(c"load-console");
        if console == ERROR_OPTION_NOT_FOUND {
            check(disable(c"load-osd-console"))?;
        } else {
            check(console)?;
        }
        // mpv 0.37 has no controls for these later built-in features.
        for name in [
            c"load-select",
            c"load-positioning",
            c"load-commands",
            c"load-context-menu",
            c"input-builtin-drag-and-drop",
        ] {
            let result = disable(name);
            if result != ERROR_OPTION_NOT_FOUND {
                check(result)?;
            }
        }
        check(unsafe { (api().mpv_initialize)(handle.as_ptr()) })?;
        for (tag, name) in [
            (OBSERVE_POSITION, c"time-pos"),
            (OBSERVE_DURATION, c"duration"),
        ] {
            check(unsafe {
                (api().mpv_observe_property)(handle.as_ptr(), tag, name.as_ptr(), FORMAT_DOUBLE)
            })?;
        }
        check(unsafe {
            (api().mpv_observe_property)(
                handle.as_ptr(),
                OBSERVE_EOF,
                c"eof-reached".as_ptr(),
                FORMAT_FLAG,
            )
        })?;
        Ok(player)
    }

    pub fn init_render(&mut self) -> Result<(), String> {
        let mut params = [Param::text(1, c"sw"), Param::END];
        let mut context = null_mut();
        check(unsafe {
            (api().mpv_render_context_create)(
                &mut context,
                self.handle.as_ptr(),
                params.as_mut_ptr(),
            )
        })?;
        self.render = NonNull::new(context);
        self.render.ok_or("no render context".into()).map(|_| ())
    }

    #[cfg(test)]
    pub fn open(&mut self, input: File) -> Result<(), String> {
        // Holding this descriptor keeps the source stable for all libmpv reads.
        // The alias is used inside this process only and never sent to WebKit.
        let alias = CString::new(format!("/proc/self/fd/{}", input.as_raw_fd()))
            .map_err(|_| "invalid descriptor")?;
        self.command(&[c"loadfile", &alias, c"replace"])?;
        self.source = Some(input);
        Ok(())
    }

    pub fn open_stream(&mut self, input: super::Stream) -> Result<(), String> {
        use super::stream;
        // SAFETY: retain the context until after mpv_terminate_destroy.
        check(unsafe {
            (api().mpv_stream_cb_add_ro)(
                self.handle.as_ptr(),
                c"booru-stream".as_ptr(),
                input.context(),
                stream::open,
            )
        })?;
        self.stream = Some(input);
        self.command(&[c"loadfile", stream::URI, c"replace"])
    }

    pub fn command(&self, args: &[&CStr]) -> Result<(), String> {
        let argv: Vec<_> = args
            .iter()
            .map(|arg| arg.as_ptr())
            .chain([std::ptr::null()])
            .collect();
        check(unsafe { (api().mpv_command_async)(self.handle.as_ptr(), 0, argv.as_ptr()) })
    }

    pub fn switch(&self, name: &CStr, value: bool) -> Result<(), String> {
        let mut flag = c_int::from(value);
        check(unsafe {
            (api().mpv_set_property_async)(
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
            let event = unsafe { &*(api().mpv_wait_event)(self.handle.as_ptr(), 0.0) };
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
                        OBSERVE_DURATION => clocks.duration = value,
                        OBSERVE_EOF => {
                            clocks.ended = property.format == FORMAT_FLAG
                                && !property.data.is_null()
                                && unsafe { *property.data.cast::<c_int>() != 0 }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    pub fn dirty(&self) -> bool {
        self.render
            .is_some_and(|r| unsafe { (api().mpv_render_context_update)(r.as_ptr()) & 1 != 0 })
    }
    pub fn draw_sw(
        &self,
        width: i32,
        height: i32,
        mut stride: usize,
        pixels: &mut [u8],
    ) -> Result<(), String> {
        if !(1..=8192).contains(&width)
            || !(1..=8192).contains(&height)
            || stride != width as usize * 4
            || pixels.len() != stride * height as usize
        {
            return Err("frame_size".into());
        }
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
        check(unsafe { (api().mpv_render_context_render)(render.as_ptr(), params.as_mut_ptr()) })
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(stream) = &self.stream {
            stream.stop();
        }
        if let Some(render) = self.render {
            unsafe { (api().mpv_render_context_free)(render.as_ptr()) };
        }
        unsafe { (api().mpv_terminate_destroy)(self.handle.as_ptr()) };
    }
}
