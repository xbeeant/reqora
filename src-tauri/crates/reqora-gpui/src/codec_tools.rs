//! Hand-rolled Base64 / Base64URL helpers (no external crate dependency).
//!
//! Mirrors the Web runtime's tolerant decoding behaviour for JWT segments and
//! provides the encoder used by the GraphQL introspection request builder.

const STD_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let group = (b0 << 16) | (b1 << 8) | b2;
        out.push(STD_ALPHABET[((group >> 18) & 0x3f) as usize] as char);
        out.push(STD_ALPHABET[((group >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(STD_ALPHABET[((group >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(STD_ALPHABET[(group & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn encode_base64url(input: &[u8]) -> String {
    encode_base64(input)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

fn decode_value(byte: u8, url_safe: bool) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        b'-' if url_safe => Some(62),
        b'_' if url_safe => Some(63),
        _ => None,
    }
}

fn decode_common(input: &str, url_safe: bool) -> Option<Vec<u8>> {
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    let payload: Vec<u8> = bytes.iter().copied().take_while(|byte| *byte != b'=').collect();
    if payload.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(payload.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in payload {
        let value = decode_value(byte, url_safe)? as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

/// Standard Base64 decode; ignores whitespace, tolerates missing padding.
pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    decode_common(input, false)
}

/// Base64URL decode (`-` / `_`), tolerating missing padding.
pub fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    decode_common(input, true)
}

pub fn decode_utf8_lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_and_matches_rfc_vectors() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foob"), "Zm9vYg==");
        assert_eq!(encode_base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(decode_base64("Zm9vYmFy").unwrap(), b"foobar");
        assert_eq!(decode_base64("Zm9vYg").unwrap(), b"foob");
    }

    #[test]
    fn base64url_encodes_without_padding_and_decodes_tolerantly() {
        assert_eq!(encode_base64url(b"\xfb\xff"), "-_8");
        assert_eq!(decode_base64url("-_8").unwrap(), vec![0xfb, 0xff]);
        assert_eq!(decode_base64url("_-8").unwrap(), vec![0xff, 0xef]);
        assert!(decode_base64("Z").is_none());
        assert!(decode_base64("Zm9v!").is_none());
    }
}

/// Small extension → MIME map used when the desktop file picker has no browser
/// `File.type`. Unknown extensions fall back to `application/octet-stream`.
pub fn guess_content_type(file_name: &str) -> &'static str {
    let extension = file_name.rsplit('.').next().map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("json") => "application/json",
        Some("xml") => "application/xml",
        Some("txt") | Some("log") => "text/plain",
        Some("html") | Some("htm") => "text/html",
        Some("csv") => "text/csv",
        Some("zip") => "application/zip",
        Some("gz") => "application/gzip",
        Some("mp3") => "audio/mpeg",
        Some("mp4") => "video/mp4",
        _ => "application/octet-stream",
    }
}

/// Insert `text` at a byte offset, clamping to a char boundary.
pub fn insert_at_offset(original: &str, offset: usize, text: &str) -> String {
    let mut index = offset.min(original.len());
    while index > 0 && !original.is_char_boundary(index) {
        index -= 1;
    }
    let mut out = String::with_capacity(original.len() + text.len());
    out.push_str(&original[..index]);
    out.push_str(text);
    out.push_str(&original[index..]);
    out
}

#[cfg(test)]
mod extra_tests {
    use super::*;

    #[test]
    fn guesses_mime_types_and_inserts_at_char_boundaries() {
        assert_eq!(guess_content_type("a.PNG"), "image/png");
        assert_eq!(guess_content_type("data.bin"), "application/octet-stream");
        assert_eq!(insert_at_offset("abcdef", 2, "XY"), "abXYcdef");
        assert_eq!(insert_at_offset("你好", 1, "!"), "!你好");
        assert_eq!(insert_at_offset("abc", 99, "!"), "abc!");
    }
}
