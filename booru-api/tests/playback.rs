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
            Err(ViewerError::TooLarge)
        ));
    }
    assert!(
        read(Box::new(Body(vec![b"<html>".to_vec()], None)))
            .await
            .is_err()
    );
}
