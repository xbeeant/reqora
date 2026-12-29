//! Export/log redaction mirroring `src/lib/redact.ts` and
//! `src/lib/privateValues.ts`.
//!
//! Web redacts share snapshots and free text before anything leaves the
//! device (export, docs site, logs). The native shell reuses the same policy:
//! structured credentials are blanked (shape preserved), `KeyValue.secret`
//! tri-state overrides apply (`true` always redact, `false` explicit share),
//! and free text gets known secret shapes plus fail-closed assignment masking.

use regex::{Captures, Regex};
use serde_json::Value;
use std::sync::OnceLock;

fn regex(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("redact regex"))
}

/// Whether a field/key name conventionally carries a credential
/// (shared by snapshot redaction and credential restore).
pub fn is_sensitive_name(name: &str) -> bool {
    sensitive_name().is_match(name)
}

fn sensitive_name() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"(?i)(authorization|proxy-authorization|cookie|set-cookie|api[_-]?key|token|secret|password|passwd|pwd|credential|private[_-]?key|client[_-]?secret|access[_-]?key|session[_-]?id)")
}

fn sensitive_key_word() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(
        &R,
        r"(?i)(?:authorization|proxy-authorization|cookie|set-cookie|api[_-]?key|token|secret|password|passwd|pwd|credential|private[_-]?key|access[_-]?key|client[_-]?secret|refresh[_-]?token|connection[_-]?string|dsn|bearer|密钥|口令|密码|令牌|凭据)",
    )
}

fn placeholder_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"\{\{[^{}]{0,80}\}\}")
}

fn sentinel_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"\u{0}RQ(\d+)\u{0}")
}

fn long_token_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"[A-Za-z0-9+/=_-]{24,}")
}

fn uuid_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"^\{?[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\}?$")
}

fn safe_value_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"(?i)^(?:bearer|basic|digest|ntlm|hawk|oauth|token|aws4-hmac-sha256|none|null|true|false|undefined)$")
}

fn plain_url_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r#"(?i)^(?:https?|wss?|ftp)://[^\s'"`<>@]*$"#)
}

fn path_url_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r#"^//[^\s<>'"`]*$"#)
}

fn redacted_marker_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"<redacted[^>]*>|\[REDACTED\]")
}

fn cjk_or_alnum_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"[A-Za-z0-9\u{4e00}-\u{9fa5}]")
}

fn lowercase_run_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"[a-z]{8}")
}

fn known_prefix_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"^(?:eyJ|sk-|pk-|rk-|AKIA|ASIA|gh[pousr]_|glpat-|xox[baprs]-|AIza|SG\.|npm_)")
}

fn assignment_patterns() -> &'static [(&'static str, Regex)] {
    // The regex is compiled once and the key/separator/value groups are
    // always groups 1, 2, 3 (or key=1, sep=2, q=3, value=4 for quoted rows).
    static P: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    P.get_or_init(|| {
        vec![
            (
                "quoted_double",
                Regex::new(r#""([^"]{1,80})"([ \t]*(?::=?|=|：)[ \t]*)(["'`])([^"'`]*)["'`]"#)
                    .expect("regex"),
            ),
            (
                "quoted_single",
                Regex::new(r#"'([^']{1,80})'([ \t]*(?::=?|=|：)[ \t]*)(["'`])([^"'`]*)["'`]"#)
                    .expect("regex"),
            ),
            (
                "bare_quoted",
                Regex::new(
                    r#"([A-Za-z_\u{4e00}-\u{9fa5}][\w.\-\u{4e00}-\u{9fa5}]*)([ \t]*(?::=?|=|：)[ \t]*)(["'`])([^"'`]*)["'`]"#,
                )
                .expect("regex"),
            ),
            (
                "line",
                Regex::new(
                    r#"([A-Za-z_\u{4e00}-\u{9fa5}][\w.\-\u{4e00}-\u{9fa5}]*)([ \t]*[:：][ \t]*)([^\r\n<>"'`]+)"#,
                )
                .expect("regex"),
            ),
            (
                "plain",
                Regex::new(
                    r#"([A-Za-z_\u{4e00}-\u{9fa5}][\w.\-\u{4e00}-\u{9fa5}]*)([ \t]*=[ \t]*)([^\s,;{}\[\]"'`&<>#]+)"#,
                )
                .expect("regex"),
            ),
        ]
    })
}

fn placeholder_for_key(key: &str) -> &'static str {
    let k = key.trim_matches(|c| c == '"' || c == '\'').to_lowercase();
    if k.contains("passwd") || k.contains("password") || k.contains("pwd") || k.contains("口令") || k.contains("密码") {
        "{{password}}"
    } else if k.contains("cookie") {
        "{{cookie}}"
    } else if k.contains("authorization") || k.contains("bearer") {
        "{{authorization}}"
    } else if k.contains("credential") || k.contains("凭据") {
        "{{credential}}"
    } else if k.contains("connection") || k.contains("dsn") {
        "{{connection_string}}"
    } else if k.contains("token") || k.contains("令牌") {
        "{{token}}"
    } else if k.contains("secret") {
        "{{secret}}"
    } else if k.contains("key") || k.contains("密钥") {
        "{{key}}"
    } else {
        "{{secret}}"
    }
}

/// Values that must be left untouched: existing markers, templates, plain
/// punctuation, auth scheme words and ordinary URLs.
fn is_safe_value(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return true;
    }
    if redacted_marker_re().is_match(trimmed)
        || trimmed.contains("[REDACTED]")
        || placeholder_re().is_match(trimmed)
        || trimmed.contains('\u{0}')
    {
        return true;
    }
    if !cjk_or_alnum_re().is_match(trimmed) {
        return true;
    }
    if safe_value_re().is_match(trimmed) {
        return true;
    }
    if plain_url_re().is_match(trimmed) {
        return true;
    }
    if path_url_re().is_match(trimmed) {
        return true;
    }
    false
}

fn is_random_looking(token: &str) -> bool {
    if uuid_re().is_match(token) {
        return false;
    }
    if known_prefix_re().is_match(token) {
        return true;
    }
    let has_upper = token.chars().any(|c| c.is_ascii_uppercase());
    let has_lower = token.chars().any(|c| c.is_ascii_lowercase());
    let has_digit = token.chars().any(|c| c.is_ascii_digit());
    let has_base64_punct = token.contains('+') || token.contains('=');
    if token.len() >= 32 && token.chars().all(|c| c.is_ascii_hexdigit()) {
        return true;
    }
    if !has_base64_punct && lowercase_run_re().is_match(token) {
        return false;
    }
    if has_upper && has_lower && has_digit {
        return true;
    }
    token.len() >= 28 && (has_base64_punct || (has_upper && has_lower))
}

fn scrub_value_tokens(value: &str) -> String {
    long_token_re()
        .replace_all(value, |caps: &Captures| {
            let Some(matched) = caps.get(0) else { return String::new(); };
            let token = matched.as_str();
            if !is_random_looking(token) {
                return token.to_string();
            }
            if matched.start() > 0 && value.as_bytes().get(matched.start() - 1) == Some(&b'/') {
                return token.to_string();
            }
            "<redacted-secret>".to_string()
        })
        .into_owned()
}

fn looks_like_code_identifier(key: &str) -> bool {
    let clean = key.trim_matches(|c| c == '"' || c == '\'');
    let bytes: Vec<char> = clean.chars().collect();
    let has_camel = bytes.windows(2).any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase());
    clean.chars().count() >= 20
        && clean.chars().filter(|c| c.is_ascii_lowercase()).count() >= 3
        && (has_camel || clean.contains('_'))
}

fn masked_value(key: &str, value: &str) -> Option<String> {
    if is_safe_value(value) {
        return None;
    }
    let clean_key = key.trim_matches(|c| c == '"' || c == '\'');
    if sensitive_key_word().is_match(clean_key) && !looks_like_code_identifier(clean_key) {
        return Some(placeholder_for_key(clean_key).to_string());
    }
    let scrubbed = scrub_value_tokens(value);
    if scrubbed == value {
        None
    } else {
        Some(scrubbed)
    }
}

fn known_patterns() -> &'static Vec<Regex> {
    static P: OnceLock<Vec<Regex>> = OnceLock::new();
    P.get_or_init(|| {
        vec![
            Regex::new(r"-----BEGIN (?:RSA |EC |)?PRIVATE KEY-----[\s\S]*?-----END (?:RSA |EC |)?PRIVATE KEY-----").expect("regex"),
            Regex::new(r"(?i)x-amz-security-token\s*[:=]\s*[A-Za-z0-9+/=_-]{8,}").expect("regex"),
            Regex::new(r#"(?i)\brefresh_token=[^\s&"'`]+"#).expect("regex"),
            Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b").expect("regex"),
            Regex::new(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b").expect("regex"),
            Regex::new(r"\b(?:sk|pk|rk)-[A-Za-z0-9_-]{16,}\b").expect("regex"),
            Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{12,}").expect("regex"),
            Regex::new(r#"(?i)\b(?:mysql|mariadb|postgresql|postgres|mongodb(?:\+srv)?|redis|rediss|amqp|amqps)://[^\s"'`<>]+"#).expect("regex"),
            Regex::new(
                r#"(?i)\b(?:gh[pousr]_[A-Za-z0-9_]{20,}|glpat-[A-Za-z0-9_-]{16,}|xox[baprs]-[A-Za-z0-9-]{16,}|AIza[0-9A-Za-z_-]{30,}|SG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}|npm_[A-Za-z0-9]{30,})\b"#,
            )
            .expect("regex"),
        ]
    })
}

fn query_secret_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(
        &R,
        r#"(?i)([?&][\w.-]*(?:token|key|secret|password|signature|sig)[\w.-]*=)[^&#\s"'`<>]+"#,
    )
}

fn url_userinfo_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r#"(//)[^/@\s"'`]+:[^/@\s"'`]+@"#)
}

/// Redact live credentials in free text: known shapes, then fail-closed
/// assignment masking (sensitive key names + unknown high-entropy tokens).
pub fn redact_free_text(input: &str) -> String {
    // Protect `{{template}}` placeholders with sentinels first.
    let mut placeholders: Vec<String> = Vec::new();
    let mut output = placeholder_re()
        .replace_all(input, |caps: &Captures| {
            placeholders.push(caps[0].to_string());
            format!("\u{0}RQ{}\u{0}", placeholders.len() - 1)
        })
        .into_owned();

    let patterns = known_patterns();
    let replacements = [
        "<redacted-private-key>",
        "x-amz-security-token: <redacted>",
        "refresh_token=<redacted>",
        "<redacted-jwt>",
        "<redacted-key>",
        "<redacted-key>",
        "Bearer <redacted>",
        "<redacted-connection>",
        "<redacted-key>",
    ];
    for (regex, replacement) in patterns.iter().zip(replacements) {
        output = regex.replace_all(&output, replacement).into_owned();
    }
    output = query_secret_re()
        .replace_all(&output, |caps: &Captures| format!("{}<redacted>", &caps[1]))
        .into_owned();
    output = url_userinfo_re()
        .replace_all(&output, |caps: &Captures| format!("{}<redacted>@", &caps[1]))
        .into_owned();

    for (kind, regex) in assignment_patterns() {
        output = regex
            .replace_all(&output, |caps: &Captures| {
                let quoted = matches!(*kind, "quoted_double" | "quoted_single" | "bare_quoted");
                let (key, sep, quote, value) = if quoted {
                    (caps[1].to_string(), caps[2].to_string(), caps[3].to_string(), caps[4].to_string())
                } else {
                    (caps[1].to_string(), caps[2].to_string(), String::new(), caps[3].to_string())
                };
                let Some(masked) = masked_value(&key, &value) else {
                    return caps[0].to_string();
                };
                if *kind == "quoted_double" || *kind == "quoted_single" {
                    let open = if *kind == "quoted_double" { '"' } else { '\'' };
                    format!("{open}{key}{open}{sep}{quote}{masked}{quote}")
                } else if *kind == "bare_quoted" {
                    format!("{key}{sep}{quote}{masked}{quote}")
                } else {
                    format!("{key}{sep}{masked}")
                }
            })
            .into_owned();
    }

    sentinel_re()
        .replace_all(&output, |caps: &Captures| {
            let index: usize = caps[1].parse().unwrap_or(usize::MAX);
            placeholders.get(index).cloned().unwrap_or_else(|| "{{var}}".to_string())
        })
        .into_owned()
}

/// Blank every string field of an auth object except identifiers/endpoints
/// (`AUTH_SAFE_FIELDS`), fail-closed for everything else.
pub fn redact_auth(auth: &Value) -> Value {
    let Some(source) = auth.as_object() else {
        return Value::Object(Default::default());
    };
    let extended = matches!(
        source.get("type").and_then(Value::as_str),
        Some("oauth2" | "awsSigV4" | "mtls")
    );
    let mut result = serde_json::Map::new();
    for (key, value) in source {
        const AUTH_SAFE_FIELDS: &[&str] = &[
            "type", "location", "key", "username", "tokenUrl", "authUrl", "authorizationUrl",
            "accessTokenUrl", "scope", "audience", "realm", "callbackUrl", "redirectUri", "grant",
            "region", "service", "tokenType", "tokenPrefix", "clientAuth", "minTlsVersion", "serverName",
        ];
        const AUTH_SECRET_FIELDS: &[&str] = &[
            "clientSecret", "secretAccessKey", "sessionToken", "accessToken", "refreshToken",
            "code", "codeVerifier", "keyPem", "certPem", "caPem", "p12Base64", "passphrase",
            "password", "username", "value", "token", "state",
        ];
        let next = if extended && AUTH_SECRET_FIELDS.contains(&key.as_str()) {
            if value.is_string() { Value::String(String::new()) } else { value.clone() }
        } else if AUTH_SAFE_FIELDS.contains(&key.as_str()) {
            if let Some(text) = value.as_str() {
                Value::String(redact_free_text(text))
            } else {
                value.clone()
            }
        } else if value.is_string() {
            Value::String(String::new())
        } else {
            value.clone()
        };
        result.insert(key.clone(), next);
    }
    Value::Object(result)
}

fn is_key_value(record: &serde_json::Map<String, Value>) -> bool {
    record.get("key").is_some_and(Value::is_string)
        && record.get("value").is_some_and(Value::is_string)
}

fn is_db_config(record: &serde_json::Map<String, Value>) -> bool {
    record.get("sql").is_some_and(Value::is_string) && record.contains_key("url")
}

fn redact_transport(value: &serde_json::Map<String, Value>) -> Value {
    let mut result = serde_json::Map::new();
    for (key, raw) in value {
        let next = if (key == "username" || key == "password") && raw.is_string() {
            Value::String(String::new())
        } else {
            walk(raw, key)
        };
        result.insert(key.clone(), next);
    }
    Value::Object(result)
}

fn walk(value: &Value, key_hint: &str) -> Value {
    match value {
        Value::String(text) => {
            if !key_hint.is_empty() && sensitive_name().is_match(key_hint) {
                Value::String(String::new())
            } else {
                Value::String(redact_free_text(text))
            }
        }
        Value::Array(items) => Value::Array(items.iter().map(|item| walk(item, key_hint)).collect()),
        Value::Object(record) => {
            let key_value = is_key_value(record);
            let override_flag = record.get("secret").and_then(Value::as_bool);
            let force_share = key_value && override_flag == Some(false);
            let force_redact = key_value
                && (override_flag == Some(true)
                    || (override_flag.is_none()
                        && record.get("key").and_then(Value::as_str).is_some_and(|row_key| sensitive_name().is_match(row_key))));
            let db_config = is_db_config(record);
            let mut result = serde_json::Map::new();
            let empty_map = serde_json::Map::new();
            for (key, raw) in record {
                let next = if (key == "soap" || key == "mqtt") && raw.is_object() {
                    redact_transport(raw.as_object().unwrap_or(&empty_map))
                } else if key == "auth" && raw.as_object().is_some_and(|a| a.get("type").is_some_and(Value::is_string)) {
                    redact_auth(raw)
                } else if db_config && key == "url" {
                    Value::String(String::new())
                } else if force_share && key == "value" {
                    raw.clone()
                } else if force_redact && key == "value" {
                    Value::String(String::new())
                } else {
                    walk(raw, key)
                };
                result.insert(key.clone(), next);
            }
            Value::Object(result)
        }
        other => other.clone(),
    }
}

/// Deep-copy a snapshot with every credential-shaped value removed. The
/// input is never mutated, so local persistence keeps real values.
pub fn redact_snapshot(input: &Value) -> Value {
    walk(input, "")
}

/// Blank `value` on KeyValue rows flagged `secret: true`, keeping row shape
/// (used by environment export, matching `blankPrivateRows`).
pub fn blank_private_rows(rows: &[Value]) -> Vec<Value> {
    rows.iter()
        .map(|row| {
            let mut row = row.clone();
            if row.get("secret").and_then(Value::as_bool) == Some(true)
                && let Some(obj) = row.as_object_mut()
            {
                obj.insert("value".into(), Value::String(String::new()));
            }
            row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redact_free_text_masks_tokens_placeholders_and_assignments() {
        assert_eq!(redact_free_text("Authorization: Bearer abcdefghijklmnop"), "Authorization: Bearer <redacted>");
        assert!(redact_free_text("https://api.test/x?token=abc123&page=2").contains("token=<redacted>"));
        assert!(redact_free_text("https://api.test/x?token=abc123&page=2").contains("page=2"));
        assert_eq!(redact_free_text("password=supersecret"), "password={{password}}");
        assert_eq!(redact_free_text("{{token}}"), "{{token}}");
        assert_eq!(redact_free_text("token: {{token}}"), "token: {{token}}");
    }

    #[test]
    fn redact_snapshot_blanks_credentials_and_respects_secret_tristate() {
        let snapshot = json!({
            "environments": [{
                "id": "e1", "name": "env",
                "variables": [
                    { "id": "v1", "key": "API_TOKEN", "value": "abc", "enabled": true, "secret": true },
                    { "id": "v2", "key": "BASE", "value": "https://api.test", "enabled": true, "secret": false },
                    { "id": "v3", "key": "token", "value": "raw", "enabled": true }
                ]
            }],
            "collections": [{ "id": "c", "items": [{
                "id": "r", "url": "https://user:pass@api.test/x",
                "headers": [{ "id": "h1", "key": "Authorization", "value": "Bearer abcdefghijklmnop" }],
                "auth": { "type": "oauth2", "clientSecret": "s3", "tokenUrl": "https://api.test/token", "username": "u" }
            }]}],
            "mcp": { "headers": { "Authorization": "Bearer abcdefghijklmnop" } },
            "soap": { "username": "u", "password": "p", "endpoint": "https://api.test" }
        });
        let redacted = redact_snapshot(&snapshot);
        // secret tri-state
        assert_eq!(redacted["environments"][0]["variables"][0]["value"], "");
        assert_eq!(redacted["environments"][0]["variables"][1]["value"], "https://api.test");
        assert_eq!(redacted["environments"][0]["variables"][2]["value"], "");
        // auth: secret blanked, safe endpoint kept
        assert_eq!(redacted["collections"][0]["items"][0]["auth"]["clientSecret"], "");
        assert_eq!(redacted["collections"][0]["items"][0]["auth"]["username"], "");
        assert_eq!(redacted["collections"][0]["items"][0]["auth"]["tokenUrl"], "https://api.test/token");
        // URL userinfo redacted, header kept (walk does not blank non-auth rows)
        assert!(redacted["collections"][0]["items"][0]["url"].as_str().unwrap().contains("<redacted>@"));
        // transport username/password blanked
        assert_eq!(redacted["soap"]["username"], "");
        assert_eq!(redacted["soap"]["password"], "");
        assert_eq!(redacted["soap"]["endpoint"], "https://api.test");
        // original untouched
        assert_eq!(snapshot["environments"][0]["variables"][0]["value"], "abc");
    }

    #[test]
    fn blank_private_rows_keeps_shape_and_only_blanks_secret_true() {
        let rows = vec![
            json!({ "id": "v1", "key": "A", "value": "1", "enabled": true, "secret": true }),
            json!({ "id": "v2", "key": "B", "value": "2", "enabled": true, "secret": false }),
            json!({ "id": "v3", "key": "C", "value": "3", "enabled": true }),
        ];
        let out = blank_private_rows(&rows);
        assert_eq!(out[0]["value"], "");
        assert_eq!(out[0]["secret"], true);
        assert_eq!(out[1]["value"], "2");
        assert_eq!(out[2]["value"], "3");
    }
}
