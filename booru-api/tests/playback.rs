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
        let Media::Video(bytes) = read(input(None), Vec::new()).await.unwrap() else {
            panic!()
        };
        assert_eq!(bytes, data);
        assert!(read(input(Some(13)), Vec::new()).await.is_err());
        assert!(matches!(
            read(input(Some((64 << 20) + 1)), Vec::new()).await,
            Err(ViewerError::TooLarge)
        ));
    }
    assert!(
        read(Box::new(Body(vec![b"<html>".to_vec()], None)), Vec::new())
            .await
            .is_err()
    );
}
