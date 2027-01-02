use booru_api::playback::*;
use booru_core::{OriginalBody, OriginalError, ViewerError};
struct Body(Vec<Vec<u8>>, Option<u64>);
#[async_trait::async_trait]
impl OriginalBody for Body {
    fn content_length(&self) -> Option<u64> {
        self.1
    }
    fn content_type(&self) -> Option<&str> {
        None
    }
    async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, OriginalError> {
        Ok(self.0.pop())
    }
}
#[tokio::test]
async fn split_headers_and_actual_length() {
    for data in [b"\x1aE\xdf\xa3xxxxwebm".as_slice(), b"\0\0\0\x18ftypisom"] {
        let input = |len| Box::new(Body(vec![data[2..].to_vec(), data[..2].to_vec()], len));
        let Media::Video(video) = read(input(None)).await.unwrap() else {
            panic!("expected a video");
        };
        let mut bytes = Vec::new();
        video
            .receive(|part| {
                bytes.extend_from_slice(part);
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(bytes, data);
        let Media::Video(truncated) = read(input(Some(13))).await.unwrap() else {
            panic!("expected a video before the transfer ends");
        };
        assert!(truncated.receive(|_| Ok(())).await.is_err());
        assert!(matches!(
            read(input(Some((64 << 20) + 1))).await,
            Ok(Media::Video(_))
        ));
    }
    assert!(
        read(Box::new(Body(vec![b"<html>".to_vec()], None)))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn video_stream_crosses_old_limit_with_and_without_content_length() {
    struct Chunks(usize, Option<u64>);
    #[async_trait::async_trait]
    impl OriginalBody for Chunks {
        fn content_length(&self) -> Option<u64> {
            self.1
        }
        async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, OriginalError> {
            if self.0 == 0 {
                return Ok(None);
            }
            self.0 -= 1;
            let mut chunk = vec![0; 1 << 20];
            chunk[4..8].copy_from_slice(b"ftyp");
            Ok(Some(chunk))
        }
    }
    for length in [Some(65 << 20), None] {
        let Media::Video(video) = read(Box::new(Chunks(65, length))).await.unwrap() else {
            panic!()
        };
        let mut count = 0;
        video
            .receive(|part| {
                count += part.len();
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(count, 65 << 20);
    }
    assert!(matches!(
        read(Box::new(Body(
            vec![b"GIF89aabcdef".to_vec()],
            Some(65 << 20)
        )))
        .await,
        Err(ViewerError::TooLarge)
    ));
}
