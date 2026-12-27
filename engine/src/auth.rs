//! Credentials and where they may go.
//!
//! Two kinds, with different rules:
//!
//! * **Browser cookies** keep their domain, path, Secure flag and expiry and
//!   live in reqwest's cookie store (RFC 6265 matching via `cookie_store`).
//!   The store picks the cookies for every request, every redirect hop and
//!   every refreshed link from the destination URL alone, so a cookie never
//!   follows a request to a host or path it wasn't set for.
//! * **Bound headers** (Authorization, Proxy-Authorization, and a raw
//!   `Cookie:` string with no scope information) go only to the exact
//!   origin of the link the user gave: same scheme, host and port, or the
//!   HTTPS upgrade of that origin. Once a redirect chain leaves it they are
//!   dropped and never restored.

use reqwest::{
    cookie::{CookieStore, Jar},
    header::{HeaderMap, HeaderName, AUTHORIZATION, COOKIE, PROXY_AUTHORIZATION, REFERER},
};
use std::sync::Arc;
use url::Url;

const BOUND: [HeaderName; 3] = [AUTHORIZATION, PROXY_AUTHORIZATION, COOKIE];

#[derive(Clone, Default)]
pub struct Credentials {
    jar: Option<Arc<Jar>>,
    /// Bound headers (see the module docs).
    bound: HeaderMap,
}

impl std::fmt::Debug for Credentials {
    // Never print secrets.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("cookies", &self.jar.is_some())
            .field("bound", &self.bound.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Credentials {
    /// Does anything here need protecting (no mirrors, no shared clients)?
    pub fn is_private(&self) -> bool {
        self.jar.is_some() || !self.bound.is_empty()
    }

    pub fn jar(&self) -> Option<&Arc<Jar>> {
        self.jar.as_ref()
    }

    /// Move sensitive headers out of `headers` into bound credentials.
    /// Callers that only know a flat header map keep working safely.
    pub fn take_from(headers: &mut HeaderMap) -> Credentials {
        let mut c = Credentials::default();
        for name in BOUND {
            for v in headers.get_all(&name).iter() {
                c.bound.append(name.clone(), v.clone());
            }
            headers.remove(&name);
        }
        c
    }

    /// Add the scoped cookies of `other` and the bound headers of `self`.
    pub fn merge(mut self, other: &Credentials) -> Credentials {
        if self.jar.is_none() {
            self.jar = other.jar.clone();
        }
        for (k, v) in other.bound.iter() {
            self.bound.append(k.clone(), v.clone());
        }
        self
    }

    /// Cookies from a Netscape cookies.txt (what the browser extension and
    /// `--cookies` give us). Expired cookies are skipped; malformed lines too.
    pub fn from_netscape(text: &str) -> Credentials {
        let jar = Jar::default();
        let mut any = false;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        for line in text.lines() {
            let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() != 7 {
                continue;
            }
            let (domain, subdomains, path, secure, expires, name, value) =
                (f[0], f[1], f[2], f[3], f[4], f[5], f[6]);
            let host = domain.trim_start_matches('.').to_ascii_lowercase();
            if host.is_empty()
                || name.is_empty()
                || [name, value, path]
                    .iter()
                    .any(|v| v.contains([';', '\r', '\n']))
            {
                continue;
            }
            let Ok(exp) = expires.parse::<u64>() else {
                continue;
            };
            if exp != 0 && exp <= now {
                continue;
            }
            let path = if path.starts_with('/') { path } else { "/" };
            let mut cookie = format!("{name}={value}; Path={path}");
            // A Domain attribute makes it a domain cookie; none = host-only.
            if subdomains == "TRUE" {
                cookie.push_str(&format!("; Domain={host}"));
            }
            if secure == "TRUE" {
                cookie.push_str("; Secure");
            }
            if exp != 0 {
                let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(exp);
                cookie.push_str(&format!("; Expires={}", httpdate::fmt_http_date(t)));
            }
            let Ok(set_from) = Url::parse(&format!("https://{host}{path}")) else {
                continue;
            };
            jar.add_cookie_str(&cookie, &set_from);
            any = true;
        }
        Credentials {
            jar: any.then(|| Arc::new(jar)),
            bound: HeaderMap::new(),
        }
    }

    /// yt-dlp's per-format `cookies` field: several Set-Cookie style
    /// cookies in a row ("a=1; Domain=.x.com; Path=/; b=2; Domain=...").
    /// Each keeps its own scope; `url` is the media link they came with.
    pub fn from_set_cookie_list(list: &str, url: &Url) -> Credentials {
        const ATTRS: [&str; 9] = [
            "domain", "path", "expires", "max-age", "secure", "httponly", "samesite", "comment",
            "version",
        ];
        let jar = Jar::default();
        let mut any = false;
        let mut current: Vec<String> = vec![];
        let mut flush = |parts: &mut Vec<String>| {
            if !parts.is_empty() {
                jar.add_cookie_str(&parts.join("; "), url);
                any = true;
                parts.clear();
            }
        };
        for token in list.split(';').map(str::trim).filter(|t| !t.is_empty()) {
            let (key, value) = token
                .split_once('=')
                .map(|(k, v)| (k.trim(), v.trim()))
                .unwrap_or((token, ""));
            let key_l = key.to_ascii_lowercase();
            if ATTRS.contains(&key_l.as_str()) {
                if current.is_empty() {
                    continue;
                }
                // yt-dlp writes Expires as Unix seconds; cookies want a date.
                match value.parse::<u64>() {
                    Ok(secs) if key_l == "expires" => {
                        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
                        current.push(format!("Expires={}", httpdate::fmt_http_date(t)));
                    }
                    _ => current.push(token.to_string()),
                }
            } else if token.contains('=') {
                flush(&mut current);
                current.push(format!("{key}={}", unquote(value)));
            }
        }
        flush(&mut current);
        Credentials {
            jar: any.then(|| Arc::new(jar)),
            bound: HeaderMap::new(),
        }
    }

    /// The Cookie header the store would send to `url` (for tests and for
    /// callers that hand cookies to another program).
    pub fn cookie_header(&self, url: &Url) -> Option<String> {
        self.jar
            .as_ref()?
            .cookies(url)
            .and_then(|v| v.to_str().ok().map(str::to_owned))
    }

    /// Headers to send with a request to `to`, on top of the cookie store.
    /// `kept`: the redirect chain that led here never left `origin`.
    pub fn bound_for(&self, origin: &Url, to: &Url, kept: bool) -> HeaderMap {
        if kept && same_origin(origin, to) {
            self.bound.clone()
        } else {
            HeaderMap::new()
        }
    }
}

/// Same scheme, host and port, or the HTTPS upgrade of an HTTP origin on
/// default ports. Never HTTPS down to HTTP, never another host or port.
pub fn same_origin(origin: &Url, to: &Url) -> bool {
    let host = |u: &Url| u.host_str().map(str::to_ascii_lowercase);
    if host(origin) != host(to) {
        return false;
    }
    if origin.scheme() == to.scheme() {
        return origin.port_or_known_default() == to.port_or_known_default();
    }
    origin.scheme() == "http"
        && to.scheme() == "https"
        && origin.port().is_none()
        && to.port().is_none()
}

/// Non-secret request headers (Referer, site headers) for a request to `to`.
/// Like a browser, a Referer from an HTTPS page isn't sent over plain HTTP.
pub fn plain_for(headers: &HeaderMap, to: &Url) -> HeaderMap {
    let mut h = headers.clone();
    for name in BOUND {
        h.remove(name);
    }
    let from_https = h
        .get(REFERER)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|r| r.starts_with("https:"));
    if from_https && to.scheme() != "https" {
        h.remove(REFERER);
    }
    h
}

/// A client builder that uses these credentials' cookie store.
pub fn with_cookies(b: reqwest::ClientBuilder, c: &Credentials) -> reqwest::ClientBuilder {
    match &c.jar {
        Some(jar) => b.cookie_provider(jar.clone()),
        None => b,
    }
}

/// Undoes the quoting of Python's cookie writer: `"b\054c"` is `b,c`.
fn unquote(value: &str) -> String {
    let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) else {
        return value.to_string();
    };
    let mut out = String::new();
    let mut rest = inner;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let octal = rest.get(..3).and_then(|d| u8::from_str_radix(d, 8).ok());
        // A semicolon would end the cookie, so such a value stays as it came.
        if octal == Some(b';') {
            return value.to_string();
        }
        if let Some(c) = octal.filter(u8::is_ascii) {
            out.push(c as char);
            rest = &rest[3..];
        } else if let Some(c) = rest.chars().next() {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn jar() -> Credentials {
        Credentials::from_netscape(concat!(
            "# Netscape HTTP Cookie File\n",
            "example.org\tFALSE\t/\tFALSE\t0\thostonly\th\n",
            ".example.org\tTRUE\t/\tFALSE\t0\tdomain\td\n",
            "#HttpOnly_example.org\tFALSE\t/account\tTRUE\t0\tsession\ts\n",
            "example.org\tFALSE\t/\tFALSE\t1\texpired\tx\n",
            "example.org\tFALSE\t/a\tFALSE\t0\tdup\tshort\n",
            "example.org\tFALSE\t/a/b\tFALSE\t0\tdup\tlong\n",
            "bad line without tabs\n",
        ))
    }

    fn names(c: &Credentials, url: &str) -> Vec<String> {
        let mut v: Vec<String> = c
            .cookie_header(&u(url))
            .unwrap_or_default()
            .split("; ")
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        v.sort();
        v
    }

    #[test]
    fn host_only_and_domain_cookies() {
        let c = jar();
        assert_eq!(
            names(&c, "http://example.org/x"),
            ["domain=d", "hostonly=h"]
        );
        // Host-only stays on its host; the domain cookie reaches subdomains.
        assert_eq!(names(&c, "http://cdn.example.org/x"), ["domain=d"]);
        assert!(names(&c, "http://otherexample.org/x").is_empty());
        assert!(names(&c, "http://example.com/x").is_empty());
    }

    #[test]
    fn path_and_secure_rules() {
        let c = jar();
        assert!(names(&c, "https://example.org/account/file").contains(&"session=s".to_string()));
        assert!(names(&c, "https://example.org/account").contains(&"session=s".to_string()));
        // Similar prefix is a different path; secure cookie never over HTTP.
        assert!(!names(&c, "https://example.org/accounts").contains(&"session=s".to_string()));
        assert!(!names(&c, "https://example.org/public/x").contains(&"session=s".to_string()));
        assert!(!names(&c, "http://example.org/account/file").contains(&"session=s".to_string()));
    }

    #[test]
    fn expired_and_duplicate_names() {
        let c = jar();
        assert!(!names(&c, "http://example.org/")
            .iter()
            .any(|n| n.starts_with("expired")));
        // Same name on two paths: both are sent where both match (RFC 6265 5.4).
        let h = c.cookie_header(&u("http://example.org/a/b/c")).unwrap();
        assert!(h.contains("dup=long") && h.contains("dup=short"));
        assert!(!c
            .cookie_header(&u("http://example.org/a/x"))
            .unwrap()
            .contains("dup=long"));
    }

    #[test]
    fn yt_dlp_cookie_lists_keep_each_scope() {
        let c = Credentials::from_set_cookie_list(
            "a=1; Domain=.media.example; Path=/v; Secure; b=2; Domain=.other.example; Path=/",
            &u("https://cdn.media.example/v/1.mp4"),
        );
        assert_eq!(names(&c, "https://cdn.media.example/v/1.mp4"), ["a=1"]);
        assert!(names(&c, "http://cdn.media.example/v/1.mp4").is_empty());
        assert!(names(&c, "https://cdn.media.example/x").is_empty());
        // TikTok-style list with Unix-second expiry: past ones are dropped.
        let future = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 3600;
        let list = format!(
            "tt_chain_token=abc; Domain=.tiktok.com; Path=/; Secure; Expires={future}; old=1; Domain=.tiktok.com; Path=/; Expires=1700000000; ttwid=1%7Cx; Domain=.tiktok.com; Path=/; HttpOnly"
        );
        let c = Credentials::from_set_cookie_list(&list, &u("https://v16.tiktok.com/video"));
        assert_eq!(
            names(&c, "https://v16.tiktok.com/video"),
            ["tt_chain_token=abc", "ttwid=1%7Cx"]
        );
        // yt-dlp quotes values like base64; the site wants them as they were.
        let c = Credentials::from_set_cookie_list(
            r#"tt_chain_token="a/b+c=="; Domain=.tiktok.com; Path=/; Secure; q="x\"y\054z"; Domain=.tiktok.com; Path=/"#,
            &u("https://v16.tiktok.com/video"),
        );
        assert_eq!(
            names(&c, "https://v16.tiktok.com/video"),
            [r#"q=x"y,z"#, "tt_chain_token=a/b+c=="]
        );
    }

    #[test]
    fn bound_headers_stay_on_the_origin() {
        let mut h = HeaderMap::new();
        h.insert(AUTHORIZATION, HeaderValue::from_static("Bearer t"));
        h.insert(
            REFERER,
            HeaderValue::from_static("https://example.org/page"),
        );
        let c = Credentials::take_from(&mut h);
        assert!(h.get(AUTHORIZATION).is_none() && h.get(REFERER).is_some());
        let o = u("https://example.org/dl");
        assert!(c
            .bound_for(&o, &u("https://example.org/blob?sig=2"), true)
            .contains_key(AUTHORIZATION));
        assert!(
            c.bound_for(&o, &u("https://example.org/blob"), false)
                .is_empty(),
            "chain left the origin"
        );
        for other in [
            "https://cdn.example.org/a",
            "https://example.org:8443/a",
            "http://example.org/a",
            "https://example.com/a",
        ] {
            assert!(c.bound_for(&o, &u(other), true).is_empty(), "{other}");
        }
        assert!(same_origin(
            &u("http://example.org/a"),
            &u("https://example.org/b")
        ));
        assert!(!same_origin(
            &u("http://example.org:8080/a"),
            &u("https://example.org/b")
        ));
        // An HTTPS referer is not sent over HTTP.
        assert!(plain_for(&h, &u("http://example.org/x"))
            .get(REFERER)
            .is_none());
        assert!(plain_for(&h, &u("https://cdn.example.org/x"))
            .get(REFERER)
            .is_some());
    }

    #[test]
    fn debug_output_hides_secrets() {
        let mut h = HeaderMap::new();
        h.insert(AUTHORIZATION, HeaderValue::from_static("Bearer topsecret"));
        let c = Credentials::take_from(&mut h).merge(&jar());
        assert!(!format!("{c:?}").contains("topsecret"));
    }
}
