use reqwest::{
    Client, RequestBuilder, Response, Url,
    header::{CONTENT_TYPE, REFERER},
};

pub(crate) fn gelbooru_host(url: &Url) -> bool {
    url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|host| host == "gelbooru.com" || host.ends_with(".gelbooru.com"))
}

pub(crate) fn get(client: &Client, url: Url) -> RequestBuilder {
    // Gelbooru's CDN returns a web page with status 200 without a site referrer.
    let gelbooru = gelbooru_host(&url);
    let request = client.get(url);
    if gelbooru {
        request.header(REFERER, "https://gelbooru.com/")
    } else {
        request
    }
}

pub(crate) fn is_html(response: &Response) -> bool {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .eq_ignore_ascii_case("text/html")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_gelbooru_receives_the_public_referrer() {
        let client = Client::new();
        for (host, expected) in [
            ("img4.gelbooru.com", true),
            ("gelbooru.com.evil.test", false),
            ("yande.re", false),
        ] {
            let request = get(
                &client,
                Url::parse(&format!("https://{host}/a.jpg")).unwrap(),
            )
            .build()
            .unwrap();
            assert_eq!(
                request.headers().get(REFERER).map(|h| h.to_str().unwrap()),
                expected.then_some("https://gelbooru.com/")
            );
            assert!(request.url().query().is_none());
        }
    }
    #[test]
    fn successful_html_response_is_not_media() {
        let response = http::Response::builder()
            .header(CONTENT_TYPE, "Text/HTML; charset=utf-8")
            .body("")
            .unwrap()
            .into();
        assert!(is_html(&response));
    }
}
