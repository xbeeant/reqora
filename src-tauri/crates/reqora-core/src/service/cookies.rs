//! Shared cookie jar for cross-request cookie management.
//!
//! reqwest's built-in `cookie::Jar` deliberately has no introspection API —
//! you cannot list what was stored, which is exactly what a cookie *manager*
//! needs. So Reqora owns the store: `Set-Cookie` headers from every
//! response are captured here, and matching cookies are attached to subsequent
//! requests as a `Cookie` header. Matching follows RFC 6265 semantics for the
//! parts a debugging client cares about:
//!
//! • domain — a cookie without a `Domain` attribute is host-only (exact
//!   match); with one, it also matches subdomains.
//! • path   — request path must fall under the cookie path on a segment
//!   boundary; cookies with no `Path` attribute use the request's directory.
//! • secure — `Secure` cookies only travel over https.
//! • expiry — `Max-Age` is honored; `Expires` dates are treated as session
//!   cookies (kept until cleared) because parsing all RFC date forms is not
//!   worth the code here.
//!
//! The store lives behind the service layer and never touches the network.

use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

use crate::error::AppError;

/// Hard cap so a hostile server cannot grow the jar forever.
const MAX_COOKIES: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StoredCookie {
    /// Domain the cookie belongs to, lower-cased, no leading dot.
    pub domain: String,
    /// True when the server did NOT send a `Domain` attribute — the cookie is
    /// pinned to the exact host and never matches subdomains.
    pub host_only: bool,
    pub path: String,
    pub name: String,
    pub value: String,
    pub secure: bool,
    /// Unix millis; `None` = session cookie (kept until cleared).
    pub expires_at_ms: Option<u64>,
}

#[derive(Debug, Default)]
pub struct CookieStore {
    cookies: Vec<StoredCookie>,
}

fn now_ms() -> u64 {
    crate::time::now_millis()
}

/// Split `name=value` from the attribute list of a Set-Cookie header.
fn split_pair(head: &str) -> Option<(String, String)> {
    let (name, value) = head.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    Some((name.to_string(), value.trim().to_string()))
}

/// Lower-case attribute lookup: returns the value part of `key=value`.
fn attribute<'a>(parts: &'a [&'a str], key: &str) -> Option<String> {
    parts.iter().find_map(|part| {
        let (name, value) = part.split_once('=')?;
        if name.trim().eq_ignore_ascii_case(key) {
            Some(value.trim().to_string())
        } else {
            None
        }
    })
}

fn has_flag(parts: &[&str], key: &str) -> bool {
    parts
        .iter()
        .any(|part| part.trim().eq_ignore_ascii_case(key))
}

/// RFC 6265 §5.2.2: a valid Max-Age is a signed base-10 integer. Clamp an
/// enormous but syntactically valid value instead of treating it as malformed.
fn parse_max_age(value: &str) -> Option<i128> {
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let mut seconds = 0i128;
    for digit in digits.bytes() {
        seconds = seconds
            .saturating_mul(10)
            .saturating_add(i128::from(digit - b'0'));
    }
    Some(if negative { -seconds } else { seconds })
}

/// Process repeated Max-Age attributes in order, as RFC 6265 §5.2.2 does:
/// a later valid value wins, while a malformed value is ignored without
/// erasing an earlier valid one.
fn max_age_attribute(parts: &[&str]) -> Option<i128> {
    parts.iter().fold(None, |current, part| {
        let Some((name, value)) = part.split_once('=') else {
            return current;
        };
        if !name.trim().eq_ignore_ascii_case("max-age") {
            return current;
        }
        parse_max_age(value.trim()).or(current)
    })
}

impl CookieStore {
    pub fn list(&self) -> Vec<StoredCookie> {
        self.cookies.clone()
    }

    pub fn clear_all(&mut self) {
        self.cookies.clear();
    }

    /// Remove cookies whose expiry passed after they were persisted. Session
    /// cookies deliberately survive app restarts, matching the manager UI.
    pub fn retire_expired(&mut self) -> usize {
        let before = self.cookies.len();
        self.cookies.retain(|cookie| match cookie.expires_at_ms {
            Some(at) => at > now_ms(),
            None => true,
        });
        before - self.cookies.len()
    }

    /// Add or replace a cookie from the manual cookie manager.
    ///
    /// Identity is the RFC 6265 triple `(domain, path, name)`. Invalid values
    /// are rejected before they can reach a request header.
    pub fn upsert(&mut self, mut cookie: StoredCookie) -> Result<StoredCookie, AppError> {
        cookie.domain = cookie
            .domain
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        cookie.name = cookie.name.trim().to_string();
        cookie.path = cookie.path.trim().to_string();
        if cookie.path.is_empty() {
            cookie.path = "/".to_string();
        }
        if cookie.domain.is_empty()
            || cookie.domain.contains(['/', ';', '\r', '\n'])
            || cookie.domain.chars().any(char::is_whitespace)
        {
            return Err(AppError::InvalidInput("Cookie 域名不合法".into()));
        }
        if cookie.name.is_empty()
            || !cookie
                .name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
        {
            return Err(AppError::InvalidInput(
                "Cookie 名称只能包含 RFC 6265 token 字符".into(),
            ));
        }
        if !cookie.path.starts_with('/') {
            return Err(AppError::InvalidInput("Cookie 路径必须以 / 开头".into()));
        }
        if cookie
            .value
            .bytes()
            .any(|byte| byte == b';' || byte < 0x20 || byte == 0x7f)
        {
            return Err(AppError::InvalidInput(
                "Cookie 值不能包含分号、换行或控制字符".into(),
            ));
        }
        if let Some(expires_at_ms) = cookie.expires_at_ms
            && expires_at_ms <= now_ms()
        {
            return Err(AppError::InvalidInput(
                "Cookie 过期时间必须晚于当前时间".into(),
            ));
        }

        self.cookies.retain(|existing| {
            !(existing.domain == cookie.domain
                && existing.path == cookie.path
                && existing.name == cookie.name)
        });
        self.cookies.retain(|existing| match existing.expires_at_ms {
            Some(at) => at > now_ms(),
            None => true,
        });
        if self.cookies.len() >= MAX_COOKIES {
            self.cookies.remove(0);
        }
        self.cookies.push(cookie.clone());
        Ok(cookie)
    }

    /// Insert a restored cookie without the manager's future-expiry check.
    /// Restored rows were valid when saved; expired rows are pruned on load.
    pub fn restore(&mut self, mut cookie: StoredCookie) -> Result<StoredCookie, AppError> {
        if cookie.domain.trim().is_empty() || cookie.name.trim().is_empty() || !cookie.path.starts_with('/') {
            return Err(AppError::InvalidInput("Cookie 数据不合法".into()));
        }
        cookie.expires_at_ms = cookie.expires_at_ms.filter(|at| *at > now_ms());
        self.upsert(cookie)
    }

    /// Remove one cookie by identity; returns whether it existed.
    pub fn remove(&mut self, domain: &str, path: &str, name: &str) -> bool {
        let domain = domain
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        let path = if path.trim().is_empty() {
            "/"
        } else {
            path.trim()
        };
        let before = self.cookies.len();
        self.cookies.retain(|cookie| {
            !(cookie.domain == domain && cookie.path == path && cookie.name == name.trim())
        });
        self.cookies.len() != before
    }

    /// Capture `Set-Cookie` values from one response. `final_url` is the URL
    /// after redirects — cookies belong to the host that actually answered.
    pub fn capture(&mut self, final_url: &str, set_cookie_values: &[String]) {
        let Ok(url) = Url::parse(final_url) else {
            return;
        };
        let Some(host) = url.host_str().map(|h| h.to_ascii_lowercase()) else {
            return;
        };
        let request_path = url.path().to_string();

        for raw in set_cookie_values {
            let mut parts = raw.split(';');
            let Some((name, value)) = parts.next().and_then(split_pair) else {
                continue;
            };
            let parts: Vec<&str> = parts.collect();

            // Domain attribute widens the match to subdomains. A Domain equal
            // to the host still matches subdomains (RFC 6265 §5.2.3) — only a
            // missing attribute makes the cookie host-only.
            let (domain, host_only) = match attribute(&parts, "domain") {
                Some(value) if !value.trim().is_empty() => {
                    let domain = value.trim_start_matches('.').to_ascii_lowercase();
                    if host == domain || host.ends_with(&format!(".{domain}")) {
                        (domain, false)
                    } else {
                        // A cookie for another site: ignore per RFC 6265 §5.3.
                        continue;
                    }
                }
                // Empty or absent Domain is ignored, leaving a host-only
                // cookie (RFC 6265 §5.2.3 and §5.3).
                _ => (host.clone(), true),
            };

            // Default path = directory of the request URL (RFC 6265 §5.1.4).
            let path = attribute(&parts, "path")
                .filter(|value| value.starts_with('/'))
                .unwrap_or_else(|| default_path(&request_path));

            let secure = has_flag(&parts, "secure");
            let parsed_max_age = max_age_attribute(&parts);
            let expires_at_ms = match parsed_max_age {
                Some(seconds) if seconds <= 0 => None,
                Some(seconds) => Some(now_ms().saturating_add(
                    u64::try_from(seconds)
                        .unwrap_or(u64::MAX)
                        .saturating_mul(1000),
                )),
                // A malformed Max-Age attribute is ignored; the cookie itself
                // is still accepted as a session cookie.
                None => None,
            };
            if parsed_max_age.is_some_and(|seconds| seconds <= 0) {
                // Max-Age<=0 is the deletion protocol: drop any existing cookie
                // with the same identity, then ignore this one.
                self.cookies.retain(|existing| {
                    !(existing.domain == domain
                        && existing.path == path
                        && existing.name == name)
                });
                continue;
            }

            let cookie = StoredCookie {
                domain,
                host_only,
                path,
                name,
                value,
                secure,
                expires_at_ms,
            };

            // Same (domain, path, name) replaces; expired entries are dropped.
            self.cookies
                .retain(|existing| !(existing.domain == cookie.domain
                    && existing.path == cookie.path
                    && existing.name == cookie.name));
            self.cookies.retain(|existing| match existing.expires_at_ms {
                Some(at) => at > now_ms(),
                None => true,
            });
            if self.cookies.len() >= MAX_COOKIES {
                self.cookies.remove(0);
            }
            self.cookies.push(cookie);
        }
    }

    /// Build the `Cookie` header value for a request URL, if any cookie
    /// matches. Returns `None` when nothing applies.
    pub fn cookie_header(&self, request_url: &str) -> Option<String> {
        let url = Url::parse(request_url).ok()?;
        let host = url.host_str()?.to_ascii_lowercase();
        let path = url.path().to_string();
        let is_secure = url.scheme() == "https";
        let now = now_ms();

        let pairs: Vec<String> = self
            .cookies
            .iter()
            .filter(|cookie| cookie.expires_at_ms.map(|at| at > now).unwrap_or(true))
            .filter(|cookie| {
                if cookie.secure && !is_secure {
                    return false;
                }
                if cookie.host_only {
                    cookie.domain == host
                } else {
                    host == cookie.domain || host.ends_with(&format!(".{}", cookie.domain))
                }
            })
            .filter(|cookie| path_match(&cookie.path, &path))
            .map(|cookie| format!("{}={}", cookie.name, cookie.value))
            .collect();

        if pairs.is_empty() {
            None
        } else {
            Some(pairs.join("; "))
        }
    }
}

/// Bridges reqwest's redirect-aware cookie hook to Reqora's public cookie
/// manager. reqwest consults this provider before every hop and feeds it each
/// intermediate response, so a Set-Cookie on a redirect is immediately
/// available to the next request in that same chain.
pub struct SharedCookieStore {
    store: Arc<Mutex<CookieStore>>,
}

impl SharedCookieStore {
    pub fn new(store: Arc<Mutex<CookieStore>>) -> Self {
        Self { store }
    }
}

impl reqwest::cookie::CookieStore for SharedCookieStore {
    fn set_cookies(
        &self,
        cookie_headers: &mut dyn Iterator<Item = &reqwest::header::HeaderValue>,
        url: &Url,
    ) {
        let values: Vec<String> = cookie_headers
            .filter_map(|value| value.to_str().ok().map(ToOwned::to_owned))
            .collect();
        if !values.is_empty()
            && let Ok(mut store) = self.store.lock()
        {
            store.capture(url.as_str(), &values);
        }
    }

    fn cookies(&self, url: &Url) -> Option<reqwest::header::HeaderValue> {
        let value = self
            .store
            .lock()
            .ok()?
            .cookie_header(url.as_str())?;
        reqwest::header::HeaderValue::from_str(&value).ok()
    }
}

/// RFC 6265 §5.1.4 default-path: drop the last segment of the request path.
fn default_path(request_path: &str) -> String {
    if !request_path.starts_with('/') {
        return "/".to_string();
    }
    match request_path.rfind('/') {
        Some(0) => "/".to_string(),
        Some(index) => request_path[..index].to_string(),
        None => "/".to_string(),
    }
}

/// True when `request_path` falls under `cookie_path` on a segment boundary.
fn path_match(cookie_path: &str, request_path: &str) -> bool {
    if cookie_path.is_empty() {
        return true;
    }
    if request_path == cookie_path {
        return true;
    }
    if let Some(rest) = request_path.strip_prefix(cookie_path) {
        // `/foo` must not match `/foobar`, only `/foobar/...`
        return cookie_path.ends_with('/') || rest.starts_with('/');
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(
        store: &mut CookieStore,
        url: &str,
        set_cookies: &[&str],
    ) {
        let values: Vec<String> = set_cookies.iter().map(|s| s.to_string()).collect();
        store.capture(url, &values);
    }

    fn store_with(url: &str, set_cookies: &[&str]) -> CookieStore {
        let mut store = CookieStore::default();
        capture(&mut store, url, set_cookies);
        store
    }

    #[test]
    fn captures_and_sends_back_basic_cookie() {
        let store = store_with("http://a.test/login", &["sid=abc123; Path=/"]);
        assert_eq!(
            store.cookie_header("http://a.test/dashboard").as_deref(),
            Some("sid=abc123")
        );
    }

    #[test]
    fn retire_expired_removes_expired_rows_only() {
        let mut store = CookieStore::default();
        let now = crate::time::now_millis();
        store
            .upsert(StoredCookie {
                domain: "a.test".into(), host_only: true, path: "/".into(), name: "live".into(),
                value: "1".into(), secure: false, expires_at_ms: Some(now + 1000),
            })
            .unwrap();
        store
            .upsert(StoredCookie {
                domain: "a.test".into(), host_only: true, path: "/".into(), name: "session".into(),
                value: "2".into(), secure: false, expires_at_ms: None,
            })
            .unwrap();
        assert_eq!(store.retire_expired(), 0);
        store.cookies[0].expires_at_ms = Some(now - 1);
        assert_eq!(store.retire_expired(), 1);
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.list()[0].name, "session");
    }

    #[test]
    fn host_only_cookie_does_not_match_subdomains() {
        let store = store_with("http://a.test/x", &["sid=1"]);
        assert!(store.cookie_header("http://a.test/y").is_some());
        assert!(store.cookie_header("http://www.a.test/y").is_none());
    }

    #[test]
    fn domain_attribute_matches_subdomains() {
        let store = store_with("http://a.test/x", &["sid=1; Domain=a.test"]);
        assert_eq!(
            store.cookie_header("http://api.a.test/y").as_deref(),
            Some("sid=1")
        );
    }

    #[test]
    fn foreign_domain_attribute_is_ignored() {
        let store = store_with("http://a.test/x", &["sid=1; Domain=evil.test"]);
        assert_eq!(store.list().len(), 0);
        assert!(store.cookie_header("http://evil.test/y").is_none());
    }

    #[test]
    fn default_path_is_the_request_directory() {
        let store = store_with("http://a.test/api/v1/login", &["sid=1"]);
        // Same directory subtree matches…
        assert!(store.cookie_header("http://a.test/api/v1/me").is_some());
        // …the parent does not.
        assert!(store.cookie_header("http://a.test/api/other").is_none());
    }

    #[test]
    fn path_match_respects_segment_boundaries() {
        assert!(!path_match("/foo", "/foobar"));
        assert!(path_match("/foo", "/foo/bar"));
        assert!(path_match("/", "/anything"));
        assert!(path_match("/foo/", "/foo/bar"));
    }

    #[test]
    fn max_age_expiry_drops_the_cookie() {
        let mut store = store_with("http://a.test/x", &["gone=1; Max-Age=1"]);
        assert!(store.cookie_header("http://a.test/x").is_some());
        // Force-expire by rewriting the timestamp into the past.
        store.cookies[0].expires_at_ms = Some(now_ms().saturating_sub(1));
        assert!(store.cookie_header("http://a.test/x").is_none());
        capture(&mut store, "http://a.test/x", &["new=2"]);
        assert_eq!(store.list().len(), 1, "expired entry must be collected");
    }

    #[test]
    fn max_age_zero_discards_immediately() {
        let mut store = store_with("http://a.test/x", &["kept=1"]);
        capture(&mut store, "http://a.test/x", &["kept=; Max-Age=0"]);
        assert_eq!(store.list().len(), 0);
    }

    #[test]
    fn malformed_max_age_is_ignored_instead_of_deleting_the_cookie() {
        let mut store = store_with("http://a.test/x", &["sid=old; Path=/"]);
        capture(&mut store, "http://a.test/x", &["sid=new; Path=/; Max-Age=garbage"]);
        assert_eq!(store.list().len(), 1);
        assert_eq!(
            store.cookie_header("http://a.test/y").as_deref(),
            Some("sid=new")
        );
    }

    #[test]
    fn repeated_max_age_uses_later_valid_values_and_ignores_malformed_ones() {
        let mut store = store_with("http://a.test/x", &["sid=old; Path=/"]);
        capture(
            &mut store,
            "http://a.test/x",
            &["sid=zero; Path=/; Max-Age=3600; Max-Age=0"],
        );
        assert!(store.list().is_empty());

        capture(
            &mut store,
            "http://a.test/x",
            &["sid=valid; Path=/; Max-Age=0; Max-Age=3600"],
        );
        assert_eq!(
            store.cookie_header("http://a.test/y").as_deref(),
            Some("sid=valid")
        );

        capture(
            &mut store,
            "http://a.test/x",
            &["sid=still-valid; Path=/; Max-Age=3600; Max-Age=bad"],
        );
        assert_eq!(
            store.cookie_header("http://a.test/y").as_deref(),
            Some("sid=still-valid")
        );
    }

    #[test]
    fn invalid_path_and_empty_domain_follow_rfc_cookie_defaults() {
        let mut store = store_with("http://a.test/api/login", &["sid=1; Path=relative"]);
        assert_eq!(store.list()[0].path, "/api");
        assert!(store.cookie_header("http://a.test/api/me").is_some());
        assert!(store.cookie_header("http://a.test/other").is_none());

        capture(&mut store, "http://a.test/api/login", &["bad=1; Domain="]);
        let bad = store
            .list()
            .into_iter()
            .find(|cookie| cookie.name == "bad")
            .expect("an empty Domain attribute is ignored, not the cookie");
        assert!(bad.host_only);
        assert!(store.cookie_header("http://api.a.test/api/me").is_none());
    }

    #[test]
    fn secure_cookie_never_travels_over_http() {
        let store = store_with("https://a.test/x", &["tok=1; Secure"]);
        assert!(store.cookie_header("https://a.test/y").is_some());
        assert!(store.cookie_header("http://a.test/y").is_none());
    }

    #[test]
    fn same_name_replaces_older_value() {
        let mut store = store_with("http://a.test/x", &["sid=old; Path=/"]);
        capture(&mut store, "http://a.test/y", &["sid=new; Path=/"]);
        assert_eq!(store.list().len(), 1);
        assert_eq!(
            store.cookie_header("http://a.test/z").as_deref(),
            Some("sid=new")
        );
    }

    #[test]
    fn multiple_cookies_join_with_semicolons() {
        let mut store = CookieStore::default();
        capture(
            &mut store,
            "http://a.test/x",
            &["a=1; Path=/", "b=2; Path=/"],
        );
        let header = store.cookie_header("http://a.test/y").unwrap();
        assert!(header.contains("a=1") && header.contains("b=2"));
        assert!(header.matches(';').count() == 1);
    }

    #[test]
    fn clear_all_empties_the_store() {
        let mut store = store_with("http://a.test/x", &["a=1"]);
        store.clear_all();
        assert!(store.list().is_empty());
        assert!(store.cookie_header("http://a.test/y").is_none());
    }

    #[test]
    fn malformed_set_cookie_is_skipped() {
        let store = store_with("http://a.test/x", &["", "novalue", "=novar", "ok=1"]);
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.list()[0].name, "ok");
    }

    #[test]
    fn jar_is_capped_at_max_cookies() {
        let mut store = CookieStore::default();
        let mut set = Vec::new();
        for i in 0..(MAX_COOKIES + 50) {
            set.push(format!("c{i}=v{i}; Path=/"));
        }
        let refs: Vec<String> = set.clone();
        store.capture("http://a.test/x", &refs);
        assert_eq!(store.list().len(), MAX_COOKIES);
    }

    #[test]
    fn manual_upsert_normalizes_replaces_and_removes() {
        let mut store = CookieStore::default();
        let saved = store
            .upsert(StoredCookie {
                domain: ".Example.TEST".into(),
                host_only: false,
                path: "".into(),
                name: "sid".into(),
                value: "old".into(),
                secure: true,
                expires_at_ms: None,
            })
            .unwrap();
        assert_eq!(saved.domain, "example.test");
        assert_eq!(saved.path, "/");
        assert_eq!(
            store.cookie_header("https://api.example.test/me").as_deref(),
            Some("sid=old")
        );
        assert!(store.cookie_header("http://api.example.test/me").is_none());

        store
            .upsert(StoredCookie {
                domain: "example.test".into(),
                host_only: false,
                path: "/".into(),
                name: "sid".into(),
                value: "new".into(),
                secure: false,
                expires_at_ms: None,
            })
            .unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(
            store.cookie_header("http://api.example.test/me").as_deref(),
            Some("sid=new")
        );
        assert!(store.remove(".EXAMPLE.test", "", "sid"));
        assert!(store.list().is_empty());
        assert!(!store.remove("example.test", "/", "sid"));
    }

    #[test]
    fn manual_upsert_rejects_values_that_could_corrupt_headers() {
        let mut store = CookieStore::default();
        let base = StoredCookie {
            domain: "example.test".into(),
            host_only: true,
            path: "/".into(),
            name: "sid".into(),
            value: "ok".into(),
            secure: false,
            expires_at_ms: None,
        };
        for bad in [
            StoredCookie {
                name: "bad name".into(),
                ..base.clone()
            },
            StoredCookie {
                path: "relative".into(),
                ..base.clone()
            },
            StoredCookie {
                value: "x\r\nInjected: yes".into(),
                ..base.clone()
            },
            StoredCookie {
                domain: "example.test/path".into(),
                ..base
            },
        ] {
            assert!(matches!(
                store.upsert(bad),
                Err(AppError::InvalidInput(_))
            ));
        }
        assert!(store.list().is_empty());
    }
}
