#[test]
fn playback_uses_anonymous_file_and_software_renderer() {
    let f = memory().unwrap();
    assert!(f.metadata().unwrap().is_file());
    match mpv::Player::new(Default::default()) {
        Ok(mut player) => player.init_render().unwrap(),
        Err(error) if error == "mpv_unavailable" => (),
        Err(error) => panic!("libmpv initialization failed: {error}"),
    }
}
mod mpv;
mod spool;
#[cfg(test)]
use std::{fs::File, os::fd::FromRawFd};
#[cfg(test)]
fn memory() -> std::io::Result<File> {
    // SAFETY: fresh descriptor transferred to File exactly once, never inherited by default.
    let fd = unsafe { libc::memfd_create(c"boorur".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}
#[test]
#[ignore = "uses an explicitly supplied synthetic clip"]
fn playback_clip() {
    let path = std::env::var("BOORU_TEST_CLIP").unwrap();
    for reuse in [false, true] {
        let mut engine = None;
        for _ in 0..3 {
            let start = std::time::Instant::now();
            if !reuse {
                engine = None
            }
            let p = engine.get_or_insert_with(|| {
                let mut p = mpv::Player::new(Default::default()).unwrap();
                p.init_render().unwrap();
                p
            });
            let mut file = memory().unwrap();
            std::io::copy(&mut File::open(&path).unwrap(), &mut file).unwrap();
            p.open(file).unwrap();
            p.switch(c"pause", false).unwrap();
            let mut clocks = mpv::Clocks::default();
            let mut pixels = vec![0; 640 * 360 * 4];
            loop {
                p.poll(&mut clocks).unwrap();
                if p.dirty() {
                    p.draw_sw(640, 360, 2560, &mut pixels).unwrap();
                    if clocks.position.is_some() && pixels.iter().any(|&v| v > 32) {
                        break;
                    }
                }
                assert!(start.elapsed().as_secs() < 5);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            eprintln!("reuse={reuse} first={:?}", start.elapsed());
            p.command(&[c"stop"]).unwrap();
        }
    }
}
#[test]
fn external_private_denied() {
    assert!(external::External::start(memory().unwrap(), true, Default::default()).is_err());
}
mod external;
#[test]
fn animation_limits_and_poster() {
    let mut data = vec![];
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut data);
        for i in [0, 255] {
            encoder
                .encode_frame(image::Frame::new(image::RgbaImage::from_pixel(
                    2,
                    2,
                    image::Rgba([i, 0, 0, 255]),
                )))
                .unwrap();
        }
    }
    let poster = animation::poster(&data).unwrap();
    assert!(poster.starts_with(b"\x89PNG"));
    assert_eq!(animation::frames(&data).unwrap().count(), 2);
    data[6..10].fill(255);
    assert!(animation::frames(&data).is_none());
}
pub mod animation;
mod worker;
pub use worker::{Controls, Input, Transport, Update};

// Render one muted frame through the same verified stream as the local viewer.
// This runs on the URI worker, outside the session and database locks.
pub(crate) fn poster(
    file: &booru_storage::LocalMediaFile,
    cancelled: impl Fn() -> bool,
) -> Option<Vec<u8>> {
    use std::time::{Duration, Instant};
    let mut player = mpv::Player::new(Default::default()).ok()?;
    player.init_render().ok()?;
    player.command(&[c"set", c"aid", c"no"]).ok()?;
    player.open_stream(Stream::local(file.clone()).ok()?).ok()?;
    let mut clocks = mpv::Clocks::default();
    let start = Instant::now();
    const SIDE: usize = 320;
    let mut pixels = vec![0; SIDE * SIDE * 4];
    while !cancelled() && start.elapsed() < Duration::from_secs(3) {
        player.poll(&mut clocks).ok()?;
        if player.dirty() {
            player
                .draw_sw(SIDE as i32, SIDE as i32, SIDE * 4, &mut pixels)
                .ok()?;
            if clocks.position.is_some() {
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    if cfg!(target_endian = "little") {
                        pixel.swap(0, 2);
                    } else {
                        pixel.rotate_left(1);
                    }
                    pixel[3] = 255;
                }
                let image = image::RgbaImage::from_raw(SIDE as u32, SIDE as u32, pixels)?;
                let mut out = std::io::Cursor::new(Vec::new());
                image.write_to(&mut out, image::ImageFormat::Png).ok()?;
                return Some(out.into_inner());
            }
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    None
}

mod stream;
pub use stream::Stream;

#[tokio::test]
#[ignore = "uses an explicitly supplied synthetic clip"]
async fn playback_stream_starts_before_eof() {
    struct Prefix {
        bytes: Option<Vec<u8>>,
        total: u64,
    }
    #[async_trait::async_trait]
    impl booru_core::OriginalBody for Prefix {
        fn content_length(&self) -> Option<u64> {
            Some(self.total)
        }

        async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, booru_core::OriginalError> {
            if let Some(prefix) = self.bytes.take() {
                return Ok(Some(prefix));
            }
            // Leave the network tail unavailable while the decoder opens the stream.
            std::future::pending().await
        }
    }

    let path = std::env::var("BOORU_TEST_CLIP").unwrap();
    let bytes = std::fs::read(path).unwrap();
    let source = Prefix {
        bytes: Some(bytes[..bytes.len() * 3 / 4].to_vec()),
        total: bytes.len() as u64,
    };
    let booru_api::playback::Media::Video(video) =
        booru_api::playback::read(Box::new(source)).await.unwrap()
    else {
        panic!("expected a video");
    };
    let stream = Stream::new(video, true).unwrap();
    tokio::task::spawn_blocking(move || {
        let mut player = mpv::Player::new(Default::default()).unwrap();
        player.init_render().unwrap();
        player.open_stream(stream).unwrap();
        player.switch(c"pause", false).unwrap();
        let mut clocks = mpv::Clocks::default();
        let mut pixels = vec![0; 320 * 180 * 4];
        let start = std::time::Instant::now();
        loop {
            player.poll(&mut clocks).unwrap();
            if player.dirty() {
                player.draw_sw(320, 180, 1280, &mut pixels).unwrap();
                if clocks.position.is_some() && pixels.iter().any(|&v| v > 32) {
                    break;
                }
            }
            assert!(
                start.elapsed().as_secs() < 5,
                "no frame before the network tail"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    })
    .await
    .unwrap();
}

pub(crate) fn has_libmpv() -> bool {
    mpv::available()
}

pub(crate) fn has_external_mpv() -> bool {
    external::available()
}
