use image::{
    AnimationDecoder, Frames, ImageDecoder,
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
};
use std::io::Cursor;
fn bounded(d: &impl ImageDecoder) -> Option<()> {
    let (w, h) = d.dimensions();
    (w > 0 && h > 0 && w.checked_mul(h)? <= 16_777_216).then_some(())
}
pub fn candidate(bytes: &[u8]) -> bool {
    bytes.starts_with(b"GIF8")
        || bytes.get(12..16) == Some(b"VP8X") && bytes.get(20).is_some_and(|b| b & 2 != 0)
        || bytes.starts_with(b"\x89PNG") && bytes.windows(4).any(|s| s == b"acTL")
}
fn valid_gif_frames(bytes: &[u8]) -> Option<(u32, u32)> {
    crate::viewer_surface::gif_canvas(bytes, true)
}
pub fn frames(bytes: &[u8]) -> Option<Frames<'_>> {
    let cursor = Cursor::new(bytes);
    if bytes.starts_with(b"GIF8") {
        valid_gif_frames(bytes)?;
        let mut d = GifDecoder::new(cursor).ok()?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some((3 * 64) << 20);
        d.set_limits(limits).ok()?;
        bounded(&d)?;
        Some(d.into_frames())
    } else if bytes.starts_with(b"RIFF") {
        let d = WebPDecoder::new(cursor).ok()?;
        bounded(&d)?;
        d.has_animation().then(|| d.into_frames())
    } else {
        let d = PngDecoder::new(cursor).ok()?;
        bounded(&d)?;
        if !d.is_apng().ok()? {
            return None;
        }
        Some(d.apng().ok()?.into_frames())
    }
}
pub fn poster(bytes: &[u8]) -> Option<Vec<u8>> {
    let first = frames(bytes)?.next()?.ok()?;
    let mut out = Cursor::new(vec![]);
    first
        .buffer()
        .write_to(&mut out, image::ImageFormat::Png)
        .ok()?;
    Some(out.into_inner())
}
#[test]
fn animation_formats() {
    for bytes in [
        include_bytes!("../bridge/samples/playback.gif").as_slice(),
        include_bytes!("../bridge/samples/playback.webp"),
        include_bytes!("../bridge/samples/playback.apng"),
    ] {
        assert!(candidate(bytes));
        assert!(crate::viewer_surface::animated(bytes));
        assert!(frames(bytes).unwrap().filter_map(Result::ok).count() > 1);
        assert!(!candidate(&poster(bytes).unwrap()));
    }
}
#[test]
fn animation_limits_individual_gif_frames() {
    let mut b = include_bytes!("../bridge/samples/playback.gif").to_vec();
    let off = b
        .windows(9)
        .position(|s| s == [44, 0, 0, 0, 0, 96, 0, 54, 0])
        .unwrap();
    b[off + 5..off + 9].fill(255);
    assert!(valid_gif_frames(&b).is_none());
}
