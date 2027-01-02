//! Pure request code generation mirroring Web `src/lib/codegen.ts`
//! (22 built-in languages) plus the minimal custom-template renderer from
//! `src/lib/codeTemplate.ts` (used by the response "代码" tab).

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Exact Web `CODE_LANGUAGES` order/labels (22 targets).
pub const CODE_LANGUAGES: [(&str, &str); 22] = [
    ("curl", "cURL"),
    ("curl-unix", "cURL (Unix)"),
    ("curl-windows", "cURL (Windows)"),
    ("fetch", "JavaScript fetch"),
    ("ts-fetch", "TypeScript fetch"),
    ("axios", "JavaScript axios"),
    ("js-jquery", "JavaScript jQuery"),
    ("js-xhr", "JavaScript XMLHttpRequest"),
    ("node", "Node.js https"),
    ("python", "Python requests"),
    ("python-httpx", "Python httpx"),
    ("go", "Go net/http"),
    ("go-resty", "Go Resty"),
    ("php", "PHP cURL"),
    ("php-guzzle", "PHP Guzzle"),
    ("ruby", "Ruby Net::HTTP"),
    ("csharp", "C# HttpClient"),
    ("java", "Java OkHttp"),
    ("java-httpclient", "Java HttpClient"),
    ("kotlin-okhttp", "Kotlin OkHttp"),
    ("swift-urlsession", "Swift URLSession"),
    ("rust-reqwest", "Rust reqwest"),
];

pub fn is_language(id: &str) -> bool {
    CODE_LANGUAGES.iter().any(|(key, _)| *key == id)
}

// ------------------------------------------------------------------ quoting

/// `shellQuote`: single-quoted POSIX literal.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn cmd_quote(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\\\"").replace('%', "%%"))
}

fn kt_quote(value: &str) -> String {
    json_quote(value).replace('$', "\\$")
}

fn swift_quote(value: &str) -> String {
    json_quote(value).replace("\\u2028", "\\u{2028}").replace("\\u2029", "\\u{2029}")
}

/// `JSON.stringify(value)` — a valid double-quoted literal in JS/Go/Python/PHP/Java/C#.
fn json_quote(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| format!("\"{value}\""))
}

fn js_quote(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('\'', "\\'").replace('\n', "\\n");
    format!("'{escaped}'")
}

fn rb_quote(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('#', "\\#")
        .replace('\n', "\\n");
    format!("\"{escaped}\"")
}

fn go_raw(value: &str) -> String {
    format!("`{}`", value.replace('`', "` + \"`\" + `"))
}

fn comment(language: &str, text: &str) -> String {
    if matches!(language, "python" | "python-httpx" | "php" | "php-guzzle") { format!("# {text}") } else { format!("// {text}") }
}

// --------------------------------------------------------------- utilities

/// `URLSearchParams.toString()` encoding (space -> `+`).
fn form_urlencode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(*byte as char),
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// `encodeURIComponent` encoding.
fn uri_component(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
                out.push(*byte as char);
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 63) as usize] as char);
        out.push(TABLE[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 { out.push(TABLE[((triple >> 6) & 63) as usize] as char); } else { out.push('='); }
        if chunk.len() > 2 { out.push(TABLE[(triple & 63) as usize] as char); } else { out.push('='); }
    }
    out
}

/// Web `substitute(text, variables)` from `src/lib/template.ts`. Unknown
/// `{{$...}}` dynamic tokens stay verbatim (the desktop engine resolves them
/// at send time; code generation never invents secrets).
pub fn substitute(text: &str, variables: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(rel_end) = rest[start + 2..].find("}}") else { break; };
        let end = start + 2 + rel_end;
        let raw_key = &rest[start + 2..end];
        let key = raw_key.trim();
        let original = &rest[start..end + 2];
        let replacement = if key.is_empty() || key.contains('{') || key.contains('}') {
            None
        } else {
            variables.get(key).cloned()
        };
        out.push_str(&rest[..start]);
        match replacement {
            Some(value) => out.push_str(&value),
            None => out.push_str(original),
        }
        rest = &rest[end + 2..];
    }
    out.push_str(rest);
    out
}

/// Active environment variables (`Web .env(...)`) used to expand the draft
/// for code generation. Mirrors `workspace::env_variables`.
pub fn variables_from_draft(draft: &Value) -> BTreeMap<String, String> {
    let mut vars = BTreeMap::new();
    if let Some(extra) = draft.get("variables").and_then(Value::as_object) {
        for (key, value) in extra {
            vars.insert(key.clone(), value.as_str().unwrap_or_default().to_string());
        }
    }
    vars
}

fn enabled(row: &Value) -> bool {
    row.get("enabled").and_then(Value::as_bool).unwrap_or(true)
}

fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

// --------------------------------------------------------- effectiveRequest

#[derive(Clone, Debug, PartialEq)]
pub struct EffectiveRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub body_note: Option<String>,
}

fn auth_fallback_note(auth: &Value) -> String {
    let kind = str_of(auth, "type");
    match kind {
        "oauth2" => "OAuth 2.0：请在 Authorization 头使用 ${REQORA_TOKEN} 变量，密钥已省略".into(),
        "awsSigV4" => format!(
            "AWS SigV4：--aws-sigv4 \"aws:amz:{}:{}\"，密钥已省略",
            str_of(auth, "region"),
            str_of(auth, "service"),
        ),
        "mtls" => "mTLS：--cert <client.pem> --key <client.key>，证书与私钥已省略".into(),
        "digest" => "Digest：--digest --user <username>:<password>（用户名与密码已省略）".into(),
        "ntlm" => "NTLM：--ntlm --user <username>:<password>（域名、用户名与密码已省略）".into(),
        _ => String::new(),
    }
}

/// `effectiveRequest`: method + URL (query appended) + headers (auth/defaults)
/// + serialized body text. Mirrors Web `src/lib/codegen.ts`.
pub fn effective_request(
    draft: &Value,
    variables: &BTreeMap<String, String>,
    resolved_url: Option<&str>,
) -> EffectiveRequest {
    let sub = |text: &str| substitute(text, variables);
    let method = str_of(draft, "method").to_uppercase();

    let mut url = match resolved_url.filter(|value| !value.is_empty()) {
        Some(value) => value.to_string(),
        None => sub(str_of(draft, "url")),
    };
    let mut query_pairs: Vec<(String, String)> = Vec::new();
    for row in draft.get("query").and_then(Value::as_array).into_iter().flatten() {
        let key = str_of(row, "key");
        if !enabled(row) || key.trim().is_empty() { continue; }
        query_pairs.push((sub(key), sub(str_of(row, "value"))));
    }
    let encoded: Vec<String> = query_pairs
        .iter()
        .map(|(key, value)| format!("{}={}", form_urlencode(key), form_urlencode(value)))
        .collect();
    let encoded = encoded.join("&");
    if !encoded.is_empty() {
        url.push_str(if url.contains('?') { "&" } else { "?" });
        url.push_str(&encoded);
    }

    let mut headers: Vec<(String, String)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    fn push_header(
        headers: &mut Vec<(String, String)>,
        seen: &mut BTreeSet<String>,
        key: String,
        value: String,
    ) {
        let lower = key.to_ascii_lowercase();
        if seen.contains(&lower) { return; }
        seen.insert(lower);
        headers.push((key, value));
    }
    for header in draft.get("headers").and_then(Value::as_array).into_iter().flatten() {
        let key = str_of(header, "key");
        if !enabled(header) || key.trim().is_empty() { continue; }
        let lower = key.to_ascii_lowercase();
        if !seen.contains(&lower) {
            seen.insert(lower);
            headers.push((key.to_string(), sub(str_of(header, "value"))));
        }
    }

    let auth = draft.get("auth").cloned().unwrap_or(Value::Null);
    match str_of(&auth, "type") {
        "bearer" => push_header(&mut headers, &mut seen, "Authorization".into(), format!("Bearer {}", sub(str_of(&auth, "token")))),
        "basic" => {
            let raw = format!("{}:{}", sub(str_of(&auth, "username")), sub(str_of(&auth, "password")));
            let encoded_auth = base64(raw.as_bytes());
            push_header(&mut headers, &mut seen, "Authorization".into(), format!("Basic {encoded_auth}"));
        }
        "apiKey" if str_of(&auth, "location") == "header" => {
            push_header(&mut headers, &mut seen, str_of(&auth, "key").to_string(), sub(str_of(&auth, "value")));
        }
        "apiKey" if str_of(&auth, "location") == "query" => {
            let key = str_of(&auth, "key");
            if !key.trim().is_empty() {
                url.push_str(if url.contains('?') { "&" } else { "?" });
                url.push_str(&format!("{}={}", uri_component(key), uri_component(&sub(str_of(&auth, "value")))));
            }
        }
        _ => {}
    }

    let mut body: Option<String> = None;
    let mut body_note: Option<String> = None;
    let body_spec = draft.get("body").cloned().unwrap_or(Value::Null);
    match str_of(&body_spec, "type") {
        "json" => {
            push_header(&mut headers, &mut seen, "Content-Type".into(), "application/json".into());
            body = Some(sub(str_of(&body_spec, "content")));
        }
        "raw" => {
            let content_type = str_of(&body_spec, "contentType");
            let content_type = if content_type.is_empty() { "text/plain" } else { content_type };
            push_header(&mut headers, &mut seen, "Content-Type".into(), content_type.to_string());
            body = Some(sub(str_of(&body_spec, "content")));
        }
        "formUrlEncoded" => {
            push_header(&mut headers, &mut seen, "Content-Type".into(), "application/x-www-form-urlencoded".into());
            let fields: Vec<String> = body_spec.get("items").and_then(Value::as_array).into_iter().flatten()
                .filter(|row| enabled(row) && !str_of(row, "key").trim().is_empty())
                .map(|row| format!("{}={}", uri_component(str_of(row, "key")), uri_component(&sub(str_of(row, "value")))))
                .collect();
            body = Some(fields.join("&"));
        }
        "formData" => {
            push_header(&mut headers, &mut seen, "Content-Type".into(), "multipart/form-data".into());
            let items = body_spec.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            let fields: Vec<String> = items.iter()
                .filter(|row| enabled(row) && !str_of(row, "key").trim().is_empty() && !row.get("file").and_then(Value::as_bool).unwrap_or(false))
                .map(|row| format!("{}={}", str_of(row, "key"), sub(str_of(row, "value"))))
                .collect();
            let files: Vec<&Value> = items.iter()
                .filter(|row| enabled(row) && row.get("file").and_then(Value::as_bool).unwrap_or(false))
                .collect();
            body = if fields.is_empty() { None } else { Some(fields.join("&")) };
            if !files.is_empty() {
                let names: Vec<String> = files.iter().map(|row| {
                    let file_name = str_of(row, "fileName");
                    if file_name.is_empty() { str_of(row, "key").to_string() } else { file_name.to_string() }
                }).collect();
                body_note = Some(format!(
                    "multipart 含文件字段（{}），请用各语言的 multipart/form-data API 补充",
                    names.join("、"),
                ));
            }
        }
        "graphql" => {
            push_header(&mut headers, &mut seen, "Content-Type".into(), "application/json".into());
            let variables_text = str_of(&body_spec, "variables").trim();
            let graphql_vars: Value = if variables_text.is_empty() {
                serde_json::json!({})
            } else {
                serde_json::from_str(variables_text).unwrap_or_else(|_| serde_json::json!({}))
            };
            let payload = serde_json::json!({ "query": sub(str_of(&body_spec, "query")), "variables": graphql_vars });
            body = Some(payload.to_string());
        }
        "binary" => {
            let file_name = str_of(&body_spec, "fileName");
            let file_name = if file_name.is_empty() { "未命名" } else { file_name };
            let content_type = str_of(&body_spec, "contentType");
            let content_type = if content_type.is_empty() { "application/octet-stream" } else { content_type };
            body_note = Some(format!("二进制文件体（{file_name}，{content_type}），请用各语言的文件上传 API 补充"));
        }
        _ => {}
    }

    let auth_note = auth_fallback_note(&auth);
    if !auth_note.is_empty() {
        body_note = Some(match body_note {
            Some(existing) if !existing.is_empty() => format!("{existing}；{auth_note}"),
            _ => auth_note,
        });
    }

    EffectiveRequest { method, url, headers, body, body_note }
}

// ------------------------------------------------------------- generateCode

/// Generate request code in `language` (`CODE_LANGUAGES` ids). Mirrors Web
/// `generateCode(request, language, variables, resolvedUrl)`.
pub fn generate_code(
    draft: &Value,
    language: &str,
    variables: &BTreeMap<String, String>,
    resolved_url: Option<&str>,
) -> String {
    let req = effective_request(draft, variables, resolved_url);
    match language {
        "fetch" => {
            let mut lines = vec![
                "const response = await fetch(".to_string(),
                format!("  {}", js_quote(&req.url)),
                "  {".to_string(),
                format!("    method: {},", js_quote(&req.method)),
            ];
            if !req.headers.is_empty() {
                lines.push("    headers: {".into());
                for (key, value) in &req.headers {
                    lines.push(format!("      {}: {},", js_quote(key), js_quote(value)));
                }
                lines.push("    },".into());
            }
            if let Some(body) = &req.body {
                lines.push(format!("    body: {},", js_quote(body)));
            }
            lines.push("  }".into());
            lines.push(");".into());
            lines.push(String::new());
            lines.push("const data = await response.text();".into());
            lines.push("console.log(data);".into());
            if let Some(note) = &req.body_note {
                lines.insert(0, format!("// {note}"));
            }
            lines.join("\n")
        }
        "python" => {
            let mut lines = vec![
                "import requests".to_string(),
                String::new(),
                format!("resp = requests.{}(\n", req.method.to_lowercase()),
                format!("    {},", json_quote(&req.url)),
            ];
            if !req.headers.is_empty() {
                lines.push("    headers={".into());
                for (key, value) in &req.headers {
                    lines.push(format!("        {}: {},", json_quote(key), json_quote(value)));
                }
                lines.push("    },".into());
            }
            if let Some(body) = &req.body {
                lines.push(format!("    data={},", json_quote(body)));
            }
            lines.push(")".into());
            lines.push("print(resp.status_code)".into());
            lines.push("print(resp.text)".into());
            if let Some(note) = &req.body_note {
                lines.insert(0, comment("python", note));
            }
            lines.join("\n")
        }
        "axios" => {
            let mut lines = vec![
                "const axios = require('axios');".to_string(),
                String::new(),
                "const response = await axios({".into(),
                format!("  method: {},", js_quote(&req.method.to_lowercase())),
                format!("  url: {},", js_quote(&req.url)),
            ];
            if !req.headers.is_empty() {
                lines.push("  headers: {".into());
                for (key, value) in &req.headers {
                    lines.push(format!("    {}: {},", js_quote(key), js_quote(value)));
                }
                lines.push("  },".into());
            }
            if let Some(body) = &req.body {
                lines.push(format!("  data: {},", js_quote(body)));
            }
            lines.push("});".into());
            lines.push(String::new());
            lines.push("console.log(response.status, response.data);".into());
            if let Some(note) = &req.body_note {
                lines.insert(0, format!("// {note}"));
            }
            lines.join("\n")
        }
        "node" => {
            let mut lines = vec![
                "const https = require('https');".to_string(),
                "const http = require('http');".into(),
                String::new(),
                format!("const url = new URL({});", js_quote(&req.url)),
                "const client = url.protocol === 'https:' ? https : http;".into(),
                "const req = client.request(url, {".into(),
                format!("  method: {},", js_quote(&req.method)),
            ];
            if !req.headers.is_empty() {
                lines.push("  headers: {".into());
                for (key, value) in &req.headers {
                    lines.push(format!("    {}: {},", js_quote(key), js_quote(value)));
                }
                lines.push("  },".into());
            }
            lines.push("}, (res) => {".into());
            lines.push("  let data = '';".into());
            lines.push("  res.on('data', (chunk) => data += chunk);".into());
            lines.push("  res.on('end', () => console.log(res.statusCode, data));".into());
            lines.push("});".into());
            if let Some(body) = &req.body {
                lines.push(format!("req.write({});", js_quote(body)));
            }
            lines.push("req.on('error', console.error);".into());
            lines.push("req.end();".into());
            if let Some(note) = &req.body_note {
                lines.insert(0, format!("// {note}"));
            }
            lines.join("\n")
        }
        "php" => {
            let mut lines = vec![
                "<?php".to_string(),
                "$ch = curl_init();".into(),
                format!("curl_setopt($ch, CURLOPT_URL, {});", json_quote(&req.url)),
                format!("curl_setopt($ch, CURLOPT_CUSTOMREQUEST, {});", json_quote(&req.method)),
                "curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);".into(),
            ];
            if !req.headers.is_empty() {
                let headers: Vec<String> = req.headers.iter()
                    .map(|(key, value)| json_quote(&format!("{key}: {value}")))
                    .collect();
                lines.push(format!("curl_setopt($ch, CURLOPT_HTTPHEADER, [{}]);", headers.join(", ")));
            }
            if let Some(body) = &req.body {
                lines.push(format!("curl_setopt($ch, CURLOPT_POSTFIELDS, {});", json_quote(body)));
            }
            lines.push("$response = curl_exec($ch);".into());
            lines.push("echo curl_getinfo($ch, CURLINFO_HTTP_CODE) . PHP_EOL . $response;".into());
            lines.push("curl_close($ch);".into());
            if let Some(note) = &req.body_note {
                lines.insert(1, format!("// {note}"));
            }
            lines.join("\n")
        }
        "ruby" => {
            let mut lines = vec![
                "require 'net/http'".to_string(),
                "require 'uri'".into(),
                String::new(),
                format!("uri = URI({})", rb_quote(&req.url)),
            ];
            let klass = match req.method.as_str() {
                "GET" => "Get", "POST" => "Post", "PUT" => "Put", "PATCH" => "Patch",
                "DELETE" => "Delete", "HEAD" => "Head", _ => "Get",
            };
            lines.push(format!("req = Net::HTTP::{klass}.new(uri)"));
            for (key, value) in &req.headers {
                lines.push(format!("req[{}] = {}", rb_quote(key), rb_quote(value)));
            }
            if let Some(body) = &req.body {
                lines.push(format!("req.body = {}", rb_quote(body)));
            }
            lines.push(String::new());
            lines.push("res = Net::HTTP.start(uri.hostname, uri.port, use_ssl: uri.scheme == 'https') { |http| http.request(req) }".into());
            lines.push("puts res.code, res.body".into());
            if let Some(note) = &req.body_note {
                lines.insert(0, format!("# {note}"));
            }
            lines.join("\n")
        }
        "csharp" => {
            let mut lines = vec![
                "using System;".to_string(),
                "using System.Net.Http;".into(),
                "using System.Text;".into(),
                String::new(),
                "var client = new HttpClient();".into(),
                format!(
                    "var request = new HttpRequestMessage(new HttpMethod({}), new Uri({}));",
                    json_quote(&req.method),
                    json_quote(&req.url),
                ),
            ];
            for (key, value) in &req.headers {
                lines.push(format!(
                    "request.Headers.TryAddWithoutValidation({}, {});",
                    json_quote(key),
                    json_quote(value),
                ));
            }
            if let Some(body) = &req.body {
                lines.push(format!(
                    "request.Content = new StringContent({}, Encoding.UTF8, \"application/json\");",
                    json_quote(body),
                ));
            }
            lines.push(String::new());
            lines.push("var response = await client.SendAsync(request);".into());
            lines.push("Console.WriteLine((int)response.StatusCode);".into());
            lines.push("Console.WriteLine(await response.Content.ReadAsStringAsync());".into());
            if let Some(note) = &req.body_note {
                lines.insert(0, format!("// {note}"));
            }
            lines.join("\n")
        }
        "java" => {
            let create = match &req.body {
                Some(body) => format!(
                    "RequestBody.create({}, MediaType.parse(\"application/json\"));",
                    json_quote(body),
                ),
                None => "null;".to_string(),
            };
            let mut lines = vec![
                "OkHttpClient client = new OkHttpClient();".to_string(),
                format!("RequestBody body = {create}"),
                format!(
                    "Request request = new Request.Builder().url({}).method({}, body).build();",
                    json_quote(&req.url),
                    json_quote(&req.method),
                ),
            ];
            for (key, value) in &req.headers {
                lines.push(format!(
                    "request = request.newBuilder().header({}, {}).build();",
                    json_quote(key),
                    json_quote(value),
                ));
            }
            lines.push(String::new());
            lines.push("try (Response response = client.newCall(request).execute()) {".into());
            lines.push("  System.out.println(response.code());".into());
            lines.push("  System.out.println(response.body().string());".into());
            lines.push("}".into());
            if let Some(note) = &req.body_note {
                lines.insert(0, format!("// {note}"));
            }
            lines.join("\n")
        }
        "go" => {
            let mut lines: Vec<String> = vec![
                "package main".into(),
                String::new(),
                "import (".into(),
                "\t\"fmt\"".into(),
                "\t\"io\"".into(),
                "\t\"net/http\"".into(),
            ];
            if req.body.is_some() { lines.push("\t\"strings\"".into()); }
            lines.push(")".into());
            lines.push(String::new());
            lines.push("func main() {".into());
            if let Some(body) = &req.body {
                lines.push(format!("\tbody := strings.NewReader({})", go_raw(body)));
                lines.push(format!(
                    "\treq, err := http.NewRequest({}, {}, body)",
                    json_quote(&req.method),
                    json_quote(&req.url),
                ));
            } else {
                lines.push(format!(
                    "\treq, err := http.NewRequest({}, {}, nil)",
                    json_quote(&req.method),
                    json_quote(&req.url),
                ));
            }
            lines.push("\tif err != nil {".into());
            lines.push("\t\tpanic(err)".into());
            lines.push("\t}".into());
            for (key, value) in &req.headers {
                lines.push(format!("\treq.Header.Set({}, {})", json_quote(key), json_quote(value)));
            }
            lines.push("\tresp, err := http.DefaultClient.Do(req)".into());
            lines.push("\tif err != nil {".into());
            lines.push("\t\tpanic(err)".into());
            lines.push("\t}".into());
            lines.push("\tdefer resp.Body.Close()".into());
            lines.push("\tdata, _ := io.ReadAll(resp.Body)".into());
            lines.push("\tfmt.Println(resp.Status, string(data))".into());
            lines.push("}".into());
            if let Some(note) = &req.body_note {
                lines.insert(0, format!("// {note}"));
            }
            lines.join("\n")
        }
        "curl-unix" => {
            let mut out = vec![
                format!("curl --request {}", req.method),
                format!("  --url {}{}", shell_quote(&req.url), if req.headers.is_empty() && req.body.is_none() { "" } else { " \\" }),
            ];
            let total = req.headers.len();
            for (i, (key, value)) in req.headers.iter().enumerate() {
                let tail = if i + 1 < total || req.body.is_some() { " \\" } else { "" };
                out.push(format!("  --header {}{}", shell_quote(&format!("{key}: {value}")), tail));
            }
            if let Some(body) = &req.body {
                out.push(format!("  --data-raw {}", shell_quote(body)));
            }
            if let Some(note) = &req.body_note {
                out.push(format!("# {note}"));
            }
            out.join("\n")
        }
        "curl-windows" => {
            let mut out = vec![
                format!("curl -X {} ^", req.method),
            ];
            let url_tail = if req.headers.is_empty() && req.body.is_none() { "" } else { " ^" };
            out.push(format!("  {}{}", cmd_quote(&req.url), url_tail));
            let total = req.headers.len();
            for (i, (key, value)) in req.headers.iter().enumerate() {
                let tail = if i + 1 < total || req.body.is_some() { " ^" } else { "" };
                out.push(format!("  -H {}{}", cmd_quote(&format!("{key}: {value}")), tail));
            }
            if let Some(body) = &req.body {
                out.push(format!("  --data-raw {}", cmd_quote(body)));
            }
            if let Some(note) = &req.body_note {
                out.push(format!("REM {note}"));
            }
            out.join("\r\n")
        }
        "ts-fetch" => {
            let mut lines = vec![
                "interface ApiResponse {".to_string(),
                "  [key: string]: unknown;".into(),
                "}".into(),
                String::new(),
                "const response: Response = await fetch(".into(),
                format!("  {}", js_quote(&req.url)),
                "  {".into(),
                format!("    method: {},", js_quote(&req.method)),
            ];
            if !req.headers.is_empty() {
                lines.push("    headers: {".into());
                for (key, value) in &req.headers {
                    lines.push(format!("      {}: {},", js_quote(key), js_quote(value)));
                }
                lines.push("    },".into());
            }
            if let Some(body) = &req.body {
                lines.push(format!("    body: {},", js_quote(body)));
            }
            lines.push("  },".into());
            lines.push(");".into());
            lines.push("const data: ApiResponse = await response.json();".into());
            lines.push("console.log(data);".into());
            if let Some(note) = &req.body_note { lines.insert(0, format!("// {note}")); }
            lines.join("\n")
        }
        "js-jquery" => {
            let mut lines = vec![
                "$.ajax({".to_string(),
                format!("  url: {},", js_quote(&req.url)),
                format!("  method: {},", js_quote(&req.method)),
            ];
            if !req.headers.is_empty() {
                lines.push("  headers: {".into());
                for (key, value) in &req.headers {
                    lines.push(format!("    {}: {},", js_quote(key), js_quote(value)));
                }
                lines.push("  },".into());
            }
            if let Some(body) = &req.body {
                lines.push(format!("  data: {},", js_quote(body)));
            }
            lines.push("  processData: false,".into());
            lines.push("}).done(function (data, textStatus, jqXHR) {".into());
            lines.push("  console.log(jqXHR.status, data);".into());
            lines.push("});".into());
            if let Some(note) = &req.body_note { lines.insert(0, format!("// {note}")); }
            lines.join("\n")
        }
        "js-xhr" => {
            let mut lines = vec![
                "const xhr = new XMLHttpRequest();".to_string(),
                format!("xhr.open({}, {}, true);", js_quote(&req.method), js_quote(&req.url)),
            ];
            for (key, value) in &req.headers {
                lines.push(format!("xhr.setRequestHeader({}, {});", js_quote(key), js_quote(value)));
            }
            lines.push("xhr.onload = function () { console.log(xhr.status, xhr.responseText); };".into());
            lines.push(format!("xhr.send({});", req.body.as_ref().map(|b| js_quote(b)).unwrap_or_else(|| "null".into())));
            if let Some(note) = &req.body_note { lines.insert(0, format!("// {note}")); }
            lines.join("\n")
        }
        "python-httpx" => {
            let mut lines = vec![
                "import httpx".to_string(),
                String::new(),
                "with httpx.Client() as client:".into(),
                "    resp = client.request(".into(),
                format!("        {},", json_quote(&req.method)),
                format!("        {},", json_quote(&req.url)),
            ];
            if !req.headers.is_empty() {
                lines.push("        headers={".into());
                for (key, value) in &req.headers {
                    lines.push(format!("            {}: {},", json_quote(key), json_quote(value)));
                }
                lines.push("        },".into());
            }
            if let Some(body) = &req.body {
                lines.push(format!("        content={},", json_quote(body)));
            }
            lines.push("    )".into());
            lines.push("print(resp.status_code)".into());
            lines.push("print(resp.text)".into());
            if let Some(note) = &req.body_note { lines.insert(0, format!("# {note}")); }
            lines.join("\n")
        }
        "go-resty" => {
            let mut lines = vec![
                "package main".to_string(), String::new(), "import (".into(),
                "\t\"fmt\"".into(), "\t\"github.com/go-resty/resty/v2\"".into(), ")".into(), String::new(),
                "func main() {".into(), "\tclient := resty.New()".into(), "\treq := client.R()".into(),
            ];
            for (key, value) in &req.headers {
                lines.push(format!("\treq.SetHeader({}, {})", json_quote(key), json_quote(value)));
            }
            if let Some(body) = &req.body {
                lines.push(format!("\treq.SetBody({})", json_quote(body)));
            }
            lines.push(format!("\tresp, err := req.Execute({}, {})", json_quote(&req.method), json_quote(&req.url)));
            lines.push("\tif err != nil {".into());
            lines.push("\t\tpanic(err)".into());
            lines.push("\t}".into());
            lines.push("\tfmt.Println(resp.Status(), resp.String())".into());
            lines.push("}".into());
            if let Some(note) = &req.body_note { lines.insert(0, format!("// {note}")); }
            lines.join("\n")
        }
        "php-guzzle" => {
            let mut lines = vec![
                "<?php".to_string(),
                "require 'vendor/autoload.php';".into(),
                String::new(),
                "$client = new \\GuzzleHttp\\Client();".into(),
                format!("$response = $client->request({}, {}, [", json_quote(&req.method), json_quote(&req.url)),
            ];
            if !req.headers.is_empty() {
                lines.push("    'headers' => [".into());
                for (key, value) in &req.headers {
                    lines.push(format!("        {} => {},", json_quote(key), json_quote(value)));
                }
                lines.push("    ],".into());
            }
            if let Some(body) = &req.body {
                lines.push(format!("    'body' => {},", json_quote(body)));
            }
            lines.push("]);".into());
            lines.push("echo $response->getStatusCode() . PHP_EOL . (string) $response->getBody();".into());
            if let Some(note) = &req.body_note { lines.insert(1, format!("# {note}")); }
            lines.join("\n")
        }
        "java-httpclient" => {
            let publisher = req.body.as_ref()
                .map(|b| format!("HttpRequest.BodyPublishers.ofString({})", json_quote(b)))
                .unwrap_or_else(|| "HttpRequest.BodyPublishers.noBody()".into());
            let mut lines = vec![
                "import java.net.URI;".to_string(),
                "import java.net.http.HttpClient;".into(),
                "import java.net.http.HttpRequest;".into(),
                "import java.net.http.HttpResponse;".into(),
                String::new(),
                "HttpClient client = HttpClient.newHttpClient();".into(),
                format!("HttpRequest.BodyPublisher bodyPublisher = {publisher};"),
                format!("var builder = HttpRequest.newBuilder().uri(URI.create({})).method({}, bodyPublisher);", json_quote(&req.url), json_quote(&req.method)),
            ];
            for (key, value) in &req.headers {
                lines.push(format!("builder.header({}, {});", json_quote(key), json_quote(value)));
            }
            lines.push(String::new());
            lines.push("HttpResponse<String> response = client.send(builder.build(), HttpResponse.BodyHandlers.ofString());".into());
            lines.push("System.out.println(response.statusCode());".into());
            lines.push("System.out.println(response.body());".into());
            if let Some(note) = &req.body_note { lines.insert(0, format!("// {note}")); }
            lines.join("\n")
        }
        "kotlin-okhttp" => {
            let body_expr = req.body.as_ref()
                .map(|b| format!("{}.toRequestBody(\"application/json\".toMediaType())", kt_quote(b)))
                .unwrap_or_else(|| "null".into());
            let mut lines = vec![
                "import okhttp3.MediaType.Companion.toMediaType".to_string(),
                "import okhttp3.OkHttpClient".into(),
                "import okhttp3.Request".into(),
                "import okhttp3.RequestBody.Companion.toRequestBody".into(),
                String::new(),
                "val client = OkHttpClient()".into(),
                format!("val body = {body_expr}"),
                format!("val request = Request.Builder().url({}).method({}, body).apply {{", kt_quote(&req.url), kt_quote(&req.method)),
            ];
            for (key, value) in &req.headers {
                lines.push(format!("    addHeader({}, {})", kt_quote(key), kt_quote(value)));
            }
            lines.push("}.build()".into());
            lines.push(String::new());
            lines.push("client.newCall(request).execute().use { response ->".into());
            lines.push("    println(response.code)".into());
            lines.push("    println(response.body?.string())".into());
            lines.push("}".into());
            if let Some(note) = &req.body_note { lines.insert(0, format!("// {note}")); }
            lines.join("\n")
        }
        "swift-urlsession" => {
            let mut lines = vec![
                "import Foundation".to_string(), String::new(),
                format!("let url = URL(string: {})!", swift_quote(&req.url)),
                "var request = URLRequest(url: url)".into(),
                format!("request.httpMethod = {}", swift_quote(&req.method)),
            ];
            for (key, value) in &req.headers {
                lines.push(format!("request.setValue({}, forHTTPHeaderField: {})", swift_quote(value), swift_quote(key)));
            }
            if let Some(body) = &req.body {
                lines.push(format!("request.httpBody = {}.data(using: .utf8)", swift_quote(body)));
            }
            lines.push(String::new());
            lines.push("let task = URLSession.shared.dataTask(with: request) { data, response, error in".into());
            lines.push("    if let data = data, let text = String(data: data, encoding: .utf8) {".into());
            lines.push("        print(text)".into());
            lines.push("    }".into());
            lines.push("}".into());
            lines.push("task.resume()".into());
            if let Some(note) = &req.body_note { lines.insert(0, format!("// {note}")); }
            lines.join("\n")
        }
        "rust-reqwest" => {
            let method_expr = match req.method.as_str() {
                "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS" => format!("reqwest::Method::{}", req.method),
                other => format!("reqwest::Method::from_bytes(b{}.as_bytes()).unwrap()", json_quote(other)),
            };
            let mut lines = vec![
                "use reqwest::header::{HeaderMap, HeaderName, HeaderValue};".to_string(),
                String::new(),
                "#[tokio::main]".into(),
                "async fn main() -> Result<(), reqwest::Error> {".into(),
                "    let client = reqwest::Client::new();".into(),
                "    let mut headers = HeaderMap::new();".into(),
            ];
            for (key, value) in &req.headers {
                lines.push(format!(
                    "    headers.insert(HeaderName::from_bytes(b{}.as_bytes()).unwrap(), HeaderValue::from_str({}).unwrap());",
                    json_quote(key), json_quote(value),
                ));
            }
            lines.push(format!("    let mut builder = client.request({method_expr}, {}).headers(headers);", json_quote(&req.url)));
            if let Some(body) = &req.body {
                lines.push(format!("    builder = builder.body({}.to_string());", json_quote(body)));
            }
            lines.push("    let response = builder.send().await?;".into());
            lines.push("    println!(\"{}\", response.status());".into());
            lines.push("    println!(\"{}\", response.text().await?);".into());
            lines.push("    Ok(())".into());
            lines.push("}".into());
            if let Some(note) = &req.body_note { lines.insert(0, format!("// {note}")); }
            lines.join("\n")
        }
        _ => {
            // curl
            let mut lines = vec![format!("curl -X {} {}", req.method, shell_quote(&req.url))];
            for (key, value) in &req.headers {
                lines.push(format!("  -H {}", shell_quote(&format!("{key}: {value}"))));
            }
            if let Some(body) = &req.body {
                lines.push(format!("  -d {}", shell_quote(body)));
            }
            if let Some(note) = &req.body_note {
                lines.push(format!("  # {note}"));
            }
            lines.join(" \\\n")
        }
    }
}

// ------------------------------------------------------ custom templates

#[derive(Clone, Debug)]
pub struct RenderedTemplate {
    pub code: String,
    pub unknown_tokens: Vec<String>,
}

fn words_of(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            current.push(ch);
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() { words.push(current); }
    if words.is_empty() { words.push("request".into()); }
    words
}

fn name_variants(name: &str) -> (String, String, String) {
    let words: Vec<String> = words_of(name).into_iter().map(|w| w.to_lowercase()).collect();
    let pascal: String = words.iter().map(|w| {
        let mut chars = w.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        }
    }).collect();
    let mut camel_chars = pascal.chars();
    let camel = match camel_chars.next() {
        Some(first) => first.to_lowercase().collect::<String>() + camel_chars.as_str(),
        None => String::new(),
    };
    (camel, pascal, words.join("_"))
}

fn url_expression(url: &str) -> (String, String, Vec<String>) {
    let mut variables: Vec<String> = Vec::new();
    let mut template = String::new();
    let mut rest = url;
    while let Some(start) = rest.find("{{") {
        let Some(rel_end) = rest[start + 2..].find("}}") else { break; };
        let end = start + 2 + rel_end;
        let key = rest[start + 2..end].trim();
        template.push_str(&rest[..start]);
        let valid = !key.is_empty() && key.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if valid {
            if !variables.iter().any(|existing| existing == key) {
                variables.push(key.to_string());
            }
            template.push_str(&format!("${{{key}}}"));
        } else {
            template.push_str(&rest[start..end + 2]);
        }
        rest = &rest[end + 2..];
    }
    template.push_str(rest);
    // Escape literal backticks and stray `${` that are not our injected vars.
    let mut escaped = String::new();
    let chars: Vec<char> = template.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '`' {
            escaped.push_str("\\`");
            index += 1;
        } else if ch == '$' && chars.get(index + 1) == Some(&'{') {
            let is_var = template[index + 2..].split('}').next().is_some_and(|name| {
                !name.is_empty() && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            });
            if is_var { escaped.push('$'); } else { escaped.push_str("\\$"); }
            index += 1;
        } else {
            escaped.push(ch);
            index += 1;
        }
    }
    if variables.is_empty() {
        (json_quote(url), template, variables)
    } else {
        (format!("`{escaped}`"), template, variables)
    }
}

/// Build the template context object (`buildCodeTemplateContext` subset:
/// request/response TS type inference is intentionally omitted; those tokens
/// render as the empty string).
pub fn template_context(
    draft: &Value,
    variables: &BTreeMap<String, String>,
    resolved_url: Option<&str>,
) -> Value {
    use serde_json::{Map, json};
    let effective = effective_request(draft, variables, resolved_url);
    let headers_json: Vec<Value> = effective.headers.iter()
        .map(|(key, value)| json!({ "key": key, "value": value }))
        .collect();
    let mut header_object = Map::new();
    for (key, value) in &effective.headers {
        header_object.insert(key.clone(), Value::String(value.clone()));
    }
    let body = effective.body.clone().unwrap_or_default();
    let parsed: Option<Value> = serde_json::from_str(&body).ok();
    let body_literal = match &parsed {
        Some(value) => serde_json::to_string_pretty(value).unwrap_or_else(|_| json_quote(&body)),
        None => json_quote(&body),
    };
    let headers_json_text = serde_json::to_string_pretty(&Value::Object(header_object)).unwrap_or_else(|_| "{}".into());
    let headers_js = format!(
        "{{\n{}\n}}",
        effective.headers.iter().map(|(key, value)| format!("  {}: {},", js_quote(key), js_quote(value))).collect::<Vec<_>>().join("\n"),
    );
    let headers_py = format!(
        "{{ {} }}",
        effective.headers.iter().map(|(key, value)| format!("{}: {}", json_quote(key), json_quote(value))).collect::<Vec<_>>().join(", "),
    );
    let headers_go = format!(
        "map[string]string{{ {} }}",
        effective.headers.iter().map(|(key, value)| format!("{}: {}", json_quote(key), json_quote(value))).collect::<Vec<_>>().join(", "),
    );
    let headers_curl = effective.headers.iter()
        .map(|(key, value)| format!("-H {}", shell_quote(&format!("{key}: {value}"))))
        .collect::<Vec<_>>().join(" \\\n  ");

    let name = str_of(draft, "name");
    let name = if name.is_empty() { "未命名请求" } else { name };
    let (name_camel, name_pascal, name_snake) = name_variants(name);

    // Raw URL (variables kept) plus query rows, protecting `{{var}}` markers.
    let mut raw_url = str_of(draft, "url").to_string();
    let raw_query: Vec<(String, String)> = draft.get("query").and_then(Value::as_array).into_iter().flatten()
        .filter(|row| enabled(row) && !str_of(row, "key").trim().is_empty())
        .map(|row| (str_of(row, "key").trim().to_string(), str_of(row, "value").to_string()))
        .collect();
    if !raw_query.is_empty() {
        let encode_keeping_vars = |text: &str| {
            let mut markers: Vec<String> = Vec::new();
            let mut masked = String::new();
            let mut rest = text;
            while let Some(start) = rest.find("{{") {
                let Some(rel_end) = rest[start + 2..].find("}}") else { break; };
                let end = start + 2 + rel_end;
                let inner = rest[start + 2..end].trim();
                let valid = !inner.is_empty()
                    && inner.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if valid {
                    masked.push_str(&rest[..start]);
                    markers.push(rest[start..end + 2].to_string());
                    masked.push_str(&format!("\u{0}{}\u{0}", markers.len() - 1));
                    rest = &rest[end + 2..];
                } else {
                    masked.push_str(&rest[..start + 2]);
                    rest = &rest[start + 2..];
                }
            }
            masked.push_str(rest);
            let mut encoded = uri_component(&masked);
            for (index, marker) in markers.iter().enumerate() {
                encoded = encoded.replace(&format!("%00{index}%00"), marker);
            }
            encoded
        };
        let pairs: Vec<String> = raw_query.iter()
            .map(|(key, value)| format!("{}={}", encode_keeping_vars(key), encode_keeping_vars(value)))
            .collect();
        raw_url.push_str(if raw_url.contains('?') { "&" } else { "?" });
        raw_url.push_str(&pairs.join("&"));
    }
    let (url_expr, url_template, url_variables) = url_expression(&raw_url);

    let fallback = name.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) && name_pascal == "Request";
    let prefix = if fallback || name_pascal.is_empty() { "Api".to_string() } else { name_pascal.clone() };
    let request_type_name = format!("{prefix}Request");
    let response_type_name = format!("{prefix}Response");

    json!({
        "method": effective.method,
        "methodLower": effective.method.to_lowercase(),
        "url": effective.url,
        "urlJson": json_quote(&effective.url),
        "urlExpr": url_expr,
        "urlTemplate": url_template,
        "urlVariables": url_variables,
        "name": name,
        "nameCamel": name_camel,
        "namePascal": name_pascal,
        "nameSnake": name_snake,
        "headers": headers_json,
        "headersJson": headers_json_text,
        "headersJs": headers_js,
        "headersPy": headers_py,
        "headersGo": headers_go,
        "headersCurl": headers_curl,
        "body": body,
        "bodyJson": json_quote(&body),
        "bodyLiteral": body_literal,
        "bodyPretty": parsed.as_ref().map(|value| serde_json::to_string_pretty(value).unwrap_or_else(|_| body.clone())).unwrap_or_else(|| body.clone()),
        "hasBody": effective.body.is_some(),
        "bodyNote": effective.body_note.clone().unwrap_or_default(),
        "hasBodyNote": effective.body_note.is_some(),
        "requestType": format!("/** {} 请求体 */\nexport type {request_type_name} = unknown;", name),
        "responseType": format!("/** {} 响应体 */\nexport type {response_type_name} = unknown;", name),
        "requestTypeName": request_type_name,
        "responseTypeName": response_type_name,
        "hasTypes": false,
    })
}

#[derive(Clone, Debug)]
enum TemplateNode {
    Text(String),
    Var(String),
    Block { kind: String, name: String, children: Vec<TemplateNode> },
}

#[derive(Clone, Debug)]
enum TemplateToken {
    Text(String),
    Tag(String),
}

fn tokenize_template(source: &str) -> Vec<TemplateToken> {
    let mut tokens = Vec::new();
    let bytes = source.as_bytes();
    let mut last = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'{' && bytes.get(index + 1) == Some(&b'{') {
            let triple = bytes.get(index + 2) == Some(&b'{');
            let open_len = if triple { 3 } else { 2 };
            let Some(close_rel) = source[index + open_len..].find(if triple { "}}}" } else { "}}" }) else {
                index += 1;
                continue;
            };
            let close = index + open_len + close_rel;
            let inner = &source[index + open_len..close];
            if inner.contains('{') || inner.contains('}') {
                index += 1;
                continue;
            }
            let tag = inner.trim().to_string();
            if index > last {
                tokens.push(TemplateToken::Text(source[last..index].to_string()));
            }
            tokens.push(TemplateToken::Tag(tag));
            index = close + open_len;
            last = index;
        } else {
            index += 1;
        }
    }
    if last < source.len() {
        tokens.push(TemplateToken::Text(source[last..].to_string()));
    }
    tokens
}

fn parse_template_nodes(tokens: &[TemplateToken], start: usize, stop: Option<&str>) -> (Vec<TemplateNode>, usize) {
    let mut nodes = Vec::new();
    let mut cursor = start;
    while cursor < tokens.len() {
        let token = &tokens[cursor];
        if let TemplateToken::Text(text) = token {
            nodes.push(TemplateNode::Text(text.clone()));
            cursor += 1;
            continue;
        }
        let TemplateToken::Tag(tag) = token else { unreachable!() };
        if let Some(close_name) = tag.strip_prefix('/') {
            if stop == Some(close_name.trim()) {
                return (nodes, cursor + 1);
            }
            cursor += 1;
            continue;
        }
        if let Some(rest) = tag.strip_prefix('#') {
            let mut parts = rest.split_whitespace();
            let head = parts.next().unwrap_or("");
            let name = parts.collect::<Vec<_>>().join(" ");
            if matches!(head, "each" | "if") && !name.is_empty() {
                let (children, next) = parse_template_nodes(tokens, cursor + 1, Some(head));
                nodes.push(TemplateNode::Block { kind: head.to_string(), name, children });
                cursor = next;
                continue;
            }
            nodes.push(TemplateNode::Text(format!("{{{{{tag}}}}}")));
            cursor += 1;
            continue;
        }
        nodes.push(TemplateNode::Var(tag.clone()));
        cursor += 1;
    }
    (nodes, cursor)
}

fn lookup_scope(scope: &Value, name: &str) -> Option<Value> {
    let mut current = scope;
    for part in name.split('.') {
        current = current.get(part)?;
    }
    Some(current.clone())
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().map(|n| n != 0.0).unwrap_or(false),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(_) => true,
    }
}

fn stringify(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn render_template_nodes(
    nodes: &[TemplateNode],
    scope: &Value,
    unknown: &mut Vec<String>,
) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            TemplateNode::Text(text) => out.push_str(text),
            TemplateNode::Var(name) => match lookup_scope(scope, name) {
                Some(value) => out.push_str(&stringify(&value)),
                None => {
                    if !unknown.contains(name) {
                        unknown.push(name.clone());
                    }
                }
            },
            TemplateNode::Block { kind, name, children } => {
                let value = lookup_scope(scope, name);
                if kind == "if" {
                    if value.as_ref().is_some_and(truthy) {
                        out.push_str(&render_template_nodes(children, scope, unknown));
                    }
                    continue;
                }
                let Some(Value::Array(items)) = value else { continue; };
                for (index, item) in items.iter().enumerate() {
                    let mut child_scope = scope.clone();
                    if let Some(obj) = child_scope.as_object_mut() {
                        if let Some(entry) = item.as_object() {
                            for (key, value) in entry {
                                obj.insert(key.clone(), value.clone());
                            }
                        } else {
                            obj.insert("item".into(), item.clone());
                        }
                        obj.insert("index".into(), Value::from(index));
                        obj.insert("first".into(), Value::Bool(index == 0));
                        obj.insert("last".into(), Value::Bool(index + 1 == items.len()));
                    }
                    out.push_str(&render_template_nodes(children, &child_scope, unknown));
                }
            }
        }
    }
    out
}

/// Render a custom code template (`renderCodeTemplate`).
pub fn render_code_template(source: &str, context: &Value) -> RenderedTemplate {
    let tokens = tokenize_template(source);
    let (nodes, _) = parse_template_nodes(&tokens, 0, None);
    let mut unknown = Vec::new();
    let code = render_template_nodes(&nodes, context, &mut unknown);
    RenderedTemplate { code, unknown_tokens: unknown }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn draft() -> Value {
        json!({
            "name": "Create user",
            "method": "post",
            "url": "https://{{host}}/users",
            "query": [
                { "id": "q1", "key": "q", "value": "a b", "enabled": true },
                { "id": "q2", "key": "off", "value": "1", "enabled": false }
            ],
            "headers": [
                { "id": "h1", "key": "X-Trace", "value": "{{trace}}", "enabled": true }
            ],
            "body": {
                "type": "json",
                "content": "{\"name\":\"{{name}}\"}"
            },
            "auth": { "type": "bearer", "token": "{{token}}" }
        })
    }

    #[test]
    fn effective_request_matches_web_rules() {
        let req = effective_request(&draft(), &vars(&[("host", "api.test"), ("trace", "t1"), ("name", "Ada"), ("token", "secret")]), None);
        assert_eq!(req.method, "POST");
        assert_eq!(req.url, "https://api.test/users?q=a+b");
        assert_eq!(req.headers, vec![
            ("X-Trace".to_string(), "t1".to_string()),
            ("Authorization".to_string(), "Bearer secret".to_string()),
            ("Content-Type".to_string(), "application/json".to_string()),
        ]);
        assert_eq!(req.body.as_deref(), Some("{\"name\":\"Ada\"}"));
        assert_eq!(req.body_note, None);
    }

    #[test]
    fn basic_auth_base64_and_no_duplicate_headers() {
        let mut d = draft();
        d["auth"] = json!({ "type": "basic", "username": "u", "password": "p" });
        d["headers"].as_array_mut().unwrap().push(json!({ "id": "h2", "key": "authorization", "value": "explicit", "enabled": true }));
        let req = effective_request(&d, &BTreeMap::new(), Some("https://fixed.test/x"));
        assert_eq!(req.url, "https://fixed.test/x?q=a+b");
        assert_eq!(req.headers.iter().find(|(k, _)| k == "authorization").map(|(_, v)| v.as_str()), Some("explicit"));
        assert!(!req.headers.iter().any(|(k, _)| k == "Authorization"));
        let mut d2 = draft();
        d2["auth"] = json!({ "type": "basic", "username": "u", "password": "p" });
        let req2 = effective_request(&d2, &BTreeMap::new(), None);
        assert!(req2.headers.contains(&("Authorization".into(), "Basic dTpw".into())));
    }

    #[test]
    fn all_22_languages_generate_non_empty_code() {
        let d = draft();
        let variables = vars(&[("host", "api.test"), ("trace", "t1"), ("name", "Ada"), ("token", "secret")]);
        for (id, _) in CODE_LANGUAGES {
            let code = generate_code(&d, id, &variables, None);
            assert!(!code.is_empty(), "{id} generated empty code");
            assert!(code.contains("https://api.test/users?q=a+b"), "{id} missing url: {code}");
            assert!(code.contains("t1"), "{id} missing header: {code}");
        }
        let go = generate_code(&d, "go", &variables, None);
        assert!(go.contains("package main"));
        assert!(go.contains("strings.NewReader(`{\"name\":\"Ada\"}`)"));
        let py = generate_code(&d, "python", &variables, None);
        assert!(py.contains("requests.post("));
        let php = generate_code(&d, "php", &variables, None);
        assert!(php.starts_with("<?php"));
        let java = generate_code(&d, "java", &variables, None);
        assert!(java.contains("OkHttpClient"));
        let rust_req = generate_code(&d, "rust-reqwest", &variables, None);
        assert!(rust_req.contains("reqwest::Method::POST"));
        let curl_unix = generate_code(&d, "curl-unix", &variables, None);
        assert!(curl_unix.contains("curl --request POST\n  --url "));
        let curl_win = generate_code(&d, "curl-windows", &variables, None);
        assert!(curl_win.contains("\r\n  \""));
        let custom_rust = {
            let mut dd = d.clone();
            dd["method"] = json!("REPORT");
            generate_code(&dd, "rust-reqwest", &variables, None)
        };
        assert!(custom_rust.contains("reqwest::Method::from_bytes(b\"REPORT\".as_bytes())"));
    }

    #[test]
    fn codegen_notes_and_unsupported_bodies() {
        let d = json!({
            "name": "Upload", "method": "GET", "url": "https://x.test/a",
            "headers": [], "query": [],
            "body": { "type": "formData", "items": [
                { "id": "f1", "key": "file", "value": "", "file": true, "fileName": "a.png", "enabled": true }
            ]},
            "auth": { "type": "oauth2", "token": "" }
        });
        let code = generate_code(&d, "curl", &BTreeMap::new(), None);
        assert!(code.contains("multipart 含文件字段（a.png）"));
        assert!(code.contains("OAuth 2.0"));
        let node = generate_code(&d, "node", &BTreeMap::new(), None);
        assert!(node.starts_with("// multipart"));
    }

    #[test]
    fn custom_template_renders_vars_each_and_if() {
        let d = draft();
        let context = template_context(&d, &vars(&[("host", "api.test"), ("trace", "t1"), ("name", "Ada"), ("token", "secret")]), None);
        let rendered = render_code_template(
            "{{method}} {{urlCamel}}-{{nameCamel}}\n{{#each headers}}{{key}}: {{value}};\n{{/each}}{{#if hasBody}}BODY={{body}}{{/if}}{{missingToken}}",
            &context,
        );
        assert!(rendered.code.contains("POST "));
        assert!(rendered.code.contains("createUser"));
        assert!(rendered.code.contains("X-Trace: t1;"));
        assert!(rendered.code.contains("BODY={\"name\":\"Ada\"}"));
        assert_eq!(rendered.unknown_tokens, vec!["urlCamel".to_string(), "missingToken".to_string()]);
    }
}
