use booru_core::{
    DownloadError, Operation, OriginalError, ProviderError, SavedFile, ThumbnailError,
    TransportKind,
};
use std::{io, time::Duration};

#[test]
fn diagnostics_keep_only_machine_readable_causes() {
    let secret = "https://invalid.test/private?api_key=no&user_id=123&tags=query";
    let err = ProviderError::RequestFailed(secret.into());
    let d = err.diagnostic(Operation::Suggest);
    assert_eq!(d.code(), "unknown");
    assert_eq!(d.operation, Operation::Suggest);
    assert!(!format!("{d:?}").contains("private"));
    for (kind, code) in [
        (io::ErrorKind::StorageFull, "no_space"),
        (io::ErrorKind::PermissionDenied, "permission_denied"),
        (io::ErrorKind::Other, "write"),
    ] {
        let err = DownloadError::File(Box::new(io::Error::new(kind, secret)));
        let d = err.diagnostic();
        assert_eq!(d.code(), code);
        assert!(!format!("{d:?}").contains("private"));
    }
    let err = DownloadError::Metadata {
        file: SavedFile {
            published_metadata: None,
            path: "/private/location".into(),
            bytes_written: 4,
        },
        source: secret.into(),
    };
    assert_eq!(err.diagnostic().operation, Operation::SaveMetadata);
    assert!(!format!("{:?}", err.diagnostic()).contains("private"));
}

#[test]
fn typed_causes_reach_the_client_without_changing_retry_semantics() {
    for (reason, code) in [
        (TransportKind::Other, "transport"),
        (TransportKind::Timeout, "timeout"),
        (TransportKind::Dns, "dns"),
        (TransportKind::Tls, "tls"),
        (TransportKind::NetworkUnavailable, "network_unavailable"),
    ] {
        assert_eq!(ThumbnailError::Transport(reason).diagnostic().code(), code);
        assert_eq!(
            ProviderError::Transport(reason)
                .diagnostic(Operation::Search)
                .code(),
            code
        );
        assert_eq!(
            DownloadError::Original(OriginalError::Transport(reason))
                .diagnostic()
                .code(),
            code
        );
    }
    for (status, code) in [
        (401, "access_denied"),
        (403, "access_denied"),
        (404, "http"),
        (429, "rate_limited"),
        (503, "server"),
    ] {
        let d = DownloadError::Original(OriginalError::RetryAfter {
            status,
            retry_after: Duration::ZERO,
        })
        .diagnostic();
        assert_eq!(d.code(), code);
        assert_eq!(d.status, Some(status));
        assert_eq!(d.retry_after, Some(Duration::ZERO));
    }
}
