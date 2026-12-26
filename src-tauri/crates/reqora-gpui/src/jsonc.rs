//! JSON-with-comments support (Yaak-style JSONC) matching Web `lib/jsonc.ts`.
//!
//! Comments are blanked out with spaces rather than deleted, so character
//! offsets and line numbers stay aligned with the original text. Strings are
//! never touched, so URLs like `https://x/y` survive unchanged.

/// Remove both comment styles outside JSON strings (slashes and block form).
pub fn strip_json_comments(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut quote = false;
    let mut escaped = false;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if quote {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quote = false;
            }
            index += 1;
            continue;
        }
        if ch == '"' {
            quote = true;
            out.push(ch);
            index += 1;
            continue;
        }
        if ch == '/' && chars.get(index + 1) == Some(&'/') {
            out.push_str("  ");
            index += 2;
            while index < chars.len() && chars[index] != '\n' && chars[index] != '\r' {
                out.push(' ');
                index += 1;
            }
            continue;
        }
        if ch == '/' && chars.get(index + 1) == Some(&'*') {
            out.push_str("  ");
            index += 2;
            while index < chars.len()
                && !(chars[index] == '*' && chars.get(index + 1) == Some(&'/'))
            {
                let inner = chars[index];
                out.push(if inner == '\n' || inner == '\r' { inner } else { ' ' });
                index += 1;
            }
            if index < chars.len() {
                out.push_str("  ");
                index += 2;
            }
            continue;
        }
        out.push(ch);
        index += 1;
    }
    out
}

/// Parse JSONC; plain JSON takes the fast path.
pub fn parse_jsonc(input: &str) -> Result<serde_json::Value, String> {
    match serde_json::from_str::<serde_json::Value>(input) {
        Ok(value) => Ok(value),
        Err(error) => {
            let stripped = strip_json_comments(input);
            serde_json::from_str::<serde_json::Value>(&stripped).map_err(|inner| inner.to_string()).map_err(|inner| {
                // Prefer the error against the original text when stripping was
                // unnecessary (i.e. there were no comments).
                if stripped == input {
                    error.to_string()
                } else {
                    inner
                }
            })
        }
    }
}

/// Pretty-print JSONC, returning the original text when it cannot be parsed.
pub fn pretty_jsonc(input: &str) -> String {
    match parse_jsonc(input) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| input.to_string()),
        Err(_) => input.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strips_line_and_block_comments_while_preserving_strings_and_offsets() {
        let input = "{\n  // note\n  \"url\": \"https://x/y\", /* block\n comment */ \"a\": 1\n}";
        let stripped = strip_json_comments(input);
        assert_eq!(stripped.chars().count(), input.chars().count());
        assert!(stripped.contains("\"https://x/y\""));
        assert!(!stripped.contains("note"));
        assert!(!stripped.contains("block"));
        let parsed: serde_json::Value = serde_json::from_str(&stripped).unwrap();
        assert_eq!(parsed, json!({"url": "https://x/y", "a": 1}));
    }

    #[test]
    fn parse_jsonc_accepts_plain_json_and_commented_json() {
        assert_eq!(parse_jsonc("{\"a\":1}").unwrap(), json!({"a": 1}));
        assert_eq!(parse_jsonc("{\n // c\n \"a\": [1,2]\n}").unwrap(), json!({"a": [1, 2]}));
        assert!(parse_jsonc("{broken").is_err());
    }

    #[test]
    fn pretty_jsonc_formats_valid_input_and_returns_original_on_error() {
        assert_eq!(pretty_jsonc("{// x\n\"a\":1}"), "{\n  \"a\": 1\n}");
        assert_eq!(pretty_jsonc("{oops"), "{oops");
    }
}
