//! Seekable anonymous file fed by the existing anonymous HTTP transport.
use booru_api::playback::Video;
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    fs::File,
    os::unix::fs::FileExt,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

pub(super) const URI: &CStr = c"booru-stream://original";
const FAILED: i64 = -1;
const UNSUPPORTED: i64 = -18;

#[derive(Default)]
struct Buffer {
    available: usize,
    finished: bool,
    failed: bool,
}

pub(super) struct Shared {
    file: File,
    private: Option<Mutex<super::spool::Private>>,
    demand: AtomicUsize,
    resume: tokio::sync::Notify,
    buffer: Mutex<Buffer>,
    changed: Condvar,
    size: Option<u64>,
    local: Option<booru_storage::LocalMediaFile>,
    stopped: AtomicBool,
}

impl Shared {
    fn request(&self, position: usize) {
        self.demand.store(position, Ordering::Release);
        self.resume.notify_one();
    }

    async fn pace(&self, written: usize) {
        const AHEAD: usize = 8 << 20;
        while written.saturating_sub(self.demand.load(Ordering::Acquire)) >= AHEAD
            && !self.stopped.load(Ordering::Acquire)
        {
            self.resume.notified().await;
        }
    }
}

pub struct Stream {
    shared: Arc<Shared>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Stream {
    pub fn local(media: booru_storage::LocalMediaFile) -> std::io::Result<Self> {
        let file = media.open_matching()?;
        let size = usize::try_from(media.size).map_err(|_| std::io::ErrorKind::InvalidData)?;
        Ok(Self {
            shared: Arc::new(Shared {
                file,
                buffer: Mutex::new(Buffer {
                    available: size,
                    finished: true,
                    failed: false,
                }),
                changed: Condvar::new(),
                size: Some(media.size),
                local: Some(media),
                private: None,
                demand: AtomicUsize::new(0),
                resume: tokio::sync::Notify::new(),
                stopped: AtomicBool::new(false),
            }),
            task: None,
        })
    }

    pub fn new(video: Video, private: bool) -> std::io::Result<Self> {
        // /tmp is often tmpfs. Prefer disk-backed scratch space for large videos.
        let file = tempfile::tempfile_in("/var/tmp").or_else(|_| tempfile::tempfile())?;
        let private = private
            .then(super::spool::Private::new)
            .transpose()?
            .map(Mutex::new);
        let shared = Arc::new(Shared {
            file,
            buffer: Mutex::default(),
            changed: Condvar::new(),
            size: video.content_length(),
            local: None,
            private,
            demand: AtomicUsize::new(0),
            resume: tokio::sync::Notify::new(),
            stopped: AtomicBool::new(false),
        });
        let writer = shared.clone();
        let task = tokio::spawn(async move {
            let mut offset = 0;
            let result = video
                .receive_paced(
                    |part| {
                        if writer.stopped.load(Ordering::Acquire) {
                            return Err(booru_core::ViewerError::Invalid);
                        }
                        // Publish only completed writes. Readers never hold the
                        // condition-variable lock across filesystem operations.
                        if let Some(spool) = &writer.private {
                            spool.lock().unwrap().append(&writer.file, part)
                        } else {
                            writer.file.write_all_at(part, offset)
                        }
                        .map_err(|_| booru_core::ViewerError::Invalid)?;
                        offset += part.len() as u64;
                        writer.buffer.lock().unwrap().available = offset as usize;
                        writer.changed.notify_all();
                        Ok(())
                    },
                    |written| writer.pace(written),
                )
                .await;
            if let Err(error) = &result {
                match error {
                    booru_core::ViewerError::Source(e) => {
                        crate::diagnostics::record(e.diagnostic());
                    }
                    booru_core::ViewerError::TooLarge => {
                        crate::diagnostics::event("ERROR", "video", "stream", "too_large");
                    }
                    booru_core::ViewerError::Invalid => {
                        crate::diagnostics::event("ERROR", "video", "stream", "invalid_data");
                    }
                }
            }
            let mut buffer = writer.buffer.lock().unwrap();
            buffer.finished = true;
            buffer.failed = result.is_err();
            writer.changed.notify_all();
        });
        Ok(Self {
            shared,
            task: Some(task),
        })
    }

    pub(super) fn context(&self) -> *mut c_void {
        Arc::as_ptr(&self.shared).cast_mut().cast()
    }

    pub(super) fn stop(&self) {
        // Synchronize with the wait predicate so cancellation cannot miss a wake-up.
        let _buffer = self.shared.buffer.lock().unwrap();
        self.shared.stopped.store(true, Ordering::Release);
        self.shared.changed.notify_all();
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Reader {
    shared: Arc<Shared>,
    offset: AtomicUsize,
}

#[repr(C)]
pub(super) struct Callbacks {
    cookie: *mut c_void,
    read: unsafe extern "C" fn(*mut c_void, *mut c_char, u64) -> i64,
    seek: unsafe extern "C" fn(*mut c_void, i64) -> i64,
    size: unsafe extern "C" fn(*mut c_void) -> i64,
    close: unsafe extern "C" fn(*mut c_void),
    cancel: unsafe extern "C" fn(*mut c_void),
}

pub(super) unsafe extern "C" fn open(
    context: *mut c_void,
    uri: *mut c_char,
    callbacks: *mut Callbacks,
) -> c_int {
    // SAFETY: libmpv passes a valid URI and output struct. Player retains the
    // context Arc until after mpv_terminate_destroy has joined the callbacks.
    unsafe {
        if CStr::from_ptr(uri) != URI {
            return -13; // MPV_ERROR_LOADING_FAILED
        }
        let shared = context.cast::<Shared>();
        Arc::increment_strong_count(shared);
        let reader = Box::new(Reader {
            shared: Arc::from_raw(shared),
            offset: AtomicUsize::new(0),
        });
        callbacks.write(Callbacks {
            cookie: Box::into_raw(reader).cast(),
            read,
            seek,
            size,
            close,
            cancel,
        });
    }
    0
}

unsafe extern "C" fn read(cookie: *mut c_void, dest: *mut c_char, len: u64) -> i64 {
    // SAFETY: the cookie stays valid until libmpv has closed the stream.
    let reader = unsafe { &*cookie.cast::<Reader>() };
    let shared = &reader.shared;
    let offset = reader.offset.load(Ordering::Relaxed);
    shared.request(offset);
    let available = |b: &mut Buffer| {
        offset >= b.available && !b.finished && !shared.stopped.load(Ordering::Acquire)
    };
    let b = shared
        .changed
        .wait_while(shared.buffer.lock().unwrap(), available)
        .unwrap();
    if b.failed || shared.stopped.load(Ordering::Acquire) {
        return FAILED;
    }
    let count = b.available.saturating_sub(offset).min(len as usize);
    drop(b);
    if count > 0 {
        // SAFETY: libmpv supplies a writable destination of at least len bytes.
        // pread initializes the returned prefix without sharing a seek cursor.
        use std::os::fd::AsRawFd;
        let n = if let Some(spool) = &shared.private {
            let mut plain = vec![0; count.min(64 * 1024)];
            let Ok(n) = spool.lock().unwrap().read(&shared.file, offset, &mut plain) else {
                return FAILED;
            };
            // SAFETY: n <= count <= len and the temporary buffer is disjoint.
            unsafe { std::ptr::copy_nonoverlapping(plain.as_ptr(), dest.cast(), n) };
            n as isize
        } else {
            unsafe { libc::pread(shared.file.as_raw_fd(), dest.cast(), count, offset as i64) }
        };
        if n <= 0
            || shared
                .local
                .as_ref()
                .is_some_and(|media| !media.matches(&shared.file).unwrap_or(false))
        {
            return FAILED;
        }
        reader.offset.store(offset + n as usize, Ordering::Relaxed);
        return n as i64;
    }
    count as i64
}

unsafe extern "C" fn seek(cookie: *mut c_void, offset: i64) -> i64 {
    let reader = unsafe { &*cookie.cast::<Reader>() };
    let Ok(position) = usize::try_from(offset) else {
        return FAILED;
    };
    let shared = &reader.shared;
    let b = shared.buffer.lock().unwrap();
    let end = shared.size.unwrap_or(b.available as u64);
    if b.failed || shared.stopped.load(Ordering::Acquire) || position as u64 > end {
        return FAILED;
    }
    shared.request(position);
    reader.offset.store(position, Ordering::Relaxed);
    offset
}

unsafe extern "C" fn size(cookie: *mut c_void) -> i64 {
    let reader = unsafe { &*cookie.cast::<Reader>() };
    let shared = &reader.shared;
    let b = shared.buffer.lock().unwrap();
    shared
        .size
        .or_else(|| b.finished.then_some(b.available as u64))
        .map_or(UNSUPPORTED, |size| size as i64)
}

unsafe extern "C" fn cancel(cookie: *mut c_void) {
    // Cancel runs on another thread. Only access the synchronized Shared field.
    let shared = unsafe { &(*cookie.cast::<Reader>()).shared };
    let _buffer = shared.buffer.lock().unwrap();
    shared.stopped.store(true, Ordering::Release);
    shared.resume.notify_one();
    shared.changed.notify_all();
}

unsafe extern "C" fn close(cookie: *mut c_void) {
    // SAFETY: close runs once, after all calls for this cookie have finished.
    drop(unsafe { Box::from_raw(cookie.cast::<Reader>()) });
}

#[tokio::test]
async fn paused_private_reader_limits_read_ahead_and_seek_resumes_it() {
    struct Body(usize);
    #[async_trait::async_trait]
    impl booru_core::OriginalBody for Body {
        fn content_length(&self) -> Option<u64> {
            None
        }
        async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, booru_core::OriginalError> {
            if self.0 == 0 {
                return Ok(None);
            }
            let mut chunk = vec![self.0 as u8; 1 << 20];
            chunk[4..8].copy_from_slice(b"ftyp");
            self.0 -= 1;
            Ok(Some(chunk))
        }
    }
    let booru_api::playback::Media::Video(video) =
        booru_api::playback::read(Box::new(Body(12))).await.unwrap()
    else {
        panic!()
    };
    let stream = Stream::new(video, true).unwrap();
    let shared = &stream.shared;
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while shared.buffer.lock().unwrap().available < 8 << 20 {
            tokio::task::yield_now().await;
        }
        assert_eq!(shared.buffer.lock().unwrap().available, 8 << 20);
        shared.request(7 << 20);
        while !shared.buffer.lock().unwrap().finished {
            tokio::task::yield_now().await;
        }
        assert_eq!(shared.buffer.lock().unwrap().available, 12 << 20);
    })
    .await
    .unwrap();
}
