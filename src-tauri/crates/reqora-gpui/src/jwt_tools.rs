//! Local JWT inspection for the bearer-token editor (Web `lib/jwt.ts`).
//!
//! Only decodes the compact JWS/JWT representation. It never verifies the
//! signature, never talks to the network, and never logs the token. Parsing is
//! bounded so a pasted blob cannot freeze the editor.

use serde_json::Value;

use crate::codec_tools::{decode_base64, decode_utf8_lossy};

pub const MAX_TOKEN_CHARS: usize = 16_384;
pub const MAX_CLAIMS: usize = 60;
pub const DEFAULT_SKEW_SECONDS: i64 = 60;

#[derive(Clone, Debug)]
pub struct JwtInspection {
    pub ok: bool,
    /// `valid` | `expired` | `notYetValid` | `unknown`
    pub status: String,
    /// `empty` | `template` | `tooLong` | `shape` | `base64` | `json`
    pub reason: Option<String>,
    pub header: Option<Value>,
    pub payload: Option<Value>,
    pub signature_bytes: usize,
    pub expires_at: Option<i64>,
    pub issued_at: Option<i64>,
    pub not_before: Option<i64>,
    pub warnings: Vec<String>,
}

impl JwtInspection {
    fn empty(reason: &str) -> Self {
        Self {
            ok: false,
            status: "unknown".into(),
            reason: Some(reason.into()),
            header: None,
            payload: None,
            signature_bytes: 0,
            expires_at: None,
            issued_at: None,
            not_before: None,
            warnings: Vec::new(),
        }
    }
}

fn decode_segment(segment: &str) -> Option<String> {
    let bytes = decode_base64(segment)?;
    Some(decode_utf8_lossy(&bytes))
}

fn number_claim(value: Option<&Value>) -> Option<i64> {
    let raw = match value? {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                0.0
            } else {
                trimmed.parse::<f64>().ok()?
            }
        }
        _ => return None,
    };
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    Some(if raw < 1e12 { (raw * 1000.0) as i64 } else { raw as i64 })
}

fn limited_record(value: Value) -> Option<Value> {
    match value {
        Value::Object(map) => {
            let limited: serde_json::Map<String, Value> = map.into_iter().take(MAX_CLAIMS).collect();
            Some(Value::Object(limited))
        }
        _ => None,
    }
}

pub fn inspect_jwt(token: &str, now_ms: i64, skew_seconds: i64) -> JwtInspection {
    let raw = token.trim();
    if raw.is_empty() {
        return JwtInspection::empty("empty");
    }
    if raw.contains("{{") || raw.contains("}}") {
        return JwtInspection::empty("template");
    }
    if raw.chars().count() > MAX_TOKEN_CHARS {
        return JwtInspection::empty("tooLong");
    }
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.len() != 3 || parts[0].is_empty() || parts[1].is_empty() {
        return JwtInspection::empty("shape");
    }
    let (header_part, payload_part, signature_part) = (parts[0], parts[1], parts[2]);
    if signature_part.len() % 4 == 1 {
        return JwtInspection::empty("base64");
    }
    let header = decode_segment(header_part)
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(limited_record);
    let payload = decode_segment(payload_part)
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(limited_record);
    let (header, payload) = match (header, payload) {
        (Some(header), Some(payload)) => (header, payload),
        _ => return JwtInspection::empty("json"),
    };

    let mut warnings = Vec::new();
    let signature_bytes = (signature_part.len() * 3) / 4;
    if signature_bytes == 0 {
        warnings.push("alg=none or empty signature".to_string());
    }
    let expires_at = number_claim(payload.get("exp"));
    let issued_at = number_claim(payload.get("iat"));
    let not_before = number_claim(payload.get("nbf"));
    let skew_ms = skew_seconds.max(0).saturating_mul(1000);

    let status = if let Some(nbf) = not_before
        && now_ms < nbf.saturating_sub(skew_ms)
    {
        "notYetValid"
    } else if let Some(iat) = issued_at
        && now_ms < iat.saturating_sub(skew_ms)
    {
        "notYetValid"
    } else if let Some(exp) = expires_at {
        if now_ms > exp.saturating_add(skew_ms) {
            "expired"
        } else {
            "valid"
        }
    } else {
        "unknown"
    };

    JwtInspection {
        ok: true,
        status: status.into(),
        reason: None,
        header: Some(header),
        payload: Some(payload),
        signature_bytes,
        expires_at,
        issued_at,
        not_before,
        warnings,
    }
}

/// UTC ISO-8601 like JavaScript `new Date(ms).toISOString()`.
pub fn iso_from_ms(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000);
    let hours = rem / 3_600_000;
    let minutes = (rem % 3_600_000) / 60_000;
    let seconds = (rem % 60_000) / 1000;
    let millis = rem % 1000;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{seconds:02}.{millis:03}Z")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec_tools::encode_base64url;
    use serde_json::json;

    fn token(header: Value, payload: Value, signature: &str) -> String {
        let h = encode_base64url(header.to_string().as_bytes());
        let p = encode_base64url(payload.to_string().as_bytes());
        format!("{h}.{p}.{signature}")
    }

    #[test]
    fn rejects_empty_template_and_shape_tokens() {
        assert_eq!(inspect_jwt("", 0, 60).reason.as_deref(), Some("empty"));
        assert_eq!(inspect_jwt("{{jwt}}", 0, 60).reason.as_deref(), Some("template"));
        assert_eq!(inspect_jwt("abc.def", 0, 60).reason.as_deref(), Some("shape"));
        let long = "a".repeat(MAX_TOKEN_CHARS + 1);
        assert_eq!(inspect_jwt(&long, 0, 60).reason.as_deref(), Some("tooLong"));
        assert_eq!(inspect_jwt("a.b.c", 0, 60).reason.as_deref(), Some("base64"));
        assert_eq!(inspect_jwt("a.b.cc", 0, 60).reason.as_deref(), Some("json"));
    }

    #[test]
    fn reports_valid_expired_and_not_yet_valid_with_skew() {
        let now = 1_700_000_000_000i64;
        let valid = token(json!({"alg":"HS256"}), json!({"exp": 1_700_000_100i64, "iat": 1_700_000_000i64}), "c2ln");
        let inspection = inspect_jwt(&valid, now, 60);
        assert!(inspection.ok);
        assert_eq!(inspection.status, "valid");
        assert_eq!(inspection.expires_at, Some(1_700_000_100_000));
        assert_eq!(inspection.issued_at, Some(1_700_000_000_000));
        assert!(inspection.warnings.is_empty());

        let expired = token(json!({"alg":"HS256"}), json!({"exp": 1_699_999_000i64}), "c2ln");
        assert_eq!(inspect_jwt(&expired, now, 60).status, "expired");

        // Inside the 60s skew window an expired token is still "valid".
        let near = token(json!({"alg":"HS256"}), json!({"exp": 1_699_999_970i64}), "c2ln");
        assert_eq!(inspect_jwt(&near, now, 60).status, "valid");

        let future = token(json!({"alg":"HS256"}), json!({"nbf": 1_700_000_120i64}), "c2ln");
        assert_eq!(inspect_jwt(&future, now, 60).status, "notYetValid");
    }

    #[test]
    fn empty_signature_warns_and_missing_claims_are_unknown() {
        let empty_sig = token(json!({"alg":"none"}), json!({"sub":"u"}), "");
        let inspection = inspect_jwt(&empty_sig, 0, 60);
        assert!(inspection.ok);
        assert_eq!(inspection.status, "unknown");
        assert_eq!(inspection.signature_bytes, 0);
        assert_eq!(inspection.warnings, vec!["alg=none or empty signature".to_string()]);
    }

    #[test]
    fn numeric_string_claims_and_iso_formatting() {
        let now = 1_700_000_000_000i64;
        let t = token(json!({"alg":"HS256"}), json!({"exp": "1700000100"}), "c2ln");
        let inspection = inspect_jwt(&t, now, 0);
        assert_eq!(inspection.expires_at, Some(1_700_000_100_000));
        assert_eq!(iso_from_ms(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_from_ms(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
    }
}
