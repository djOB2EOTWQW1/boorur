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

fn gif(b: &[u8]) -> Option<(u32, u32)> {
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
            0x2c if !frame => {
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

fn dimensions(b: &[u8], mime: Option<&str>) -> Option<(u32, u32)> {
    let kind = infer::get(b)?.mime_type();
    if mime.is_some_and(|s| {
        !s.eq_ignore_ascii_case(kind) && !s.eq_ignore_ascii_case("application/octet-stream")
    }) {
        return None;
    }
    let (w, h) = match kind {
        "image/jpeg" => jpeg(b.strip_prefix(&[255, 216])?)?,
        "image/png" if b.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") => (
            u32::from_be_bytes(word(b, 16)?),
            u32::from_be_bytes(word(b, 20)?),
        ),
        "image/gif" => gif(b)?,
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
