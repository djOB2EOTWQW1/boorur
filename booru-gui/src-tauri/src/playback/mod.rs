#[test]
fn playback_uses_anonymous_file_and_software_renderer() {
    let f = memory().unwrap();
    assert!(f.metadata().unwrap().is_file());
    if std::path::Path::new("/usr/lib/libmpv.so.2").exists() {
        let mut p = mpv::Player::new(Default::default()).unwrap();
        p.init_render().unwrap();
    }
}
mod mpv;
use std::{fs::File, os::fd::FromRawFd};
pub fn memory() -> std::io::Result<File> {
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
