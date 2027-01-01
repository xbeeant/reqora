//! Pure SSE / NDJSON parsing and merge engine mirroring Web `src/lib/sse.ts`.
//! The response viewer runs the same merge rules over already-collected
//! response bodies (no live stream state needed in the snapshot).

use serde_json::Value;

pub const DEFAULT_MERGE_MODE: &str = "auto";
pub const DEFAULT_JSON_PATH: &str = "$.choices[0].delta.content";

/// Web `MODES` in `SseViewer.tsx` (mode value, label i18n key, hint key).
pub const SSE_MODES: [(&str, &str, &str); 4] = [
    ("auto", "response.sse.mode.auto.label", "response.sse.mode.auto.hint"),
    ("jsonPath", "response.sse.mode.jsonPath.label", "response.sse.mode.jsonPath.hint"),
    ("rawText", "response.sse.mode.rawText.label", "response.sse.mode.rawText.hint"),
    ("off", "response.sse.mode.off.label", "response.sse.mode.off.hint"),
];

/// Web `QUICK_PATHS` in `SseViewer.tsx`.
pub const QUICK_PATHS: [&str; 6] = [
    "$.choices[0].delta.content",
    "$.choices[0].message.content",
    "$.candidates[0].content.parts[0].text",
    "$.delta.text",
    "$.chunk.text",
    "$.content",
];

const OPENAI_PATHS: &[&str] = &[
    "$.choices[0].delta.content",
    "$.choices[0].message.content",
    "$.choices[0].text",
    "$.delta.text",
    "$.output_text",
];
const GEMINI_PATHS: &[&str] = &[
    "$.candidates[0].content.parts[0].text",
    "$.candidates[0].text",
    "$.text",
];
const CLAUDE_PATHS: &[&str] = &["$.delta.text", "$.completion", "$.content_block.text", "$.text"];
const GENERIC_PATHS: &[&str] = &[
    "$.content",
    "$.text",
    "$.answer",
    "$.message.content",
    "$.message",
    "$.delta",
    "$.output",
    "$.result",
    "$.data.text",
    "$.reply",
];
const REASONING_PATHS: &[&str] = &[
    "$.choices[0].delta.reasoning_content",
    "$.choices[0].delta.reasoning",
    "$.choices[0].message.reasoning_content",
    "$.reasoning_content",
    "$.reasoning",
    "$.thinking",
    "$.thought",
];

/// Web `FORMAT_LABELS`.
pub fn format_label(format: &str) -> &'static str {
    match format {
        "openai" => "OpenAI / DeepSeek 兼容",
        "gemini" => "Gemini",
        "claude" => "Claude (Messages)",
        "genericJson" => "通用 JSON",
        "plainText" => "纯文本片段",
        "custom" => "自定义 JSONPath",
        _ => "尚未识别",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseMergeConfig {
    pub mode: String,
    pub json_path: String,
    pub reasoning_path: String,
}

impl Default for SseMergeConfig {
    fn default() -> Self {
        Self {
            mode: DEFAULT_MERGE_MODE.into(),
            json_path: DEFAULT_JSON_PATH.into(),
            reasoning_path: String::new(),
        }
    }
}

impl SseMergeConfig {
    /// Web `DEFAULT_MERGE_CONFIG` + `settings.sseMerge` spread.
    pub fn from_settings(settings: Option<&Value>) -> Self {
        let defaults = Self::default();
        let Some(stored) = settings.and_then(|s| s.get("sseMerge")).and_then(Value::as_object) else {
            return defaults;
        };
        let mode = stored.get("mode").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| defaults.mode.clone());
        let mode = if SSE_MODES.iter().any(|(id, _, _)| *id == mode) { mode } else { defaults.mode };
        Self {
            mode,
            json_path: stored.get("jsonPath").and_then(Value::as_str).map(str::to_string)
                .unwrap_or(defaults.json_path),
            reasoning_path: stored.get("reasoningPath").and_then(Value::as_str).map(str::to_string)
                .unwrap_or(defaults.reasoning_path),
        }
    }

    pub fn to_value(&self) -> Value {
        serde_json::json!({
            "mode": self.mode,
            "jsonPath": self.json_path,
            "reasoningPath": self.reasoning_path,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseFrame {
    pub seq: usize,
    pub at_ms: u64,
    pub event: String,
    pub id: String,
    pub data: String,
    pub raw: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeSnapshot {
    pub format: String,
    pub merged_text: String,
    pub reasoning_text: String,
    pub snippets: Vec<String>,
    pub frames: Vec<SseFrame>,
}

/// Web `selectPath` (`src/lib/scripts.ts`): `$.a.b[0].c`.
pub fn select_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    if path.is_empty() || path == "$" {
        return Some(root);
    }
    let stripped = path.trim_start_matches('$');
    let stripped = stripped.strip_prefix('.').unwrap_or(stripped);
    // Convert `[12]` into `.12` before splitting on dots.
    let mut normalized = String::with_capacity(stripped.len());
    let chars: Vec<char> = stripped.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '[' && let Some(close_rel) = chars[index..].iter().position(|c| *c == ']') {
            {
                let inner: String = chars[index + 1..index + close_rel].iter().collect();
                if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
                    normalized.push('.');
                    normalized.push_str(&inner);
                    index += close_rel + 1;
                    continue;
                }
            }
        }
        normalized.push(chars[index]);
        index += 1;
    }
    let mut current = root;
    for part in normalized.split('.').filter(|part| !part.is_empty()) {
        current = match current {
            Value::Array(items) => {
                let index: usize = part.parse().ok()?;
                items.get(index)?
            }
            other => other.get(part)?,
        };
    }
    Some(current)
}

fn first_string(root: &Value, paths: &[&str]) -> String {
    for path in paths {
        if let Some(value) = select_path(root, path) {
            match value {
                Value::String(text) => return text.clone(),
                Value::Number(number) => return number.to_string(),
                Value::Bool(flag) => return flag.to_string(),
                _ => {}
            }
        }
    }
    String::new()
}

fn parse_json_object(data: &str) -> Option<Value> {
    let parsed: Value = serde_json::from_str(data).ok()?;
    parsed.is_object().then_some(parsed)
}

/// Web `detectSseFormat`.
pub fn detect_sse_format(data: &str) -> &'static str {
    let trimmed = data.trim();
    if trimmed.is_empty() || trimmed == "[DONE]" {
        return "unknown";
    }
    let Some(object) = parse_json_object(data) else {
        return "plainText";
    };
    if object.get("choices").is_some() {
        return "openai";
    }
    if object.get("candidates").is_some() {
        return "gemini";
    }
    if object.get("type").and_then(Value::as_str).is_some_and(|kind| {
        kind.starts_with("content_block") || kind.starts_with("message_")
    }) {
        return "claude";
    }
    if object.get("completion").is_some() {
        return "claude";
    }
    if object.get("type").and_then(Value::as_str) == Some("response.output_text.delta")
        || object.get("delta").is_some()
    {
        return "openai";
    }
    "genericJson"
}

fn content_paths(format: &str) -> &'static [&'static str] {
    match format {
        "openai" => OPENAI_PATHS,
        "gemini" => GEMINI_PATHS,
        "claude" => CLAUDE_PATHS,
        "genericJson" | "custom" | "unknown" => GENERIC_PATHS,
        _ => &[],
    }
}

/// Web `createSseMerger` run over a full frame list.
pub fn merge_frames(config: &SseMergeConfig, frames: &[SseFrame]) -> MergeSnapshot {
    let mut format: String = if config.mode == "jsonPath" { "custom".into() } else { "unknown".into() };
    let mut merged_text = String::new();
    let mut reasoning_text = String::new();
    let mut snippets: Vec<String> = Vec::new();

    for frame in frames {
        let mut text = String::new();
        let mut reasoning = String::new();
        let data = frame.data.trim();
        if config.mode != "off" && !data.is_empty() && data != "[DONE]" && frame.event != "error" {
            if config.mode == "rawText" {
                text = frame.data.clone();
                format = "plainText".into();
            } else if config.mode == "jsonPath" {
                if let Some(object) = parse_json_object(data) {
                    let paths: Vec<&str> = if config.json_path.is_empty() { Vec::new() } else { vec![config.json_path.as_str()] };
                    text = first_string(&object, &paths);
                    if !config.reasoning_path.is_empty() {
                        reasoning = first_string(&object, &[config.reasoning_path.as_str()]);
                    }
                }
                format = "custom".into();
            } else if let Some(object) = parse_json_object(data) {
                if format == "unknown" {
                    format = detect_sse_format(data).into();
                }
                let bucket = if format == "custom" || format == "unknown" { "genericJson" } else { format.as_str() };
                text = first_string(&object, content_paths(bucket));
                reasoning = first_string(&object, REASONING_PATHS);
                if text.is_empty() && bucket != "genericJson" {
                    text = first_string(&object, GENERIC_PATHS);
                }
            } else {
                format = "plainText".into();
                text = frame.data.clone();
            }
        } else if config.mode == "off" && format == "unknown" {
            format = "plainText".into();
        }
        merged_text.push_str(&text);
        reasoning_text.push_str(&reasoning);
        snippets.push(text);
    }

    MergeSnapshot {
        format,
        merged_text,
        reasoning_text,
        snippets,
        frames: frames.to_vec(),
    }
}

/// Web `parseSseText` (client-side framing for a buffered SSE body).
pub fn parse_sse_text(raw: &str) -> Vec<SseFrame> {
    let mut frames: Vec<SseFrame> = Vec::new();
    let mut data_lines: Vec<String> = Vec::new();
    let mut event_name = String::new();
    let mut event_id = String::new();
    let mut raw_lines: Vec<String> = Vec::new();
    let mut seq = 0usize;

    let dispatch = |frames: &mut Vec<SseFrame>, data_lines: &mut Vec<String>, event_name: &mut String,
                        event_id: &mut String, raw_lines: &mut Vec<String>, seq: &mut usize| {
        if data_lines.is_empty() && event_name.is_empty() && event_id.is_empty() {
            raw_lines.clear();
            return;
        }
        *seq += 1;
        frames.push(SseFrame {
            seq: *seq,
            at_ms: 0,
            event: if event_name.is_empty() { "message".into() } else { event_name.clone() },
            id: event_id.clone(),
            data: data_lines.join("\n"),
            raw: raw_lines.join("\n"),
        });
        data_lines.clear();
        event_name.clear();
        event_id.clear();
        raw_lines.clear();
    };

    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    for line in normalized.split('\n') {
        let text = line.trim_start_matches('\u{feff}');
        if text.is_empty() {
            dispatch(&mut frames, &mut data_lines, &mut event_name, &mut event_id, &mut raw_lines, &mut seq);
            continue;
        }
        raw_lines.push(text.to_string());
        if text.starts_with(':') {
            continue;
        }
        let colon = text.find(':');
        let name = match colon {
            Some(pos) => &text[..pos],
            None => text,
        };
        let mut value = match colon {
            Some(pos) => &text[pos + 1..],
            None => "",
        };
        if let Some(stripped) = value.strip_prefix(' ') {
            value = stripped;
        }
        match name {
            "data" => data_lines.push(value.to_string()),
            "event" => event_name = value.to_string(),
            "id" if !value.contains('\0') => event_id = value.to_string(),
            _ => {}
        }
    }
    dispatch(&mut frames, &mut data_lines, &mut event_name, &mut event_id, &mut raw_lines, &mut seq);
    frames
}

/// Web `parseNdjsonText`: one frame per non-empty line.
pub fn parse_ndjson_text(raw: &str) -> Vec<SseFrame> {
    raw.replace("\r\n", "\n").replace('\r', "\n")
        .split('\n')
        .filter(|line| !line.trim().is_empty())
        .enumerate()
        .map(|(index, line)| SseFrame {
            seq: index + 1,
            at_ms: 0,
            event: "ndjson".into(),
            id: String::new(),
            data: line.to_string(),
            raw: line.to_string(),
        })
        .collect()
}

fn header_value<'a>(response: &'a Value, name: &str) -> Option<&'a str> {
    response.get("headers")?.as_array()?.iter().find_map(|header| {
        header.get("name").and_then(Value::as_str)
            .filter(|key| key.eq_ignore_ascii_case(name))
            .and_then(|_| header.get("value").and_then(Value::as_str))
    })
}

pub fn is_event_stream_response(response: &Value) -> bool {
    header_value(response, "content-type")
        .is_some_and(|value| value.to_ascii_lowercase().contains("text/event-stream"))
}

pub fn is_ndjson_response(response: &Value) -> bool {
    header_value(response, "content-type").is_some_and(|value| {
        let lower = value.to_ascii_lowercase();
        lower.contains("ndjson") || lower.contains("jsonl") || lower.contains("jsonlines")
    })
}

/// True when the response carries an SSE / NDJSON stream prefix.
pub fn is_stream_response(response: &Value) -> bool {
    is_event_stream_response(response) || is_ndjson_response(response)
}

/// Parse frames for a buffered response body (SSE or NDJSON).
pub fn frames_for_response(response: &Value) -> Vec<SseFrame> {
    if let Some(rows) = response.get("sseFrames").and_then(Value::as_array) {
        return rows.iter().enumerate().map(|(index, row)| SseFrame {
            seq: row.get("seq").and_then(Value::as_u64).unwrap_or(index as u64 + 1) as usize,
            at_ms: row.get("atMs").and_then(Value::as_u64).unwrap_or(0),
            event: row.get("event").and_then(Value::as_str).unwrap_or("message").to_string(),
            id: row.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
            data: row.get("data").and_then(Value::as_str).unwrap_or("").to_string(),
            raw: row.get("raw").and_then(Value::as_str).unwrap_or("").to_string(),
        }).collect();
    }
    let body = response.get("body").and_then(Value::as_str).unwrap_or_default();
    if is_ndjson_response(response) {
        parse_ndjson_text(body)
    } else if is_event_stream_response(response) {
        parse_sse_text(body)
    } else {
        Vec::new()
    }
}

/// Content-Type header (first) for the SSE status meta line.
pub fn content_type(response: &Value) -> String {
    header_value(response, "content-type").unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sse_response(body: &str) -> Value {
        json!({
            "status": 200, "statusText": "OK", "timeMs": 12, "size": body.len(),
            "headers": [{ "name": "Content-Type", "value": "text/event-stream; charset=utf-8" }],
            "body": body, "bodyKind": "text", "truncated": false,
        })
    }

    #[test]
    fn parse_sse_frames_and_merge_auto_openai() {
        let raw = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n\
                   data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n\
                   data: [DONE]\n\n";
        let resp = sse_response(raw);
        assert!(is_stream_response(&resp));
        let frames = frames_for_response(&resp);
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].seq, 1);
        assert_eq!(frames[0].event, "message");
        assert_eq!(frames[0].data, "{\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}");
        assert!(frames[0].raw.starts_with("data: "));
        let merged = merge_frames(&SseMergeConfig::default(), &frames);
        assert_eq!(merged.format, "openai");
        assert_eq!(merged.merged_text, "Hello");
        assert_eq!(merged.snippets, vec!["Hel".to_string(), "lo".to_string(), String::new()]);
    }

    #[test]
    fn merge_supports_reasoning_gemini_claude_generic_and_raw_text() {
        let gemini = parse_sse_text("data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"A\"}]}}]}\n\n");
        let merged = merge_frames(&SseMergeConfig::default(), &gemini);
        assert_eq!(merged.format, "gemini");
        assert_eq!(merged.merged_text, "A");

        let claude = parse_sse_text("data: {\"type\":\"content_block_delta\",\"delta\":{\"text\":\"B\"}}\n\n");
        let merged = merge_frames(&SseMergeConfig::default(), &claude);
        assert_eq!(merged.format, "claude");
        assert_eq!(merged.merged_text, "B");

        let generic = parse_sse_text("data: {\"answer\":\"C\"}\n\n");
        let merged = merge_frames(&SseMergeConfig::default(), &generic);
        assert_eq!(merged.format, "genericJson");
        assert_eq!(merged.merged_text, "C");

        let reasoning = parse_sse_text(
            "data: {\"choices\":[{\"delta\":{\"content\":\"x\",\"reasoning_content\":\"think\"}}]}\n\n",
        );
        let merged = merge_frames(&SseMergeConfig::default(), &reasoning);
        assert_eq!(merged.merged_text, "x");
        assert_eq!(merged.reasoning_text, "think");

        let raw_text = SseMergeConfig { mode: "rawText".into(), ..SseMergeConfig::default() };
        let merged = merge_frames(&raw_text, &parse_sse_text("data: {\"a\":1}\n\n"));
        assert_eq!(merged.format, "plainText");
        assert_eq!(merged.merged_text, "{\"a\":1}");

        let off = SseMergeConfig { mode: "off".into(), ..SseMergeConfig::default() };
        let merged = merge_frames(&off, &parse_sse_text("data: {\"a\":1}\n\n"));
        assert_eq!(merged.format, "plainText");
        assert_eq!(merged.merged_text, "");
    }

    #[test]
    fn merge_json_path_mode_and_custom_paths() {
        let config = SseMergeConfig {
            mode: "jsonPath".into(),
            json_path: "$.data.msg".into(),
            reasoning_path: "$.data.think".into(),
        };
        let frames = parse_sse_text("data: {\"data\":{\"msg\":\"hi\",\"think\":\"r\"}}\n\n");
        let merged = merge_frames(&config, &frames);
        assert_eq!(merged.format, "custom");
        assert_eq!(merged.merged_text, "hi");
        assert_eq!(merged.reasoning_text, "r");

        let fallback_config = SseMergeConfig {
            mode: "auto".into(),
            json_path: DEFAULT_JSON_PATH.into(),
            reasoning_path: String::new(),
        };
        let events = parse_sse_text("event: error\ndata: boom\n\n: keepalive\n\n");
        let frames = frames_for_response(&sse_response("event: error\ndata: boom\n\n"));
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].event, "error");
        assert_eq!(merge_frames(&fallback_config, &events).merged_text, "");
    }

    #[test]
    fn ndjson_and_plain_text_responses() {
        let resp = json!({
            "headers": [{ "name": "content-type", "value": "application/x-ndjson" }],
            "body": "{\"a\":1}\n\n{\"a\":2}\n"
        });
        assert!(is_ndjson_response(&resp));
        let frames = frames_for_response(&resp);
        assert_eq!(frames.len(), 2);
        assert!(frames.iter().all(|frame| frame.event == "ndjson"));
        assert_eq!(frames[1].seq, 2);
        assert!(!is_stream_response(&json!({ "headers": [], "body": "x" })));

        let plain = parse_sse_text("data: not json\n\n");
        let merged = merge_frames(&SseMergeConfig::default(), &plain);
        assert_eq!(merged.format, "plainText");
        assert_eq!(merged.merged_text, "not json");
    }

    #[test]
    fn config_round_trips_through_settings() {
        let settings = json!({ "sseMerge": { "mode": "jsonPath", "jsonPath": "$.x", "reasoningPath": "" } });
        let config = SseMergeConfig::from_settings(Some(&settings));
        assert_eq!(config.mode, "jsonPath");
        assert_eq!(config.json_path, "$.x");
        assert_eq!(SseMergeConfig::from_settings(Some(&json!({ "sseMerge": true }))), SseMergeConfig::default());
        assert_eq!(SseMergeConfig::from_settings(None), SseMergeConfig::default());
    }
}
