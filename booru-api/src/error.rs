#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown rating {code:?} from {site}")]
pub struct RatingMappingError {
    pub site: &'static str,
    pub code: String,
}

use booru_core::{ProviderError, TransportKind};
use std::{error::Error, io};

pub(crate) fn provider_transport(error: reqwest::Error) -> ProviderError {
    ProviderError::Transport(transport_kind(&error))
}

pub(crate) fn transport_kind(error: &reqwest::Error) -> TransportKind {
    if error.is_timeout() {
        TransportKind::Timeout
    } else if error.is_dns() {
        TransportKind::Dns
    } else {
        source_kind(error)
    }
}

// Connection failures alone do not prove a TLS failure or a network outage.
// io::Error can wrap rustls::Error directly and skip it in Error::source().
fn source_kind(mut cause: &(dyn Error + 'static)) -> TransportKind {
    loop {
        if cause.is::<rustls::Error>() {
            return TransportKind::Tls;
        }
        if let Some(io) = cause.downcast_ref::<io::Error>() {
            match io.kind() {
                io::ErrorKind::NetworkDown | io::ErrorKind::NetworkUnreachable => {
                    return TransportKind::NetworkUnavailable;
                }
                io::ErrorKind::TimedOut => return TransportKind::Timeout,
                _ => {}
            }
            if let Some(inner) = io.get_ref() {
                cause = inner;
                continue;
            }
        }
        let Some(next) = cause.source() else {
            return TransportKind::Other;
        };
        cause = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_structured_evidence_can_identify_a_network_outage() {
        for (kind, expected) in [
            (
                io::ErrorKind::NetworkUnreachable,
                TransportKind::NetworkUnavailable,
            ),
            (
                io::ErrorKind::NetworkDown,
                TransportKind::NetworkUnavailable,
            ),
            (io::ErrorKind::ConnectionRefused, TransportKind::Other),
            (io::ErrorKind::TimedOut, TransportKind::Timeout),
        ] {
            let error = io::Error::new(kind, "DNS TLS Network unreachable");
            assert_eq!(source_kind(&error), expected);
        }
    }
}

#[cfg(test)]
mod resolver_tests {
    use super::*;
    use reqwest::dns::{Name, Resolve, Resolving};
    use std::{sync::Arc, time::Duration};

    struct LocalResolver {
        stall: bool,
    }
    impl Resolve for LocalResolver {
        fn resolve(&self, _: Name) -> Resolving {
            if self.stall {
                Box::pin(std::future::pending())
            } else {
                Box::pin(async { Err("private DNS error".into()) })
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn resolver_failures_and_request_deadlines_are_distinct() {
        for (stall, expected) in [(false, TransportKind::Dns), (true, TransportKind::Timeout)] {
            let client = reqwest::Client::builder()
                .no_proxy()
                .dns_resolver(Arc::new(LocalResolver { stall }))
                .timeout(Duration::from_secs(2))
                .build()
                .unwrap();
            let err = client
                .get("http://offline.invalid/private")
                .send()
                .await
                .unwrap_err();
            assert_eq!(provider_transport(err), ProviderError::Transport(expected));
        }
    }
}
