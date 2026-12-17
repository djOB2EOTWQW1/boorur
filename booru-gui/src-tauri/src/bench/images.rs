use serde::Serialize;

#[derive(Serialize)]
pub struct Preview {
    pub source: String,
    pub width: usize,
}

// Distinct dimensions make wrong-image substitutions detectable after reflow.
pub fn samples() -> impl Iterator<Item = (&'static [u8], &'static str, usize)> {
    let images: [(&[u8], &str); 6] = [
        (include_bytes!("images/a.jpg"), "jpeg"),
        (include_bytes!("images/b.png"), "png"),
        (include_bytes!("images/c.webp"), "webp"),
        (include_bytes!("images/d.jpg"), "jpeg"),
        (include_bytes!("images/e.png"), "png"),
        (include_bytes!("images/f.webp"), "webp"),
    ];
    images
        .into_iter()
        .enumerate()
        .map(|(i, (bytes, format))| (bytes, format, 181 + i))
        .cycle()
        .take(384)
}
