//! Import / export conversion library for the native GPUI client.
//!
//! Mirrors the Web `src/lib/exportFormats.ts` + `src/lib/transfer/*` public
//! contract: a closed 22-entry format registry grouped into 11 families, the
//! single redaction gate (`redact_snapshot` on the way in, `redact_free_text`
//! on the way out), format detection + read-only import preview, and
//! placement/merge rules for imported collections, environments and models.
//!
//! Nothing here mutates the workspace; callers hand in a snapshot reference and
//! receive rendered text or an updated copy.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

// ------------------------------------------------------------ 格式注册表 ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExportFamily {
    Postman,
    Openapi,
    Swagger,
    Insomnia,
    Har,
    Curl,
    Doc,
    Sdk,
    TestAssets,
    Bruno,
    Opencollection,
}

impl ExportFamily {
    pub fn id(self) -> &'static str {
        match self {
            Self::Postman => "postman",
            Self::Openapi => "openapi",
            Self::Swagger => "swagger",
            Self::Insomnia => "insomnia",
            Self::Har => "har",
            Self::Curl => "curl",
            Self::Doc => "doc",
            Self::Sdk => "sdk",
            Self::TestAssets => "test-assets",
            Self::Bruno => "bruno",
            Self::Opencollection => "opencollection",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        EXPORT_FORMAT_GROUPS.iter().copied().find(|family| family.id() == id)
    }

    /// Web `EXPORT_FORMAT_GROUPS[].label` (the zh dictionary value).
    pub fn label(self) -> &'static str {
        match self {
            Self::Postman => "Postman 集合 / 环境",
            Self::Openapi => "OpenAPI",
            Self::Swagger => "Swagger",
            Self::Insomnia => "Insomnia 集合",
            Self::Har => "HAR 归档",
            Self::Curl => "cURL 命令",
            Self::Doc => "接口文档",
            Self::Sdk => "SDK 客户端",
            Self::TestAssets => "测试资产 · reqora.test.v1",
            Self::Bruno => "Bruno 集合（多文件清单）",
            Self::Opencollection => "OpenCollection",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportFormatSpec {
    pub id: &'static str,
    pub family: ExportFamily,
    pub version: &'static str,
    pub label: &'static str,
    pub variant: &'static str,
    pub description: &'static str,
    pub file_name: &'static str,
    pub extension: &'static str,
    pub media_type: &'static str,
    pub encrypted: bool,
}

pub const EXPORT_FORMAT_GROUPS: &[ExportFamily] = &[
    ExportFamily::Postman,
    ExportFamily::Openapi,
    ExportFamily::Swagger,
    ExportFamily::Insomnia,
    ExportFamily::Har,
    ExportFamily::Curl,
    ExportFamily::Doc,
    ExportFamily::Sdk,
    ExportFamily::TestAssets,
    ExportFamily::Bruno,
    ExportFamily::Opencollection,
];

pub const EXPORT_FORMATS: &[ExportFormatSpec] = &[
    ExportFormatSpec {
        id: "postman-v21", family: ExportFamily::Postman, version: "v2.1",
        label: "Postman 集合", variant: "v2.1 · JSON",
        description: "请求 / 文件夹 / 集合变量 / 脚本以注释降级，可直接导入 Postman 或 Newman",
        file_name: "reqora-postman-v2.1.json", extension: "json", media_type: "application/json", encrypted: false,
    },
    ExportFormatSpec {
        id: "postman-v20", family: ExportFamily::Postman, version: "v2.0",
        label: "Postman 集合", variant: "v2.0 · JSON",
        description: "兼容旧版 Postman / 第三方工具的 v2.0 schema",
        file_name: "reqora-postman-v2.0.json", extension: "json", media_type: "application/json", encrypted: false,
    },
    ExportFormatSpec {
        id: "postman-env", family: ExportFamily::Postman, version: "环境文件",
        label: "Postman 环境", variant: "环境 · JSON",
        description: "活动环境的变量名；私密值按脱敏出口置空并标记为 secret 类型",
        file_name: "reqora.postman_environment.json", extension: "json", media_type: "application/json", encrypted: false,
    },
    ExportFormatSpec {
        id: "openapi-303-json", family: ExportFamily::Openapi, version: "3.0.3",
        label: "OpenAPI", variant: "3.0.3 · JSON",
        description: "Swagger / Apifox / Postman 通用导入格式",
        file_name: "reqora-openapi-3.0.3.json", extension: "json", media_type: "application/json", encrypted: false,
    },
    ExportFormatSpec {
        id: "openapi-303-yaml", family: ExportFamily::Openapi, version: "3.0.3",
        label: "OpenAPI", variant: "3.0.3 · YAML",
        description: "与 JSON 版同构，便于 Git diff / 手工编辑",
        file_name: "reqora-openapi-3.0.3.yaml", extension: "yaml", media_type: "application/yaml", encrypted: false,
    },
    ExportFormatSpec {
        id: "openapi-310-json", family: ExportFamily::Openapi, version: "3.1.0",
        label: "OpenAPI", variant: "3.1.0 · JSON",
        description: "带 jsonSchemaDialect，面向 JSON Schema 2020-12 的工具链",
        file_name: "reqora-openapi-3.1.0.json", extension: "json", media_type: "application/json", encrypted: false,
    },
    ExportFormatSpec {
        id: "openapi-310-yaml", family: ExportFamily::Openapi, version: "3.1.0",
        label: "OpenAPI", variant: "3.1.0 · YAML",
        description: "3.1.0 的 YAML 形式",
        file_name: "reqora-openapi-3.1.0.yaml", extension: "yaml", media_type: "application/yaml", encrypted: false,
    },
    ExportFormatSpec {
        id: "swagger-20-json", family: ExportFamily::Swagger, version: "2.0",
        label: "Swagger", variant: "2.0 · JSON",
        description: "由 3.0.3 文档降级转换（requestBody → body/formData 参数）",
        file_name: "reqora-swagger-2.0.json", extension: "json", media_type: "application/json", encrypted: false,
    },
    ExportFormatSpec {
        id: "swagger-20-yaml", family: ExportFamily::Swagger, version: "2.0",
        label: "Swagger", variant: "2.0 · YAML",
        description: "Swagger 2.0 的 YAML 形式",
        file_name: "reqora-swagger-2.0.yaml", extension: "yaml", media_type: "application/yaml", encrypted: false,
    },
    ExportFormatSpec {
        id: "insomnia-v4", family: ExportFamily::Insomnia, version: "v4",
        label: "Insomnia 集合", variant: "v4 · JSON",
        description: "__export_format 4 / resources[] 扁平表，兼容旧版 Insomnia",
        file_name: "reqora-insomnia-v4.json", extension: "json", media_type: "application/json", encrypted: false,
    },
    ExportFormatSpec {
        id: "insomnia-v5", family: ExportFamily::Insomnia, version: "v5",
        label: "Insomnia 集合", variant: "v5 · JSON",
        description: "collection.insomnia.rest/5.0 层级集合格式",
        file_name: "reqora-insomnia-v5.json", extension: "json", media_type: "application/json", encrypted: false,
    },
    ExportFormatSpec {
        id: "har-12", family: ExportFamily::Har, version: "1.2",
        label: "HAR 归档", variant: "1.2 · JSON",
        description: "log.entries 抓包归档，可被 DevTools / 抓包工具读取",
        file_name: "reqora-requests.har", extension: "har", media_type: "application/json", encrypted: false,
    },
    ExportFormatSpec {
        id: "curl", family: ExportFamily::Curl, version: "命令集",
        label: "cURL 命令", variant: "多请求 · sh",
        description: "每个接口一条命令，鉴权值统一以 {{占位符}} 表示",
        file_name: "reqora-requests.sh", extension: "sh", media_type: "text/x-shellscript", encrypted: false,
    },
    ExportFormatSpec {
        id: "markdown", family: ExportFamily::Doc, version: "—",
        label: "Markdown 接口文档", variant: "Markdown · md",
        description: "公共章节 + 全部接口的参数表与响应示例",
        file_name: "reqora-api-docs.md", extension: "md", media_type: "text/markdown", encrypted: false,
    },
    ExportFormatSpec {
        id: "docsite", family: ExportFamily::Doc, version: "HTML",
        label: "文档站", variant: "单文件 HTML",
        description: "含页内在线调试的单文件静态站点",
        file_name: "reqora-api-docs.html", extension: "html", media_type: "text/html", encrypted: false,
    },
    ExportFormatSpec {
        id: "docsite-encrypted", family: ExportFamily::Doc, version: "HTML · AES-GCM",
        label: "加密文档站", variant: "单文件 HTML · 需密码",
        description: "AES-GCM 加密，凭密码在浏览器解锁",
        file_name: "reqora-api-docs-encrypted.html", extension: "html", media_type: "text/html", encrypted: true,
    },
    ExportFormatSpec {
        id: "sdk-ts", family: ExportFamily::Sdk, version: "TypeScript",
        label: "TypeScript SDK", variant: "fetch 客户端",
        description: "全集合 fetch 客户端与派生数据模型类型",
        file_name: "reqora-api-client.ts", extension: "ts", media_type: "text/typescript", encrypted: false,
    },
    ExportFormatSpec {
        id: "sdk-python", family: ExportFamily::Sdk, version: "Python",
        label: "Python SDK", variant: "requests 客户端",
        description: "全集合 requests 客户端，含请求体示例",
        file_name: "reqora-api-client.py", extension: "py", media_type: "text/x-python", encrypted: false,
    },
    ExportFormatSpec {
        id: "test-assets-v1", family: ExportFamily::TestAssets, version: "1",
        label: "测试资产", variant: "reqora.test.v1 · YAML",
        description: "用例 / 场景 / 套件 / 断言 / 脚本 / Mock / CSV / 变量名清单；可 diff、可往返导入；私密值不带出",
        file_name: "reqora.test.v1.yaml", extension: "yaml", media_type: "application/yaml", encrypted: false,
    },
    ExportFormatSpec {
        id: "bruno-collection", family: ExportFamily::Bruno, version: "v1",
        label: "Bruno 集合", variant: "文件清单 · JSON",
        description: "返回确定的 JSON 文件清单（schema: reqora.bruno.v1 + files{相对路径:内容} + warnings[]），不是单文件 .bru；导出时展开成目录",
        file_name: "reqora-bruno.json", extension: "json", media_type: "application/json", encrypted: false,
    },
    ExportFormatSpec {
        id: "opencollection-v1", family: ExportFamily::Opencollection, version: "1.0.0",
        label: "OpenCollection", variant: "单文件 · YAML",
        description: "单文件 YAML（opencollection / info / requests / variables / warnings[]），含不可表达部分的降级报告",
        file_name: "reqora-opencollection.yaml", extension: "yaml", media_type: "application/yaml", encrypted: false,
    },
];

pub fn export_format_spec(id: &str) -> Option<&'static ExportFormatSpec> {
    EXPORT_FORMATS.iter().find(|spec| spec.id == id)
}

pub fn formats_of_family(family: ExportFamily) -> Vec<&'static ExportFormatSpec> {
    EXPORT_FORMATS.iter().filter(|spec| spec.family == family).collect()
}

// ---------------------------------------------------------------- 小工具 ----

static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn uid(prefix: &str) -> String {
    let n = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{n}", now_ms())
}

fn s<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn arr<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn row_enabled(row: &Value) -> bool {
    row.get("enabled").and_then(Value::as_bool).unwrap_or(true)
}

fn row_secret(row: &Value) -> bool {
    row.get("secret").and_then(Value::as_bool).unwrap_or(false)
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    for ch in text.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').chars().take(32).collect::<String>();
    if trimmed.is_empty() { "imported".into() } else { trimmed }
}

// ------------------------------------------------------------ YAML 读写 ----

#[derive(Clone)]
struct YLine {
    indent: usize,
    text: String,
}

fn is_yaml_block_scalar_header(text: &str) -> bool {
    let Some((_, rest)) = split_yaml_pair(text) else {
        return false;
    };
    yaml_block_scalar_indicator(&rest).is_some()
}

fn yaml_block_scalar_indicator(rest: &str) -> Option<(bool, Option<char>)> {
    let marker = rest.split('#').next().unwrap_or(rest).trim();
    let mut chars = marker.chars();
    let folded = match chars.next()? {
        '|' => false,
        '>' => true,
        _ => return None,
    };
    let chomp = match chars.next() {
        None => None,
        Some(value @ ('+' | '-')) => Some(value),
        Some(_) => return None,
    };
    chars.next().is_none().then_some((folded, chomp))
}

fn yaml_lines(text: &str) -> Result<Vec<YLine>, String> {
    let mut lines = Vec::new();
    let mut block_parent: Option<usize> = None;
    for (line_no, raw) in text.lines().enumerate() {
        let leading = raw.chars().take_while(|ch| *ch == ' ').count();
        let rest = raw.get(leading..).unwrap_or("");
        if let Some(parent) = block_parent {
            if rest.trim().is_empty() {
                lines.push(YLine { indent: parent + 1, text: String::new() });
                continue;
            }
            if leading > parent {
                lines.push(YLine { indent: leading, text: rest.trim_end().to_string() });
                continue;
            }
            block_parent = None;
        }
        if rest.starts_with('\t') {
            return Err(format!("第 {} 行使用了 Tab 缩进，请改为空格缩进", line_no + 1));
        }
        let content = rest.trim_end();
        if content.trim().is_empty() || content.trim_start().starts_with('#') {
            continue;
        }
        let indent = leading;
        let text = content.to_string();
        if is_yaml_block_scalar_header(&text) {
            block_parent = Some(indent);
        }
        lines.push(YLine { indent, text });
    }
    if text.ends_with('\n')
        && let Some(parent) = block_parent
    {
        lines.push(YLine { indent: parent + 1, text: String::new() });
    }
    Ok(lines)
}

fn split_top_level(input: &str, delimiter: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    let mut escaped = false;
    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote == Some('"') {
            current.push(ch);
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            current.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                current.push(ch);
            }
            '[' | '{' => {
                depth += 1;
                current.push(ch);
            }
            ']' | '}' => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            c if c == delimiter && depth == 0 => {
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(ch),
        }
    }
    parts.push(current);
    parts
}

fn split_yaml_pair(input: &str) -> Option<(String, String)> {
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    let mut escaped = false;
    let chars: Vec<char> = input.chars().collect();
    for (index, ch) in chars.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if *ch == '\\' && quote == Some('"') {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if *ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(*ch),
            '[' | '{' => depth += 1,
            ']' | '}' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => {
                let next = chars.get(index + 1);
                if next.is_none() || next == Some(&' ') || next == Some(&'\t') {
                    let key = chars[..index].iter().collect::<String>();
                    let rest = chars[index + 1..].iter().collect::<String>();
                    let key = unquote_yaml(key.trim());
                    if key.is_empty() {
                        return None;
                    }
                    return Some((key, rest.trim().to_string()));
                }
            }
            _ => {}
        }
    }
    None
}

fn unquote_yaml(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        return trimmed[1..trimmed.len() - 1].replace("''", "'");
    }
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        if let Ok(parsed) = serde_json::from_str::<String>(trimmed) {
            return parsed;
        }
        return trimmed[1..trimmed.len() - 1].to_string();
    }
    trimmed.to_string()
}

fn fold_yaml_parts(parts: &[String]) -> String {
    let mut folded = parts.first().cloned().unwrap_or_default();
    for index in 1..parts.len() {
        let part = &parts[index];
        if part.is_empty() {
            folded.push('\n');
        } else if parts[index - 1].is_empty() {
            folded.push_str(part);
        } else if part.starts_with(' ') || parts[index - 1].starts_with(' ') {
            folded.push('\n');
            folded.push_str(part);
        } else {
            folded.push(' ');
            folded.push_str(part);
        }
    }
    folded
}

fn parse_yaml_scalar(raw: &str) -> Result<Value, String> {
    let mut quote: Option<char> = None;
    let mut comment_at = None;
    let mut escaped = false;
    for (index, ch) in raw.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && quote == Some('"') {
            escaped = true;
            continue;
        }
        if let Some(active) = quote {
            if ch == active {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == '#'
            && (index == 0 || raw[..index].chars().next_back().is_some_and(char::is_whitespace))
        {
            comment_at = Some(index);
            break;
        }
    }
    let trimmed = &raw[..comment_at.unwrap_or(raw.len())];
    let trimmed = trimmed.trim();
    if trimmed.is_empty() {
        return Ok(Value::Null);
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "null" | "~") {
        return Ok(Value::Null);
    }
    if lower == "true" {
        return Ok(Value::Bool(true));
    }
    if lower == "false" {
        return Ok(Value::Bool(false));
    }
    if trimmed.starts_with('"') {
        if !trimmed.ends_with('"') || trimmed.len() < 2 {
            return Err("YAML 引号未闭合".into());
        }
        return serde_json::from_str::<String>(trimmed)
            .map(Value::String)
            .map_err(|_| "YAML 双引号字符串转义无效".to_string());
    }
    if trimmed.starts_with('\'') {
        if !trimmed.ends_with('\'') || trimmed.len() < 2 {
            return Err("YAML 引号未闭合".into());
        }
        return Ok(Value::String(unquote_yaml(trimmed)));
    }
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let inner = inner.trim_end();
        let inner = inner.strip_suffix(',').unwrap_or(inner);
        if inner.trim().is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        let mut values = Vec::new();
        for part in split_top_level(inner, ',') {
            values.push(parse_yaml_scalar(&part)?);
        }
        return Ok(Value::Array(values));
    }
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let inner = inner.trim_end();
        let inner = inner.strip_suffix(',').unwrap_or(inner);
        let mut map = Map::new();
        if !inner.trim().is_empty() {
            for part in split_top_level(inner, ',') {
                if let Some((key, rest)) = split_yaml_pair(&part) {
                    map.insert(key, parse_yaml_scalar(&rest)?);
                }
            }
        }
        return Ok(Value::Object(map));
    }
    if let Ok(number) = trimmed.parse::<i64>() {
        return Ok(json!(number));
    }
    if let Ok(number) = trimmed.parse::<f64>()
        && trimmed.contains('.')
    {
        return Ok(json!(number));
    }
    Ok(Value::String(trimmed.to_string()))
}

struct YamlParser {
    lines: Vec<YLine>,
    pos: usize,
}

impl YamlParser {
    fn peek(&self) -> Option<&YLine> {
        self.lines.get(self.pos)
    }

    fn parse_block(&mut self, indent: usize) -> Result<Value, String> {
        let Some(line) = self.peek() else { return Ok(Value::Null); };
        if line.indent != indent {
            return Ok(Value::Null);
        }
        if line.text == "-" || line.text.starts_with("- ") {
            self.parse_seq(indent)
        } else {
            self.parse_map(indent)
        }
    }

    fn parse_map(&mut self, indent: usize) -> Result<Value, String> {
        let mut map = Map::new();
        while let Some(line) = self.peek() {
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return Err(format!("YAML 缩进异常（第 {} 行）", self.pos + 1));
            }
            if line.text == "-" || line.text.starts_with("- ") {
                break;
            }
            let text = line.text.clone();
            let Some((key, rest)) = split_yaml_pair(&text) else {
                return Err(format!("YAML 缺少冒号: {text}"));
            };
            self.pos += 1;
            let value = if rest.is_empty() {
                match self.peek() {
                    Some(next) if next.indent > indent => self.parse_block(next.indent)?,
                    _ => Value::Null,
                }
            } else if let Some((folded, chomp)) = yaml_block_scalar_indicator(&rest) {
                let strip = chomp == Some('-');
                let mut collected: Vec<YLine> = Vec::new();
                while let Some(next) = self.peek() {
                    if next.indent <= indent {
                        break;
                    }
                    collected.push(next.clone());
                    self.pos += 1;
                }
                let base_indent = collected.iter()
                    .filter(|line| !line.text.is_empty())
                    .map(|line| line.indent)
                    .min()
                    .unwrap_or(indent + 1);
                let parts: Vec<String> = collected.iter().map(|line| {
                    if line.text.is_empty() {
                        String::new()
                    } else {
                        format!("{}{}", " ".repeat(line.indent.saturating_sub(base_indent)), line.text)
                    }
                }).collect();
                let formatted =
                    if folded { fold_yaml_parts(&parts) } else { parts.join("\n") };
                Value::String(if strip { formatted.trim_end_matches('\n').to_string() } else { formatted })
            } else {
                parse_yaml_scalar(&rest)?
            };
            map.insert(key, value);
        }
        Ok(Value::Object(map))
    }

    fn parse_seq(&mut self, indent: usize) -> Result<Value, String> {
        let mut list = Vec::new();
        while let Some(line) = self.peek() {
            if line.indent != indent || !(line.text == "-" || line.text.starts_with("- ")) {
                break;
            }
            let text = line.text.clone();
            let rest = text[1..].trim_start().to_string();
            self.pos += 1;
            if rest.is_empty() {
                let value = match self.peek() {
                    Some(next) if next.indent > indent => self.parse_block(next.indent)?,
                    _ => Value::Null,
                };
                list.push(value);
                continue;
            }
            if split_yaml_pair(&rest).is_some() {
                let mut map = Map::new();
                // First pair lives on the dash line; following pairs sit at
                // the sequence child's indentation.
                let mut first_map = Map::new();
                if let Some((key, value)) = split_yaml_pair(&rest) {
                    if value.is_empty() {
                        let nested = match self.peek() {
                            Some(next) if next.indent > indent => Some(self.parse_block(next.indent)?),
                            _ => None,
                        };
                        first_map.insert(key, nested.unwrap_or(Value::Null));
                    } else {
                        first_map.insert(key, parse_yaml_scalar(&value)?);
                    }
                }
                for (key, value) in first_map {
                    map.insert(key, value);
                }
                if let Some(next) = self.peek()
                    && next.indent > indent
                    && !(next.text == "-" || next.text.starts_with("- "))
                {
                    let child_indent = next.indent;
                    if let Value::Object(more) = self.parse_map(child_indent)? {
                        for (key, value) in more {
                            map.insert(key, value);
                        }
                    }
                }
                list.push(Value::Object(map));
            } else {
                list.push(parse_yaml_scalar(&rest)?);
            }
        }
        Ok(Value::Array(list))
    }
}

/// Minimal YAML subset parser (block mappings/sequences, flow collections,
/// quoted scalars, block literals) — enough for OpenAPI / Insomnia / test
/// assets documents handled by the import dialog.
pub fn parse_yaml(text: &str) -> Result<Value, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines = yaml_lines(text)?;
    if lines.is_empty() {
        return Ok(Value::Null);
    }
    let mut parser = YamlParser { lines, pos: 0 };
    let first = parser.peek().map(|line| line.indent).unwrap_or(0);
    let value = parser.parse_block(first)?;
    if parser.pos < parser.lines.len() {
        return Err(format!("YAML 存在未解析内容（第 {} 行）", parser.pos + 1));
    }
    Ok(value)
}

fn yaml_key(key: &str) -> String {
    let plain = !key.is_empty()
        && key.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '/' | '{' | '}' | '$' | '-'));
    if plain {
        key.to_string()
    } else {
        serde_json::to_string(key).unwrap_or_else(|_| format!("\"{key}\""))
    }
}

fn yaml_scalar(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some("null".into()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(number) => Some(number.to_string()),
        Value::String(text) => {
            if text.is_empty() {
                return Some("\"\"".into());
            }
            let lower = text.to_ascii_lowercase();
            let numeric = text.parse::<f64>().is_ok();
            let plain = !numeric
                && !matches!(lower.as_str(), "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~")
                && text.chars().all(|ch| !ch.is_control())
                && !text.starts_with(' ')
                && !text.ends_with(' ')
                && !text.contains(": ")
                && !text.contains(" #")
                && !matches!(text.chars().next(), Some('-' | '?' | ':' | '[' | ']' | '{' | '}' | ',' | '&' | '*' | '!' | '|' | '>' | '\'' | '"' | '%' | '@' | '`'));
            if plain {
                Some(text.clone())
            } else {
                Some(serde_json::to_string(text).unwrap_or_else(|_| format!("{text:?}")))
            }
        }
        _ => None,
    }
}

fn yaml_inline(value: &Value) -> Option<String> {
    match value {
        Value::Array(items) if items.is_empty() => Some("[]".into()),
        Value::Object(map) if map.is_empty() => Some("{}".into()),
        Value::Array(_) | Value::Object(_) => None,
        other => yaml_scalar(other),
    }
}

fn yaml_block(value: &Value, indent: usize, out: &mut Vec<String>) {
    let pad = " ".repeat(indent);
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if let Some(inline) = yaml_inline(child) {
                    out.push(format!("{pad}{}: {inline}", yaml_key(key)));
                } else {
                    out.push(format!("{pad}{}:", yaml_key(key)));
                    yaml_block(child, indent + 2, out);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                if let Some(inline) = yaml_inline(item) {
                    out.push(format!("{pad}- {inline}"));
                } else {
                    out.push(format!("{pad}-"));
                    yaml_block(item, indent + 2, out);
                }
            }
        }
        other => out.push(format!("{pad}{}", yaml_inline(other).unwrap_or_else(|| "null".into()))),
    }
}

pub fn to_yaml(value: &Value) -> String {
    let mut lines = Vec::new();
    yaml_block(value, 0, &mut lines);
    format!("{}\n", lines.join("\n"))
}

// ---------------------------------------------------------- 请求读取辅助 ----

#[derive(Clone)]
pub struct RequestRef {
    pub collection: String,
    pub request: Value,
}

fn push_requests_from_items(collection: &str, items: &[Value], out: &mut Vec<RequestRef>) {
    for item in items {
        if item.get("items").and_then(Value::as_array).is_some() && item.get("url").and_then(Value::as_str).is_none() {
            push_requests_from_items(collection, arr(item, "items"), out);
        } else {
            out.push(RequestRef { collection: collection.to_string(), request: item.clone() });
        }
    }
}

pub fn all_requests(snapshot: &Value) -> Vec<RequestRef> {
    let mut out = Vec::new();
    for collection in arr(snapshot, "collections") {
        let name = s(collection, "name");
        let name = if name.is_empty() { "集合" } else { name };
        push_requests_from_items(name, arr(collection, "items"), &mut out);
        // Folders may live in `folders` with their own item lists.
        for folder in arr(collection, "folders") {
            let folder_name = s(folder, "name");
            let label = if folder_name.is_empty() { name.to_string() } else { folder_name.to_string() };
            push_requests_from_items(&label, arr(folder, "items"), &mut out);
        }
    }
    out
}

fn body_text(req: &Value) -> String {
    let body = req.get("body").cloned().unwrap_or(Value::Null);
    match s(&body, "type") {
        "json" | "raw" => s(&body, "content").to_string(),
        "graphql" => {
            let query = s(&body, "query");
            let variables = s(&body, "variables");
            if variables.is_empty() {
                format!("{{\"query\":{}}}", serde_json::to_string(query).unwrap_or_else(|_| "\"\"".into()))
            } else {
                format!(
                    "{{\"query\":{},\"variables\":{}}}",
                    serde_json::to_string(query).unwrap_or_else(|_| "\"\"".into()),
                    variables,
                )
            }
        }
        "formUrlEncoded" | "formData" => {
            let mut pairs = Vec::new();
            for row in arr(&body, "items") {
                if row_enabled(row) && !s(row, "key").is_empty() {
                    pairs.push(format!("{}={}", url_encode(s(row, "key")), url_encode(s(row, "value"))));
                }
            }
            pairs.join("&")
        }
        _ => String::new(),
    }
}

fn url_encode(input: &str) -> String {
    let mut out = String::new();
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn query_pairs(req: &Value) -> Vec<(String, String, bool)> {
    arr(req, "query").iter()
        .filter(|row| !s(row, "key").is_empty())
        .map(|row| (s(row, "key").to_string(), s(row, "value").to_string(), row_enabled(row)))
        .collect()
}

fn full_url(req: &Value) -> String {
    let base = s(req, "url").trim().to_string();
    let enabled: Vec<(String, String)> = query_pairs(req).into_iter()
        .filter(|(key, _, enabled)| *enabled && !key.is_empty())
        .map(|(key, value, _)| (key, value))
        .collect();
    if enabled.is_empty() || base.contains('?') {
        return base;
    }
    let query = enabled.iter()
        .map(|(key, value)| if value.is_empty() { url_encode(key) } else { format!("{}={}", url_encode(key), url_encode(value)) })
        .collect::<Vec<_>>()
        .join("&");
    if query.is_empty() { base } else { format!("{base}?{query}") }
}

fn auth_type(req: &Value) -> &str {
    req.get("auth").and_then(|auth| auth.get("type")).and_then(Value::as_str).unwrap_or("none")
}

fn header_rows(req: &Value) -> Vec<(String, String, bool)> {
    let mut rows: Vec<(String, String, bool)> = arr(req, "headers").iter()
        .filter(|row| !s(row, "key").is_empty())
        .map(|row| (s(row, "key").to_string(), s(row, "value").to_string(), row_enabled(row)))
        .collect();
    let auth = req.get("auth").cloned().unwrap_or(Value::Null);
    let auth_kind = auth_type(req);
    let has_header = |name: &str, rows: &[(String, String, bool)]| rows.iter().any(|(key, _, _)| key.eq_ignore_ascii_case(name));
    match auth_kind {
        "bearer" | "oauth2" => {
            if !has_header("Authorization", &rows) {
                rows.push(("Authorization".into(), "Bearer {{token}}".into(), true));
            }
        }
        "basic" => {
            if !has_header("Authorization", &rows) {
                rows.push(("Authorization".into(), "Basic {{basicAuth}}".into(), true));
            }
        }
        "apiKey" => {
            let key = s(&auth, "key");
            let name = if key.is_empty() { "X-API-Key" } else { key };
            let location = s(&auth, "location");
            if location != "query" && !has_header(name, &rows) {
                rows.push((name.to_string(), "{{apiKey}}".into(), true));
            }
        }
        _ => {}
    }
    rows
}

fn placeholder_auth(auth: &Value) -> Value {
    match s(auth, "type") {
        "bearer" => json!({ "type": "bearer", "token": "{{token}}" }),
        "basic" => json!({ "type": "basic", "username": "{{username}}", "password": "{{password}}" }),
        "digest" => json!({ "type": "digest", "username": "{{username}}", "password": "{{password}}" }),
        "ntlm" => json!({ "type": "ntlm", "username": "{{username}}", "password": "{{password}}", "domain": "{{domain}}", "workstation": "" }),
        "apiKey" => json!({
            "type": "apiKey",
            "key": s(auth, "key"),
            "value": "{{apiKey}}",
            "location": s(auth, "location"),
        }),
        "oauth2" => {
            let mut out = Map::new();
            out.insert("type".into(), json!("oauth2"));
            for key in ["grant", "tokenUrl", "scope"] {
                let value = s(auth, key);
                if !value.is_empty() {
                    out.insert(key.into(), json!(value));
                }
            }
            out.insert("accessToken".into(), json!("{{token}}"));
            Value::Object(out)
        }
        "awsSigV4" => json!({
            "type": "awsSigV4", "accessKeyId": "<redacted>", "secretAccessKey": "<redacted>",
            "region": s(auth, "region"), "service": s(auth, "service"),
        }),
        "mtls" => {
            let mut out = Map::new();
            out.insert("type".into(), json!("mtls"));
            for key in ["serverName", "minTlsVersion"] {
                let value = s(auth, key);
                if !value.is_empty() {
                    out.insert(key.into(), json!(value));
                }
            }
            Value::Object(out)
        }
        other => json!({ "type": other }),
    }
}

fn usable_rows(rows: &[Value]) -> Vec<&Value> {
    rows.iter().filter(|row| row_enabled(row) && !s(row, "key").is_empty()).collect()
}

fn environment_rows(snapshot: &Value) -> Vec<Value> {
    let active_id = s(snapshot, "activeEnvironmentId");
    let environments = arr(snapshot, "environments");
    let active = environments.iter()
        .find(|env| !active_id.is_empty() && s(env, "id") == active_id)
        .or_else(|| environments.first());
    active.map(|env| arr(env, "variables").to_vec()).unwrap_or_default()
}

// ------------------------------------------------------------ 导入检测 ----

pub fn detect_format(content: &str) -> &'static str {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return "unknown";
    }
    if let Ok(data) = serde_json::from_str::<Value>(trimmed)
        && let Some(record) = data.as_object()
    {
        if record.get("schema").and_then(Value::as_str) == Some("reqora.test.v1") {
            return "test-assets";
        }
        let info_schema = record.get("info").and_then(Value::as_object)
            .and_then(|info| info.get("schema")).and_then(Value::as_str).unwrap_or("");
        if info_schema.to_ascii_lowercase().contains("postman") {
            return "postman";
        }
        if record.get("openapi").is_some_and(Value::is_string) || record.get("swagger").is_some_and(Value::is_string) {
            return "openapi";
        }
        if record.get("log").and_then(Value::as_object).and_then(|log| log.get("entries")).is_some_and(Value::is_array) {
            return "har";
        }
        if let Some(values) = record.get("values").and_then(Value::as_array)
            && !values.is_empty()
            && values.iter().all(|entry| entry.get("key").and_then(Value::as_str).is_some_and(|key| !key.trim().is_empty()))
        {
            let scope = record.get("_postman_variable_scope").and_then(Value::as_str).is_some();
            if scope || (record.get("info").is_none() && record.get("log").is_none()) || is_postman_env_list(record) {
                return "postman-env";
            }
        }
        if is_insomnia_v5(record) || is_insomnia_v4(record) {
            return "insomnia";
        }
    }
    for line in trimmed.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("schema:")
            && unquote_yaml(rest.trim()) == "reqora.test.v1"
        {
            return "test-assets";
        }
    }
    let lower = trimmed.chars().take(2000).collect::<String>().to_ascii_lowercase();
    if lower.contains("postman_collection") || lower.contains("schema.getpostman.com") {
        return "postman";
    }
    if trimmed.lines().any(|line| {
        let t = line.trim_start();
        t.starts_with("openapi:") || t.starts_with("swagger: 2") || t.starts_with("swagger: \"2") || t.starts_with("swagger: '2")
    }) {
        return "openapi";
    }
    let has_meta = trimmed.lines().any(|line| line.trim() == "meta {");
    let has_method_block = trimmed.lines().any(|line| {
        let t = line.trim();
        ["get", "post", "put", "patch", "delete", "head", "options"].iter()
            .any(|method| *t == format!("{method} {{"))
    });
    if has_meta && has_method_block {
        return "bruno";
    }
    let http_request_line = trimmed.lines().any(|line| {
        let t = line.trim_start();
        let mut parts = t.split_whitespace();
        let method = parts.next().unwrap_or("").to_ascii_lowercase();
        matches!(method.as_str(), "get" | "post" | "put" | "patch" | "delete" | "head" | "options" | "trace" | "connect")
            && parts.next().is_some()
    });
    if http_request_line && (trimmed.lines().any(|line| line.trim_start().starts_with("###"))
        || trimmed.lines().any(|line| {
            let t = line.trim_start();
            t.starts_with('@') && t.split_whitespace().next().is_some_and(|token| token.ends_with('=') || token.contains("="))
        }))
    {
        return "http";
    }
    if http_request_line && trimmed.lines().any(|line| {
        let t = line.trim();
        t.eq_ignore_ascii_case("[Asserts]") || t.eq_ignore_ascii_case("[Captures]")
    }) {
        return "hurl";
    }
    if !trimmed.to_ascii_lowercase().trim_start().starts_with("curl")
        && trimmed.lines().any(|line| {
            let t = line.trim_start();
            (t.starts_with("http ") || t.starts_with("https ") || t.starts_with("HTTP ") || t.starts_with("HTTPS "))
                && t.split_whitespace().count() >= 2
        })
    {
        return "httpie";
    }
    if lower.contains("collection.insomnia.rest/5") || trimmed.lines().any(|line| line.trim_start().starts_with("__export_format: 4")) {
        return "insomnia";
    }
    "unknown"
}

fn is_postman_env_list(record: &Map<String, Value>) -> bool {
    record.get("_postman_variable_scope").is_some_and(is_non_empty)
}

fn is_non_empty(value: &Value) -> bool {
    match value {
        Value::String(text) => !text.trim().is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        _ => true,
    }
}

fn is_insomnia_v4(record: &Map<String, Value>) -> bool {
    record.get("__export_format").and_then(Value::as_i64) == Some(4)
        && record.get("resources").and_then(Value::as_array).is_some()
}

fn is_insomnia_v5(record: &Map<String, Value>) -> bool {
    let resources = record.get("resources").and_then(Value::as_array);
    resources.is_some_and(|list| list.iter().any(|item| {
        item.get("_type").and_then(Value::as_str)
            .is_some_and(|kind| kind == "collection.insomnia.rest/5.0" || kind.starts_with("collection.insomnia.rest/5"))
    }))
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub format: String,
    pub collection_names: Vec<String>,
    pub request_count: usize,
    pub environment_names: Vec<String>,
    pub model_names: Vec<String>,
    pub variable_names: Vec<String>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_files: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct ImportResult {
    pub collections: Vec<Value>,
    pub environments: Vec<Value>,
    pub models: Vec<Value>,
    pub warnings: Vec<String>,
}

impl ImportResult {
}

fn request_row(name: &str, method: &str, url: &str) -> Value {
    json!({
        "id": uid("req"),
        "name": if name.trim().is_empty() { "未命名请求" } else { name.trim() },
        "method": if method.trim().is_empty() { "GET".to_string() } else { method.trim().to_ascii_uppercase() },
        "url": url.trim(),
        "headers": [],
        "query": [],
        "body": { "type": "none" },
        "auth": { "type": "none" },
    })
}

fn kv_row(key: &str, value: &str, enabled: bool) -> Value {
    json!({ "id": uid("kv"), "key": key, "value": value, "enabled": enabled })
}

fn parse_query_from_url(url: &str) -> (String, Vec<Value>) {
    let Some((base, query)) = url.split_once('?') else {
        return (url.to_string(), Vec::new());
    };
    let rows = query.split('&').filter(|part| !part.is_empty()).map(|part| {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        kv_row(&url_decode(key), &url_decode(value), true)
    }).collect();
    (base.to_string(), rows)
}

fn url_decode(input: &str) -> String {
    let bytes = input.replace('+', " ").into_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&String::from_utf8_lossy(&bytes[index + 1..index + 3]), 16)
        {
            out.push(byte);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn parse_postman_request(node: &Value, folder: &str) -> Value {
    let name = s(node, "name");
    let req = node.get("request").unwrap_or(node);
    let method = s(req, "method");
    let raw_url = match req.get("url") {
        Some(Value::String(text)) => text.clone(),
        Some(obj @ Value::Object(_)) => {
            let raw = s(obj, "raw");
            if !raw.is_empty() {
                raw.to_string()
            } else {
                let host = obj.get("host").and_then(Value::as_array)
                    .map(|parts| parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("."))
                    .unwrap_or_default();
                let path = obj.get("path").and_then(Value::as_array)
                    .map(|parts| parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("/"))
                    .unwrap_or_default();
                if host.is_empty() { path } else { format!("{host}/{path}") }
            }
        }
        _ => String::new(),
    };
    let (base_url, mut query_rows) = parse_query_from_url(&raw_url);
    if let Some(obj) = req.get("url").and_then(Value::as_object)
        && let Some(rows) = obj.get("query").and_then(Value::as_array)
    {
        for row in rows {
            if let Some(key) = row.get("key").and_then(Value::as_str) {
                let enabled = !row.get("disabled").and_then(Value::as_bool).unwrap_or(false);
                query_rows.push(kv_row(key, row.get("value").and_then(Value::as_str).unwrap_or(""), enabled));
            }
        }
    }
    let mut out = request_row(name, method, &base_url);
    out["query"] = json!(query_rows);
    out["folder"] = json!(folder);
    if let Some(headers) = req.get("header").and_then(Value::as_array) {
        out["headers"] = json!(headers.iter().filter_map(|row| {
            let key = row.get("key").and_then(Value::as_str)?;
            let value = row.get("value").and_then(Value::as_str).unwrap_or("");
            let enabled = !row.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            Some(kv_row(key, value, enabled))
        }).collect::<Vec<_>>());
    }
    if let Some(body) = req.get("body").and_then(Value::as_object) {
        out["body"] = import_postman_body(body);
    }
    if let Some(auth) = req.get("auth").and_then(Value::as_object) {
        out["auth"] = import_postman_auth(auth);
    }
    out
}

fn import_postman_body(body: &Map<String, Value>) -> Value {
    match body.get("mode").and_then(Value::as_str).unwrap_or("none") {
        "raw" => {
            let text = body.get("raw").and_then(Value::as_str).unwrap_or("");
            let language = body.get("options").and_then(Value::as_object)
                .and_then(|options| options.get("raw")).and_then(Value::as_object)
                .and_then(|raw| raw.get("language")).and_then(Value::as_str).unwrap_or("json");
            if language == "json" || serde_json::from_str::<Value>(text).is_ok() {
                json!({ "type": "json", "content": text })
            } else {
                json!({ "type": "raw", "content": text })
            }
        }
        "urlencoded" => json!({
            "type": "formUrlEncoded",
            "items": body.get("urlencoded").and_then(Value::as_array).map(|rows| rows.iter().map(|row| {
                kv_row(
                    row.get("key").and_then(Value::as_str).unwrap_or(""),
                    row.get("value").and_then(Value::as_str).unwrap_or(""),
                    !row.get("disabled").and_then(Value::as_bool).unwrap_or(false),
                )
            }).collect::<Vec<_>>()).unwrap_or_default(),
        }),
        "formdata" => json!({
            "type": "formData",
            "items": body.get("formdata").and_then(Value::as_array).map(|rows| rows.iter().map(|row| {
                let mut item = kv_row(
                    row.get("key").and_then(Value::as_str).unwrap_or(""),
                    row.get("value").and_then(Value::as_str).unwrap_or(""),
                    !row.get("disabled").and_then(Value::as_bool).unwrap_or(false),
                );
                if row.get("type").and_then(Value::as_str) == Some("file") {
                    item["file"] = json!(row.get("src").and_then(Value::as_str).unwrap_or(""));
                }
                item
            }).collect::<Vec<_>>()).unwrap_or_default(),
        }),
        "graphql" => {
            let graphql = body.get("graphql").and_then(Value::as_object);
            let query = graphql.and_then(|g| g.get("query")).and_then(Value::as_str).unwrap_or("");
            let variables = graphql.and_then(|g| g.get("variables")).map(|v| match v {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            }).unwrap_or_default();
            json!({ "type": "graphql", "query": query, "variables": variables })
        }
        other => json!({ "type": other }),
    }
}

fn import_postman_auth(auth: &Map<String, Value>) -> Value {
    let kind = auth.get("type").and_then(Value::as_str).unwrap_or("none");
    let pick = |field: &str| -> String {
        auth.get(kind)
            .and_then(Value::as_array)
            .and_then(|rows| rows.iter()
                .find(|row| row.get("key").and_then(Value::as_str) == Some(field))
                .and_then(|row| row.get("value"))
                .and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    };
    match kind {
        "bearer" => json!({ "type": "bearer", "token": pick("token") }),
        "basic" => json!({ "type": "basic", "username": pick("username"), "password": pick("password") }),
        "digest" => json!({ "type": "digest", "username": pick("username"), "password": pick("password") }),
        "ntlm" => json!({ "type": "ntlm", "username": pick("username"), "password": pick("password"), "domain": pick("domain"), "workstation": pick("workstation") }),
        "apikey" => json!({
            "type": "apiKey",
            "key": pick("key"),
            "value": pick("value"),
            "location": if pick("in") == "query" { "query" } else { "header" },
        }),
        "oauth2" => json!({ "type": "oauth2", "accessToken": pick("accessToken") }),
        other => json!({ "type": other }),
    }
}

fn import_postman_collection(root: &Value, warnings: &mut Vec<String>) -> Result<Vec<Value>, String> {
    let info = root.get("info");
    let name = info.and_then(|info| info.get("name")).and_then(Value::as_str)
        .or_else(|| root.get("name").and_then(Value::as_str))
        .unwrap_or("导入的集合");
    let mut items = Vec::new();
    let raw_items = root.get("item").and_then(Value::as_array)
        .or_else(|| root.get("items").and_then(Value::as_array))
        .ok_or_else(|| "Postman 集合缺少 item 数组".to_string())?;
    fn walk(rows: &[Value], folder: &str, items: &mut Vec<Value>) {
        for row in rows {
            if let Some(children) = row.get("item").and_then(Value::as_array) {
                let next_folder = match (folder.is_empty(), s(row, "name")) {
                    (true, name) => name.to_string(),
                    (false, name) if !name.is_empty() => format!("{folder}/{name}"),
                    _ => folder.to_string(),
                };
                walk(children, &next_folder, items);
            } else {
                items.push(parse_postman_request(row, folder));
            }
        }
    }
    walk(raw_items, "", &mut items);
    if items.is_empty() {
        warnings.push("Postman 集合中未找到请求条目".into());
    }
    // Postman 专用动态变量提示（{{$guid}} 等）。
    if serde_json::to_string(root).map(|text| text.contains("{{$")).unwrap_or(false) {
        warnings.push("检测到 Postman 动态变量（如 {{$guid}}），导入后需改写为 Reqora 变量或脚本。".into());
    }
    Ok(vec![json!({ "name": name, "items": items })])
}

fn import_postman_environment(root: &Value) -> Result<ImportResult, String> {
    let Some(values) = root.get("values").and_then(Value::as_array) else {
        return Err("Postman 环境文件缺少 values 数组".into());
    };
    let name = s(root, "name");
    let name = if name.trim().is_empty() { "导入的环境" } else { name.trim() };
    let mut variables = Vec::new();
    for row in values {
        let key = row.get("key").and_then(Value::as_str).unwrap_or("").trim();
        if key.is_empty() {
            continue;
        }
        variables.push(json!({
            "id": uid("var"),
            "key": key,
            "value": row.get("value").and_then(Value::as_str).unwrap_or(""),
            "enabled": !row.get("disabled").and_then(Value::as_bool).unwrap_or(false),
            "secret": row.get("type").and_then(Value::as_str) == Some("secret"),
        }));
    }
    Ok(ImportResult {
        environments: vec![json!({ "name": name, "variables": variables })],
        ..Default::default()
    })
}

fn import_openapi(root: &Value, warnings: &mut Vec<String>) -> Result<ImportResult, String> {
    if root.get("openapi").is_none() && root.get("swagger").is_none() {
        return Err("不是 OpenAPI / Swagger 文档（缺少 openapi 或 swagger 字段）".into());
    }
    let info = root.get("info");
    let title = info.and_then(|info| info.get("title")).and_then(Value::as_str).unwrap_or("导入的集合");
    let servers = root.get("servers").and_then(Value::as_array);
    let base_url = servers.and_then(|list| list.first()).and_then(|server| server.get("url")).and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            let host = root.get("host").and_then(Value::as_str)?;
            let scheme = root.get("schemes").and_then(Value::as_array).and_then(|list| list.first()).and_then(Value::as_str).unwrap_or("https");
            Some(format!("{scheme}://{host}{}", s(root, "basePath")))
        })
        .unwrap_or_default();
    let schemes = root.get("components").and_then(|c| c.get("securitySchemes")).and_then(Value::as_object);
    let root_security = root.get("security");
    let mut items = Vec::new();
    if let Some(paths) = root.get("paths").and_then(Value::as_object) {
        for (path, raw_item) in paths {
            let Some(path_item) = raw_item.as_object() else { continue; };
            let path_params: Vec<Value> = path_item.get("parameters").and_then(Value::as_array).cloned().unwrap_or_default();
            for (method, operation) in path_item {
                let lower = method.to_ascii_lowercase();
                if !["get", "put", "post", "delete", "options", "head", "patch", "trace"].contains(&lower.as_str()) {
                    continue;
                }
                let name = operation.get("summary").and_then(Value::as_str)
                    .or_else(|| operation.get("operationId").and_then(Value::as_str))
                    .unwrap_or(path);
                let url = format!("{}{}", base_url.trim_end_matches('/'), path);
                let mut req = request_row(name, &lower, &url);
                let mut headers = Vec::new();
                let mut query = Vec::new();
                for parameter in path_params.iter().chain(operation.get("parameters").and_then(Value::as_array).into_iter().flatten()) {
                    let pname = parameter.get("name").and_then(Value::as_str).unwrap_or("");
                    if pname.is_empty() {
                        continue;
                    }
                    let example = parameter.get("example").cloned().or_else(|| {
                        parameter.get("schema").and_then(|schema| schema.get("example")).cloned()
                    }).map(|value| match value {
                        Value::String(text) => text,
                        other => other.to_string(),
                    }).unwrap_or_default();
                    match parameter.get("in").and_then(Value::as_str).unwrap_or("") {
                        "header" => headers.push(kv_row(pname, &example, true)),
                        "query" => query.push(kv_row(pname, &example, true)),
                        _ => {}
                    }
                }
                req["headers"] = json!(headers);
                req["query"] = json!(query);
                let (auth, explicit) = crate::openapi_security::security_to_auth(
                    operation.get("security").or(root_security),
                    schemes,
                    warnings,
                    &format!("{method} {path}"),
                );
                if explicit || operation.get("security").is_some() || root_security.is_some() {
                    req["auth"] = auth;
                }
                let mut op_doc = operation.clone();
                if let Some(m) = op_doc.as_object_mut() { m.remove("requestBody"); }
                req["openapiOperation"] = op_doc;
                req["openapiResponses"] = operation.get("responses").cloned().unwrap_or_else(|| json!({ "200": { "description": "OK" } }));
                if operation.get("operationId").is_some() || operation.get("summary").is_some() || operation.get("description").is_some() {
                    let mut doc_obj = Map::new();
                    if let Some(v) = operation.get("summary") { doc_obj.insert("summary".into(), v.clone()); }
                    if let Some(v) = operation.get("description") { doc_obj.insert("description".into(), v.clone()); }
                    req["doc"] = Value::Object(doc_obj);
                }
                if let Some(body) = operation.get("requestBody").and_then(Value::as_object)
                    && let Some(content) = body.get("content").and_then(Value::as_object)
                    && let Some((mime, media)) = content.iter().next()
                {
                    let media = media.as_object();
                    let example = media.and_then(|m| m.get("example")).cloned()
                        .or_else(|| media.and_then(|m| m.get("examples")).and_then(Value::as_object)
                            .and_then(|examples| examples.values().next()).and_then(|entry| entry.get("value")).cloned());
                    let schema = media.and_then(|m| m.get("schema")).cloned().unwrap_or(Value::Null);
                    if mime.contains("x-www-form-urlencoded") || mime.contains("multipart/form-data") {
                        let kind = if mime.contains("multipart") { "formData" } else { "formUrlEncoded" };
                        let props = schema.get("properties").and_then(Value::as_object);
                        let rows: Vec<Value> = props.map(|map| map.iter().map(|(key, prop)| {
                            let example = prop.get("example").map(|v| match v {
                                Value::String(text) => text.clone(),
                                other => other.to_string(),
                            }).unwrap_or_default();
                            kv_row(key, &example, true)
                        }).collect()).unwrap_or_default();
                        req["body"] = json!({ "type": kind, "items": rows });
                    } else {
                        let text = match example {
                            Some(Value::String(text)) => text,
                            Some(other) => serde_json::to_string_pretty(&other).unwrap_or_default(),
                            None => String::new(),
                        };
                        let kind = if mime.contains("json") { "json" } else { "raw" };
                        req["body"] = json!({ "type": kind, "content": text });
                    }
                } else if root.get("swagger").is_some() {
                    // Swagger 2.0 body/formData parameters.
                    for parameter in operation.get("parameters").and_then(Value::as_array).into_iter().flatten() {
                        match parameter.get("in").and_then(Value::as_str).unwrap_or("") {
                            "body" => {
                                let example = parameter.get("schema").and_then(|schema| schema.get("example")).cloned();
                                let text = example.map(|v| serde_json::to_string_pretty(&v).unwrap_or_default()).unwrap_or_default();
                                req["body"] = json!({ "type": "json", "content": text });
                            }
                            "formData" => {
                                let rows = req["body"]["items"].as_array().cloned().unwrap_or_default();
                                let mut rows = rows;
                                rows.push(kv_row(
                                    parameter.get("name").and_then(Value::as_str).unwrap_or(""),
                                    parameter.get("x-example").and_then(Value::as_str).unwrap_or(""),
                                    true,
                                ));
                                req["body"] = json!({ "type": "formUrlEncoded", "items": rows });
                            }
                            _ => {}
                        }
                    }
                }
                let tags = operation.get("tags").and_then(Value::as_array);
                if let Some(tag) = tags.and_then(|list| list.first()).and_then(Value::as_str) {
                    req["folder"] = json!(tag);
                }
                items.push(req);
            }
        }
    }
    if items.is_empty() {
        return Err("未识别到 OpenAPI 请求条目".into());
    }
    let mut models = Vec::new();
    let schemas = root.get("components").and_then(|c| c.get("schemas")).and_then(Value::as_object)
        .or_else(|| root.get("definitions").and_then(Value::as_object));
    if let Some(schemas) = schemas {
        for (name, schema) in schemas {
            let description = schema.get("description").and_then(Value::as_str).unwrap_or("");
            models.push(json!({
                "id": uid("model"),
                "name": name,
                "description": description,
                "schemaText": serde_json::to_string_pretty(schema).unwrap_or_else(|_| "{}".into()),
            }));
        }
    }
    warnings.push(format!("OpenAPI 文档导入：{} 个接口，{} 个数据模型", items.len(), models.len()));
    Ok(ImportResult {
        collections: vec![{
            let mut col = json!({ "name": title, "items": items });
            if let Some(sec) = root_security { col["openapiSecurity"] = sec.clone(); }
            col
        }],
        models,
        ..Default::default()
    })
}

fn import_har(root: &Value, warnings: &mut Vec<String>) -> Result<ImportResult, String> {
    let entries = root.get("log").and_then(|log| log.get("entries")).and_then(Value::as_array)
        .ok_or_else(|| "HAR 文件缺少 log.entries 数组".to_string())?;
    let mut items = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let request = entry.get("request").cloned().unwrap_or(Value::Null);
        let url = s(&request, "url");
        if url.trim().is_empty() {
            continue;
        }
        let (base, query) = parse_query_from_url(url);
        let method = s(&request, "method");
        let path_name = base.split('/').rfind(|part| !part.is_empty()).unwrap_or("请求");
        let mut req = request_row(&format!("{}_{}", method.to_ascii_uppercase(), path_name), method, &base);
        if index == 0 {
            // keep the first entry name stable for tests
        }
        req["query"] = json!(query);
        req["headers"] = json!(request.get("headers").and_then(Value::as_array).map(|rows| rows.iter().filter_map(|row| {
            let key = row.get("name").and_then(Value::as_str)?;
            if key.starts_with(':') {
                return None;
            }
            Some(kv_row(key, row.get("value").and_then(Value::as_str).unwrap_or(""), true))
        }).collect::<Vec<_>>()).unwrap_or_default());
        if let Some(post) = request.get("postData").and_then(Value::as_object) {
            if let Some(params) = post.get("params").and_then(Value::as_array) {
                req["body"] = json!({
                    "type": if post.get("mimeType").and_then(Value::as_str).unwrap_or("").contains("multipart") { "formData" } else { "formUrlEncoded" },
                    "items": params.iter().map(|row| kv_row(
                        row.get("name").and_then(Value::as_str).unwrap_or(""),
                        row.get("value").and_then(Value::as_str).unwrap_or(""),
                        true,
                    )).collect::<Vec<_>>(),
                });
            } else if let Some(text) = post.get("text").and_then(Value::as_str) {
                let mime = post.get("mimeType").and_then(Value::as_str).unwrap_or("");
                req["body"] = json!({ "type": if mime.contains("json") { "json" } else { "raw" }, "content": text });
            }
        }
        items.push(req);
    }
    if items.is_empty() {
        return Err("HAR 文件没有可导入的请求".into());
    }
    warnings.push(format!("HAR 导入 {} 条记录；Cookie / 鉴权值仅按原文导入，请核对敏感信息。", items.len()));
    Ok(ImportResult {
        collections: vec![json!({ "name": "HAR 导入", "items": items })],
        ..Default::default()
    })
}

fn import_insomnia(root: &Value, warnings: &mut Vec<String>) -> Result<ImportResult, String> {
    let mut collections = Vec::new();
    let mut environments = Vec::new();
    let resources = root.get("resources").and_then(Value::as_array).cloned().unwrap_or_default();
    // v5: one "collection.insomnia.rest/5.0" resource per collection.
    let v5: Vec<&Value> = resources.iter().filter(|r| s(r, "_type").starts_with("collection.insomnia.rest/5")).collect();
    if !v5.is_empty() {
        fn v5_folder(node: &Value, prefix: &str, items: &mut Vec<Value>) {
            for child in arr(node, "children") {
                let name = s(child, "name");
                let next = if prefix.is_empty() { name.to_string() } else { format!("{prefix}/{name}") };
                if s(child, "_type") == "request" {
                    let (base, query) = parse_query_from_url(s(child, "url"));
                    let mut req = request_row(name, s(child, "method"), &base);
                    req["query"] = json!(query);
                    req["folder"] = json!(prefix);
                    req["headers"] = json!(arr(child, "headers").iter().map(|row| {
                        kv_row(s(row, "name"), s(row, "value"), !row.get("disabled").and_then(Value::as_bool).unwrap_or(false))
                    }).collect::<Vec<_>>());
                    if let Some(body) = child.get("body").and_then(Value::as_object)
                        && let Some(text) = body.get("text").and_then(Value::as_str)
                    {
                        let mime = body.get("mimeType").and_then(Value::as_str).unwrap_or("");
                        req["body"] = json!({ "type": if mime.contains("json") { "json" } else { "raw" }, "content": text });
                    }
                    items.push(req);
                } else {
                    v5_folder(child, &next, items);
                }
            }
        }
        for collection in &v5 {
            let mut items = Vec::new();
            v5_folder(collection, "", &mut items);
            collections.push(json!({ "name": s(collection, "name"), "items": items }));
            if let Some(envs) = collection.get("environments").and_then(Value::as_object) {
                for (name, env) in envs {
                    let data = env.get("data").or_else(|| env.get("environment")).and_then(Value::as_object);
                    if let Some(data) = data {
                        let variables: Vec<Value> = data.iter().map(|(key, value)| {
                            let text = match value {
                                Value::String(text) => text.clone(),
                                other => other.to_string(),
                            };
                            json!({ "id": uid("var"), "key": key, "value": text, "enabled": true, "secret": false })
                        }).collect();
                        environments.push(json!({ "name": name, "variables": variables }));
                    }
                }
            }
        }
        warnings.push("Insomnia v5 YAML/JSON 导入：环境变量可能位于 base 环境。".into());
        return Ok(ImportResult { collections, environments, ..Default::default() });
    }
    // v4 flat resources.
    let mut groups = BTreeMap::new();
    let mut items = Vec::new();
    for resource in &resources {
        match s(resource, "_type") {
            "request_group" => {
                groups.insert(s(resource, "_id").to_string(), s(resource, "name").to_string());
            }
            "request" => {
                let parent = s(resource, "parentId");
                let folder = groups.get(parent).cloned().unwrap_or_default();
                let (base, query) = parse_query_from_url(s(resource, "url"));
                let mut req = request_row(s(resource, "name"), s(resource, "method"), &base);
                req["query"] = json!(query);
                req["folder"] = json!(folder);
                req["headers"] = json!(arr(resource, "headers").iter().map(|row| {
                    kv_row(s(row, "name"), s(row, "value"), !row.get("disabled").and_then(Value::as_bool).unwrap_or(false))
                }).collect::<Vec<_>>());
                if let Some(body) = resource.get("body").and_then(Value::as_object) {
                    let mime = body.get("mimeType").and_then(Value::as_str).unwrap_or("");
                    if let Some(params) = body.get("params").and_then(Value::as_array) {
                        req["body"] = json!({
                            "type": if mime.contains("multipart") { "formData" } else { "formUrlEncoded" },
                            "items": params.iter().map(|row| kv_row(
                                row.get("name").and_then(Value::as_str).unwrap_or(""),
                                row.get("value").and_then(Value::as_str).unwrap_or(""),
                                true,
                            )).collect::<Vec<_>>(),
                        });
                    } else if let Some(text) = body.get("text").and_then(Value::as_str) {
                        req["body"] = json!({ "type": if mime.contains("json") { "json" } else { "raw" }, "content": text });
                    }
                }
                items.push(req);
            }
            "environment" => {
                let data = resource.get("data").and_then(Value::as_object);
                if let Some(data) = data {
                    let variables: Vec<Value> = data.iter().map(|(key, value)| {
                        json!({ "id": uid("var"), "key": key, "value": value.as_str().unwrap_or(""), "enabled": true, "secret": false })
                    }).collect();
                    environments.push(json!({ "name": s(resource, "name"), "variables": variables }));
                }
            }
            _ => {}
        }
    }
    if items.is_empty() {
        return Err("Insomnia 导出中没有请求".into());
    }
    let name = resources.iter().find(|r| s(r, "_type") == "workspace").map(|w| s(w, "name")).unwrap_or("Insomnia 导入");
    collections.push(json!({ "name": name, "items": items }));
    Ok(ImportResult { collections, environments, ..Default::default() })
}

fn import_curl_commands(text: &str, warnings: &mut Vec<String>) -> Result<Vec<Value>, String> {
    let mut items = Vec::new();
    // Split on blank lines or on lines starting with `curl` at column 0.
    let mut blocks: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        let is_start = line.trim_start().starts_with("curl ") || line.trim_start() == "curl";
        if is_start && !current.trim().is_empty() {
            blocks.push(std::mem::take(&mut current));
        }
        current.push_str(line);
        current.push('\n');
        if line.trim().is_empty() && !current.trim().is_empty() {
            blocks.push(std::mem::take(&mut current));
        }
    }
    if !current.trim().is_empty() {
        blocks.push(current);
    }
    for block in blocks {
        let trimmed = block.trim();
        if trimmed.is_empty() {
            continue;
        }
        let request = crate::engine::parse_curl(trimmed)?;
        // parse_curl returns a draft-like object; keep it, assign ids.
        let mut request = request;
        if request.get("id").and_then(Value::as_str).map(|id| id.is_empty()).unwrap_or(true) {
            request["id"] = json!(uid("req"));
        }
        if request.get("name").and_then(Value::as_str).unwrap_or("").is_empty() {
            request["name"] = json!("cURL 导入");
        }
        items.push(request);
    }
    if items.is_empty() {
        return Err("未找到 cURL 命令".into());
    }
    if items.len() > 1 {
        warnings.push(format!("已解析 {} 条 cURL 命令", items.len()));
    }
    Ok(items)
}

fn import_http_file(text: &str, warnings: &mut Vec<String>) -> Result<Vec<Value>, String> {
    let mut variables: Vec<(String, String)> = Vec::new();
    let mut items = Vec::new();
    for section in text.split("###") {
        let lines: Vec<&str> = section.lines().collect();
        let mut index = 0usize;
        let mut name = String::new();
        // First non-empty line after a `###` separator is the section title;
        // if the buffer has no separator heading, it is the request line.
        while index < lines.len() {
            let trimmed = lines[index].trim();
            if trimmed.is_empty() {
                index += 1;
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix('@') {
                if let Some((key, value)) = rest.split_once('=') {
                    variables.push((key.trim().to_string(), value.trim().to_string()));
                }
                index += 1;
                continue;
            }
            if trimmed.starts_with('#') {
                let title = trimmed.trim_start_matches('#').trim();
                if !title.is_empty() && name.is_empty() {
                    name = title.to_string();
                }
                index += 1;
                continue;
            }
            if name.is_empty() && !looks_like_http_request_line(trimmed) {
                name = trimmed.to_string();
                index += 1;
                continue;
            }
            break;
        }
        let Some(line) = lines.get(index) else { continue; };
        let (method, url) = parse_request_line(line.trim())?;
        let (base, query) = parse_query_from_url(&url);
        let mut req = request_row(&name, &method, &base);
        index += 1;
        let mut headers = Vec::new();
        while index < lines.len() {
            let line = lines[index].trim();
            if line.is_empty() {
                index += 1;
                break;
            }
            if line.starts_with('#') {
                index += 1;
                continue;
            }
            if let Some((key, value)) = line.split_once(':') {
                headers.push(kv_row(key.trim(), value.trim(), true));
                index += 1;
            } else {
                break;
            }
        }
        let body = lines[index..].join("\n");
        let body = body.trim();
        if !body.is_empty() {
            if body.starts_with('{') || body.starts_with('[') {
                req["body"] = json!({ "type": "json", "content": body });
            } else {
                req["body"] = json!({ "type": "raw", "content": body });
            }
        }
        req["query"] = json!(query);
        req["headers"] = json!(headers);
        items.push(req);
    }
    if items.is_empty() {
        return Err(".http 文件中未找到请求".into());
    }
    if !variables.is_empty() {
        warnings.push(format!(".http 文件包含 {} 个 @变量，请手动添加为环境变量", variables.len()));
    }
    Ok(items)
}

fn looks_like_http_request_line(line: &str) -> bool {
    let target = line.split_whitespace().nth(1).unwrap_or("");
    let first = line.split_whitespace().next().unwrap_or("");
    target.contains("://") || first.contains("://") || target.starts_with('/')
}

fn parse_request_line(line: &str) -> Result<(String, String), String> {
    let mut parts = line.split_whitespace();
    let Some(first) = parts.next() else { return Err("空请求行".into()); };
    let upper = first.to_ascii_uppercase();
    if ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE", "CONNECT"].contains(&upper.as_str()) {
        let url = parts.next().ok_or_else(|| format!("请求行缺少 URL: {line}"))?;
        Ok((upper, url.to_string()))
    } else {
        Ok(("GET".into(), first.to_string()))
    }
}

fn import_bruno(text: &str, warnings: &mut Vec<String>) -> Result<Vec<Value>, String> {
    // Parse the first request block (single .bru file).
    let mut name = String::new();
    let mut method = String::from("GET");
    let mut url = String::new();
    let mut headers = Vec::new();
    let mut body = Value::Null;
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if let Some(block) = trimmed.strip_suffix('{').map(str::trim) {
            let kind = block.to_ascii_lowercase();
            let mut inner: Vec<String> = Vec::new();
            for next in lines.by_ref() {
                if next.trim() == "}" {
                    break;
                }
                inner.push(next.to_string());
            }
            match kind.as_str() {
                "meta" => {
                    for entry in &inner {
                        if let Some((key, value)) = entry.split_once(':')
                            && key.trim() == "name"
                        {
                            name = value.trim().to_string();
                        }
                    }
                }
                "get" | "post" | "put" | "patch" | "delete" | "head" | "options" | "trace" => {
                    method = kind.to_ascii_uppercase();
                    for entry in &inner {
                        if let Some((key, value)) = entry.split_once(':')
                            && key.trim() == "url"
                        {
                            url = value.trim().to_string();
                        }
                    }
                }
                "headers" => {
                    for entry in &inner {
                        if let Some((key, value)) = entry.split_once(':') {
                            let key = key.trim();
                            let value = value.trim();
                            let enabled = !key.starts_with('~');
                            headers.push(kv_row(key.trim_start_matches('~'), value, enabled));
                        }
                    }
                }
                "body:json" | "body" | "body:text" => {
                    let content = inner.iter().map(|line| line.strip_prefix("  ").unwrap_or(line)).collect::<Vec<_>>().join("\n");
                    let kind = if kind.contains("json") || serde_json::from_str::<Value>(&content).is_ok() { "json" } else { "raw" };
                    body = json!({ "type": kind, "content": content.trim() });
                }
                _ => {}
            }
        }
    }
    if url.trim().is_empty() {
        return Err("Bruno .bru 中未找到请求 URL".into());
    }
    let (base, query) = parse_query_from_url(&url);
    let mut req = request_row(&name, &method, &base);
    req["query"] = json!(query);
    req["headers"] = json!(headers);
    if !body.is_null() {
        req["body"] = body;
    }
    warnings.push("Bruno .bru 导入：脚本（script:pre-request / tests）未自动转换，请核对。".into());
    Ok(vec![req])
}

fn import_httpie(text: &str, warnings: &mut Vec<String>) -> Result<Vec<Value>, String> {
    let mut items = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("curl") {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(first) = parts.next() else { continue; };
        if !first.eq_ignore_ascii_case("http") && !first.eq_ignore_ascii_case("https") {
            continue;
        }
        let scheme = first.to_ascii_lowercase();
        let mut rest: Vec<&str> = parts.collect();
        let mut method = String::from("GET");
        if let Some(candidate) = rest.first()
            && ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"].contains(&candidate.to_ascii_uppercase().as_str())
        {
            method = candidate.to_ascii_uppercase();
            rest.remove(0);
        }
        let Some(host) = rest.first().map(|s| s.to_string()) else { continue; };
        rest.remove(0);
        let url = if host.contains("://") { host } else { format!("{scheme}://{host}") };
        let mut headers = Vec::new();
        let mut fields = Vec::new();
        let mut json_fields = serde_json::Map::new();
        for token in rest {
            if let Some((key, value)) = token.split_once(":=") {
                // HTTPie `field:=json-value` sends raw JSON, not a string header.
                let parsed = serde_json::from_str::<Value>(value)
                    .unwrap_or_else(|_| Value::String(value.to_string()));
                json_fields.insert(key.to_string(), parsed);
            } else if let Some((key, value)) = token.split_once(':') {
                headers.push(kv_row(key, value, true));
            } else if let Some((key, value)) = token.split_once('=') {
                fields.push(kv_row(key, value, true));
            }
        }
        let mut req = request_row("HTTPie 导入", &method, &url);
        req["headers"] = json!(headers);
        if !json_fields.is_empty() {
            req["body"] = json!({ "type": "json", "content": Value::Object(json_fields).to_string() });
        } else if !fields.is_empty() {
            req["body"] = json!({ "type": "formUrlEncoded", "items": fields });
        }
        items.push(req);
    }
    if items.is_empty() {
        return Err("未找到 HTTPie 命令".into());
    }
    warnings.push("HTTPie 导入：仅解析请求方法 / URL / Header / 表单字段，脚本未转换。".into());
    Ok(items)
}

fn import_hurl(text: &str, warnings: &mut Vec<String>) -> Result<Vec<Value>, String> {
    let mut lines = text.lines().peekable();
    let mut items = Vec::new();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
            continue;
        }
        let Ok((method, url)) = parse_request_line(trimmed) else { continue; };
        let mut headers = Vec::new();
        while let Some(next) = lines.peek() {
            let t = next.trim();
            if t.is_empty() || t.starts_with('[') {
                break;
            }
            let next = lines.next().unwrap_or("");
            let t = next.trim();
            if t.starts_with("HTTP") {
                // HTTP response status line ends the request header block.
                break;
            }
            if let Some((key, value)) = t.split_once(':') {
                headers.push(kv_row(key.trim(), value.trim(), true));
            }
        }
        let mut req = request_row("Hurl 导入", &method, &url);
        req["headers"] = json!(headers);
        items.push(req);
    }
    if items.is_empty() {
        return Err("未找到 Hurl 请求".into());
    }
    warnings.push("Hurl 导入：仅解析请求行与 Header，[Asserts] / [Captures] 未转换，请核对。".into());
    Ok(items)
}

fn import_test_assets(root: &Value) -> Result<ImportResult, String> {
    if s(root, "schema") != "reqora.test.v1" {
        return Err("不是 reqora.test.v1 测试资产文件".into());
    }
    let mut environments = Vec::new();
    if let Some(variable_names) = root.get("variableNames").and_then(Value::as_array) {
        let variables: Vec<Value> = variable_names.iter().filter_map(Value::as_str).map(|key| {
            json!({ "id": uid("var"), "key": key, "value": "", "enabled": true, "secret": false })
        }).collect();
        if !variables.is_empty() {
            environments.push(json!({ "name": "测试资产变量", "variables": variables }));
        }
    }
    Ok(ImportResult {
        environments,
        warnings: vec!["测试资产导入只恢复变量名清单；用例 / 场景 / Mock 规则请在对应页面手动维护。".into()],
        ..Default::default()
    })
}

pub fn parse_import(content: &str, format: &str) -> Result<ImportResult, String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err("导入内容不能为空".into());
    }
    if trimmed.len() > 20 * 1024 * 1024 {
        return Err("导入内容超过 20MB，请拆分后再试".into());
    }
    let format = if format == "unknown" { "curl" } else { format };
    let mut warnings = Vec::new();
    match format {
        "postman" | "postman-env" | "openapi" | "har" | "insomnia" => {
            if format == "postman" && trimmed.starts_with("curl") {
                let items = import_curl_commands(trimmed, &mut warnings)?;
                return Ok(ImportResult { collections: vec![json!({ "name": "cURL 导入", "items": items })], warnings, ..Default::default() });
            }
            let root: Value = if trimmed.starts_with('{') || trimmed.starts_with('[') {
                serde_json::from_str(trimmed).map_err(|error| format!("JSON 解析失败: {error}"))?
            } else {
                parse_yaml(trimmed).map_err(|error| format!("YAML 解析失败: {error}"))?
            };
            match format {
                "postman" => {
                    if root.get("item").is_none() && root.get("info").is_some() && root.get("values").is_none() {
                        return Err("Postman 集合缺少 item 数组".into());
                    }
                    if root.get("values").is_some() && root.get("item").is_none() && root.get("info").is_none() {
                        return import_postman_environment(&root);
                    }
                    let collections = import_postman_collection(&root, &mut warnings)?;
                    Ok(ImportResult { collections, warnings, ..Default::default() })
                }
                "postman-env" => import_postman_environment(&root),
                "openapi" => {
                    if root.get("openapi").is_none() && root.get("swagger").is_none() {
                        // Fall back to engine's Postman/OpenAPI reader.
                        let (name, items) = crate::engine::parse_postman_or_openapi_root(&root)?;
                        Ok(ImportResult { collections: vec![json!({ "name": name, "items": items })], warnings, ..Default::default() })
                    } else {
                        import_openapi(&root, &mut warnings)
                    }
                }
                "har" => import_har(&root, &mut warnings),
                "insomnia" => import_insomnia(&root, &mut warnings),
                other => Err(format!("不支持的导入格式: {other}")),
            }
        }
        "test-assets" => {
            let root = if trimmed.starts_with('{') { serde_json::from_str(trimmed).map_err(|e| format!("JSON 解析失败: {e}"))? } else { parse_yaml(trimmed)? };
            import_test_assets(&root)
        }
        "bruno" => {
            let items = import_bruno(trimmed, &mut warnings)?;
            Ok(ImportResult { collections: vec![json!({ "name": "Bruno 导入", "items": items })], warnings, ..Default::default() })
        }
        "http" => {
            let items = import_http_file(trimmed, &mut warnings)?;
            Ok(ImportResult { collections: vec![json!({ "name": ".http 导入", "items": items })], warnings, ..Default::default() })
        }
        "hurl" => {
            let items = import_hurl(trimmed, &mut warnings)?;
            Ok(ImportResult { collections: vec![json!({ "name": "Hurl 导入", "items": items })], warnings, ..Default::default() })
        }
        "httpie" => {
            let items = import_httpie(trimmed, &mut warnings)?;
            Ok(ImportResult { collections: vec![json!({ "name": "HTTPie 导入", "items": items })], warnings, ..Default::default() })
        }
        "curl" | "unknown" => {
            let items = import_curl_commands(trimmed, &mut warnings)?;
            Ok(ImportResult { collections: vec![json!({ "name": "cURL 导入", "items": items })], warnings, ..Default::default() })
        }
        other => Err(format!("不支持的导入格式: {other}")),
    }
}

pub fn preview_import(content: &str) -> ImportPreview {
    let detected = detect_format(content);
    let format = if detected == "unknown" { "curl" } else { detected };
    let trimmed = content.trim();
    let input_error = if trimmed.len() > 20 * 1024 * 1024 {
        Some("导入内容超过 20MB，请拆分后再试".to_string())
    } else if trimmed.starts_with("PK\u{3}") || trimmed.starts_with("PK\u{4}") {
        Some("ZIP 压缩包请使用「选择文件」按钮导入（粘贴预览仅支持文本格式）".to_string())
    } else if trimmed.is_empty() {
        Some("导入内容不能为空".to_string())
    } else {
        None
    };
    let mut preview = ImportPreview { format: format.to_string(), error: input_error, ..Default::default() };
    if preview.error.is_some() {
        return preview;
    }
    match parse_import(trimmed, format) {
        Ok(result) => {
            preview.collection_names = result.collections.iter().map(|collection| s(collection, "name").to_string()).collect();
            preview.request_count = result.collections.iter().map(|collection| arr(collection, "items").len()).sum();
            preview.environment_names = result.environments.iter().map(|env| s(env, "name").to_string()).collect();
            preview.model_names = result.models.iter().map(|model| s(model, "name").to_string()).collect();
            let mut seen = HashSet::new();
            for env in &result.environments {
                for row in arr(env, "variables") {
                    let key = s(row, "key").trim();
                    if !key.is_empty() && seen.insert(key.to_string()) {
                        preview.variable_names.push(key.to_string());
                    }
                }
            }
            preview.warnings = result.warnings;
        }
        Err(error) => preview.error = Some(error),
    }
    preview
}

// -------------------------------------------------------- 导入落位合并 ----

pub const KEEP_FOLDER: &str = "__keep__";
pub const ROOT_FOLDER: &str = "__root__";
pub const NEW_FOLDER: &str = "__new__";
pub const NEW_COLLECTION: &str = "__new_collection__";

#[derive(Clone, Debug, Default)]
pub struct ImportTarget {
    pub collection_id: Option<String>,
    pub new_collection_name: Option<String>,
    /// keep / root / prefix
    pub folder_mode: String,
    pub folder: String,
    pub preserve_source_folders: bool,
}

impl ImportTarget {
    pub fn new() -> Self {
        Self { preserve_source_folders: true, folder_mode: "keep".into(), ..Default::default() }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub format: String,
    pub added_requests: usize,
    pub overwritten_requests: usize,
    pub duplicate_incoming: usize,
    pub added_environments: usize,
    pub merged_environments: usize,
    pub added_models: usize,
    pub merged_models: usize,
    pub warnings: Vec<String>,
}

pub fn normalize_folder_path(input: &str) -> String {
    input.split('/')
        .map(|segment| segment.trim())
        .filter(|segment| !segment.is_empty() && *segment != "." && *segment != "..")
        .collect::<Vec<_>>()
        .join("/")
}

pub fn canonical_request_url(raw: &str) -> String {
    let mut url = raw.trim().to_string();
    if url.is_empty() {
        return url;
    }
    // 1) Cut query / fragment outside {{...}} templates.
    let chars: Vec<char> = url.chars().collect();
    let mut depth = 0i32;
    let mut cut = chars.len();
    for (index, ch) in chars.iter().enumerate() {
        match ch {
            '{' => depth += 1,
            '}' => depth = (depth - 1).max(0),
            '?' | '#' if depth == 0 => {
                cut = index;
                break;
            }
            _ => {}
        }
    }
    url = chars[..cut].iter().collect();
    // 2) Lowercase scheme + host unless templated.
    if let Some(scheme_end) = url.find("://") {
        let rest = &url[scheme_end + 3..];
        let authority_end = rest.find('/').unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        if !authority.contains('{') {
            let scheme = url[..scheme_end].to_ascii_lowercase();
            let (userinfo, host) = match authority.rfind('@') {
                Some(at) => (&authority[..=at], authority[at + 1..].to_ascii_lowercase()),
                None => ("", authority.to_ascii_lowercase()),
            };
            url = format!("{scheme}://{userinfo}{host}{}", &rest[authority_end..]);
        }
    }
    // 3) Normalize :id and {id} path variables, masking {{templates}}.
    let Some(scheme_pos) = url.find("://") else { return url; };
    let Some(path_rel) = url[scheme_pos + 3..].find('/') else { return url; };
    let path_start = scheme_pos + 3 + path_rel;
    let path = &url[path_start..];
    let mut masked: Vec<char> = path.chars().collect();
    // Mask {{...}}
    let mut index = 0;
    while index + 1 < masked.len() {
        if masked[index] == '{' && masked[index + 1] == '{'
            && let Some(close) = (index + 2..masked.len().saturating_sub(1)).find(|&i| masked[i] == '}' && masked[i + 1] == '}')
        {
            for cell in &mut masked[index..=close + 1] {
                *cell = '\0';
            }
            index = close + 2;
            continue;
        }
        index += 1;
    }
    let masked_path: String = masked.into_iter().collect();
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let bytes: Vec<char> = path.chars().collect();
    let mchars: Vec<char> = masked_path.chars().collect();
    let is_var_start = |ch: char| ch.is_ascii_alphabetic() || matches!(ch, '_' | '$');
    let is_var_char = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '$' | '-');
    let mut i = 0;
    while i < mchars.len() {
        if mchars[i] == ':' && i + 1 < mchars.len() && is_var_start(mchars[i + 1]) {
            let mut end = i + 2;
            while end < mchars.len() && is_var_char(mchars[end]) {
                end += 1;
            }
            let name: String = bytes[i + 1..end].iter().collect();
            edits.push((i, end, format!("{{{name}}}")));
            i = end;
        } else if mchars[i] == '{' && i + 1 < mchars.len() && is_var_start(mchars[i + 1]) {
            let mut end = i + 2;
            while end < mchars.len() && is_var_char(mchars[end]) {
                end += 1;
            }
            if end < mchars.len() && mchars[end] == '}' {
                let name: String = bytes[i + 1..end].iter().collect();
                edits.push((i, end + 1, format!("{{{name}}}")));
                i = end + 1;
                continue;
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    if edits.is_empty() {
        return url;
    }
    let mut result = String::new();
    // Path edits are char indices into `path`; rebuild by chars.
    let mut out_path = String::new();
    let mut pos = 0usize;
    for (from, to, text) in edits {
        for ch in &bytes[pos..from] {
            out_path.push(*ch);
        }
        out_path.push_str(&text);
        pos = to;
    }
    for ch in &bytes[pos..] {
        out_path.push(*ch);
    }
    result.push_str(&url[..path_start]);
    result.push_str(&out_path);
    result
}

fn request_identity_key(request: &Value) -> Option<String> {
    let url = canonical_request_url(s(request, "url"));
    if url.is_empty() {
        return None;
    }
    let method = {
        let m = s(request, "method").trim();
        if m.is_empty() { "GET".to_string() } else { m.to_ascii_uppercase() }
    };
    let protocol = {
        let p = s(request, "protocol").trim();
        if p.is_empty() { "http".to_string() } else { p.to_ascii_lowercase() }
    };
    Some(format!("{}\u{0}{}\u{0}{}\u{0}{}", normalize_folder_path(s(request, "folder")), protocol, method, url))
}

fn resolve_import_folder(target: &ImportTarget, source_folder: &str) -> String {
    let source = normalize_folder_path(source_folder);
    match target.folder_mode.as_str() {
        "root" => String::new(),
        "prefix" => {
            let prefix = normalize_folder_path(&target.folder);
            let child = if target.preserve_source_folders { source } else { String::new() };
            [prefix, child].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("/")
        }
        _ => source,
    }
}

fn merge_rows_keep_ids(existing: &[Value], incoming: &[Value]) -> Vec<Value> {
    let mut used = HashSet::new();
    let mut out = Vec::new();
    for (index, row) in incoming.iter().enumerate() {
        let mut row = row.clone();
        let key = s(&row, "key");
        if key.is_empty() {
            out.push(row);
            continue;
        }
        let mut matched: Option<usize> = None;
        if let Some(old) = existing.get(index)
            && s(old, "key") == key
            && !used.contains(&index)
        {
            matched = Some(index);
        }
        if matched.is_none() {
            matched = existing.iter().enumerate()
                .find(|(at, old)| !used.contains(at) && s(old, "key") == key)
                .map(|(at, _)| at);
        }
        if let Some(at) = matched {
            used.insert(at);
            if let Some(old_id) = existing[at].get("id").and_then(Value::as_str) {
                row["id"] = json!(old_id);
            }
        }
        out.push(row);
    }
    out
}

fn merge_imported_request(existing: &Value, incoming: &Value) -> Value {
    let mut merged = incoming.clone();
    merged["id"] = existing.get("id").cloned().unwrap_or_else(|| json!(uid("req")));
    merged["headers"] = json!(merge_rows_keep_ids(arr(existing, "headers"), arr(incoming, "headers")));
    merged["query"] = json!(merge_rows_keep_ids(arr(existing, "query"), arr(incoming, "query")));
    for key in ["preScript", "postScript", "assertions", "pathVariables", "stream", "doc", "responses", "variables"] {
        if let Some(value) = existing.get(key) {
            merged[key] = value.clone();
        }
    }
    merged
}

fn apply_target_to_collections(existing: &[Value], incoming: &[Value], target: &ImportTarget, summary: &mut ImportSummary) -> Vec<Value> {
    let destination = target.collection_id.as_deref()
        .and_then(|id| existing.iter().find(|collection| s(collection, "id") == id));
    if let Some(destination) = destination {
        let mut imported: Vec<Value> = Vec::new();
        for collection in incoming {
            for item in arr(collection, "items") {
                let mut item = item.clone();
                let folder = resolve_import_folder(target, s(&item, "folder"));
                item["folder"] = json!(folder);
                imported.push(item);
            }
        }
        if imported.is_empty() {
            return existing.to_vec();
        }
        let mut items = arr(destination, "items").to_vec();
        let mut seen: HashSet<String> = HashSet::new();
        for item in &imported {
            if let Some(key) = request_identity_key(item)
                && !seen.insert(key)
            {
                summary.duplicate_incoming += 1;
            }
        }
        for item in imported {
            let Some(key) = request_identity_key(&item) else {
                items.push(item);
                summary.added_requests += 1;
                continue;
            };
            if let Some(index) = items.iter().position(|old| request_identity_key(old).as_deref() == Some(key.as_str())) {
                items[index] = merge_imported_request(&items[index], &item);
                summary.overwritten_requests += 1;
            } else {
                items.push(item);
                summary.added_requests += 1;
            }
        }
        return existing.iter().map(|collection| {
            if s(collection, "id") == s(destination, "id") {
                let mut next = collection.clone();
                next["items"] = json!(items.clone());
                next
            } else {
                collection.clone()
            }
        }).collect();
    }
    // No existing destination: append new collections.
    let mut created = Vec::new();
    let override_name = target.new_collection_name.as_deref().map(str::trim).filter(|name| !name.is_empty());
    for collection in incoming {
        let name = if incoming.len() == 1 {
            override_name.unwrap_or_else(|| s(collection, "name"))
        } else {
            s(collection, "name")
        };
        let name = if name.trim().is_empty() { "导入的集合" } else { name.trim() };
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        for item in arr(collection, "items") {
            let mut item = item.clone();
            item["folder"] = json!(resolve_import_folder(target, s(&item, "folder")));
            if request_identity_key(&item).is_some() && item.get("id").and_then(Value::as_str).map(str::is_empty).unwrap_or(true) {
                item["id"] = json!(uid("req"));
            }
            if let Some(key) = request_identity_key(&item)
                && !seen.insert(key)
            {
                summary.duplicate_incoming += 1;
            }
            items.push(item);
            summary.added_requests += 1;
        }
        let id = {
            let base = format!("col-{}", slug(name));
            let existing_ids: HashSet<&str> = existing.iter().chain(created.iter()).map(|col| s(col, "id")).collect();
            if !existing_ids.contains(base.as_str()) {
                base
            } else {
                let mut n = 1usize;
                loop {
                    let candidate = format!("{base}-{n}");
                    if !existing_ids.contains(candidate.as_str()) {
                        break candidate;
                    }
                    n += 1;
                }
            }
        };
        created.push(json!({ "id": id, "name": name, "items": items, "folders": [] }));
    }
    let mut out = existing.to_vec();
    out.extend(created);
    out
}

fn merge_imported_environments(existing: &[Value], incoming: &[Value], summary: &mut ImportSummary) -> Vec<Value> {
    let mut out = existing.to_vec();
    for raw in incoming {
        let incoming_name = s(raw, "name").trim().to_string();
        let existing_index = if incoming_name.is_empty() {
            None
        } else {
            out.iter().position(|env| s(env, "name").trim() == incoming_name)
        };
        if let Some(index) = existing_index {
            let current = out[index].clone();
            let mut variables = arr(&current, "variables").to_vec();
            for row in arr(raw, "variables") {
                let key = s(row, "key");
                if let Some(pos) = variables.iter().position(|old| s(old, "key") == key) {
                    let old_id = variables[pos].get("id").cloned();
                    let old_value = variables[pos].get("value").cloned();
                    let old_enabled = variables[pos].get("enabled").cloned();
                    let old_secret = variables[pos].get("secret").cloned();
                    let mut replacement = row.clone();
                    if let Some(id) = old_id { replacement["id"] = id; }
                    if let Some(value) = old_value { replacement["value"] = value; }
                    if let Some(enabled) = old_enabled { replacement["enabled"] = enabled; }
                    if old_secret == Some(Value::Bool(true)) { replacement["secret"] = json!(true); }
                    variables[pos] = replacement;
                } else {
                    let mut row = row.clone();
                    if row.get("id").and_then(Value::as_str).is_none() {
                        row["id"] = json!(uid("var"));
                    }
                    variables.push(row);
                }
            }
            let mut next = current;
            next["variables"] = json!(variables);
            if next.get("headers").is_none() {
                next["headers"] = json!([]);
            }
            out[index] = next;
            summary.merged_environments += 1;
        } else {
            let mut env = raw.clone();
            env["name"] = json!(if incoming_name.is_empty() { s(raw, "name").to_string() } else { incoming_name });
            let variables: Vec<Value> = arr(raw, "variables").iter().map(|row| {
                let mut row = row.clone();
                if row.get("id").and_then(Value::as_str).is_none() {
                    row["id"] = json!(uid("var"));
                }
                row
            }).collect();
            env["variables"] = json!(variables);
            if env.get("headers").is_none() {
                env["headers"] = json!([]);
            }
            out.push(env);
            summary.added_environments += 1;
        }
    }
    out
}

fn merge_imported_models(existing: &[Value], incoming: &[Value], summary: &mut ImportSummary) -> Vec<Value> {
    let mut out = existing.to_vec();
    for raw in incoming {
        let name = s(raw, "name");
        let mut raw = raw.clone();
        // Remap model ids into snapshot-compatible form.
        if raw.get("id").and_then(Value::as_str).is_none() {
            raw["id"] = json!(uid("model"));
        }
        if let Some(index) = out.iter().position(|model| s(model, "name") == name) {
            let keep_id = out[index].get("id").cloned();
            let mut updated = out[index].clone();
            if let Some(description) = raw.get("description") { updated["description"] = description.clone(); }
            if let Some(schema) = raw.get("schemaText") { updated["schemaText"] = schema.clone(); }
            if let Some(id) = keep_id { updated["id"] = id; }
            out[index] = updated;
            summary.merged_models += 1;
        } else {
            out.push(raw);
            summary.added_models += 1;
        }
    }
    out
}

/// Apply a parsed import to a copy of the workspace snapshot.
pub fn apply_import(snapshot: &Value, parsed: &ImportResult, target: &ImportTarget, format: &str) -> (Value, ImportSummary) {
    let mut next = snapshot.clone();
    if !next.is_object() {
        next = json!({});
    }
    let mut summary = ImportSummary { format: format.to_string(), warnings: parsed.warnings.clone(), ..Default::default() };
    let existing_collections = arr(&next, "collections").to_vec();
    let collections = apply_target_to_collections(&existing_collections, &parsed.collections, target, &mut summary);
    if !parsed.collections.is_empty() {
        next["collections"] = json!(collections);
    }
    let existing_envs = arr(&next, "environments").to_vec();
    let environments = merge_imported_environments(&existing_envs, &parsed.environments, &mut summary);
    if !parsed.environments.is_empty() {
        next["environments"] = json!(environments);
    }
    let existing_models = arr(&next, "dataModels").to_vec();
    let models = merge_imported_models(&existing_models, &parsed.models, &mut summary);
    if !parsed.models.is_empty() {
        next["dataModels"] = json!(models);
    }
    (next, summary)
}

// ------------------------------------------------------------ 导出闸门 ----

pub fn render_export(snapshot: &Value, format_id: &str, password: Option<&str>) -> Result<String, String> {
    let spec = export_format_spec(format_id).ok_or_else(|| format!("未知的导出格式：{format_id}"))?;
    if spec.encrypted && password.unwrap_or("").is_empty() {
        return Err("加密密码不能为空".into());
    }
    let safe = crate::redact::redact_snapshot(snapshot);
    if spec.id == "docsite-encrypted" {
        let html = crate::redact::redact_free_text(&render_docsite(&safe));
        return encrypt_docsite(&html, password.unwrap_or(""));
    }
    let rendered = match spec.id {
        "postman-v21" => render_postman(&safe, "2.1"),
        "postman-v20" => render_postman(&safe, "2.0"),
        "postman-env" => render_postman_environment(&safe),
        "openapi-303-json" => render_json(&openapi_document(&safe, "3.0.3")),
        "openapi-303-yaml" => to_yaml(&openapi_document(&safe, "3.0.3")),
        "openapi-310-json" => render_json(&openapi_document(&safe, "3.1.0")),
        "openapi-310-yaml" => to_yaml(&openapi_document(&safe, "3.1.0")),
        "swagger-20-json" => render_json(&to_swagger2(&openapi_document(&safe, "3.0.3"))),
        "swagger-20-yaml" => to_yaml(&to_swagger2(&openapi_document(&safe, "3.0.3"))),
        "insomnia-v4" => render_insomnia(&safe, false),
        "insomnia-v5" => render_insomnia(&safe, true),
        "har-12" => render_har(&safe),
        "curl" => render_curl(&safe),
        "markdown" => render_markdown(&safe),
        "docsite" => render_docsite(&safe),
        "sdk-ts" => render_sdk_ts(&safe),
        "sdk-python" => render_sdk_python(&safe),
        "test-assets-v1" => to_yaml(&build_test_assets(&safe)),
        "bruno-collection" => render_bruno(&safe),
        "opencollection-v1" => render_opencollection(&safe),
        other => return Err(format!("未知的导出格式：{other}")),
    };
    Ok(crate::redact::redact_free_text(&rendered))
}

fn render_json(value: &Value) -> String {
    format!("{}\n", serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into()))
}

fn export_meta(kind: &str, version: &str) -> Value {
    json!({
        "format": kind,
        "version": version,
        "generator": "reqora-gpui",
        "exportedAt": now_ms(),
    })
}

// ------------------------------------------------------------ Postman ----

fn postman_url(req: &Value) -> Value {
    json!(full_url(req))
}

fn postman_headers(req: &Value) -> Value {
    json!(header_rows(req).into_iter().map(|(key, value, enabled)| {
        json!({ "key": key, "value": value, "type": "text", "disabled": !enabled })
    }).collect::<Vec<_>>())
}

fn postman_body(body: &Value) -> Option<Value> {
    match s(body, "type") {
        "none" => None,
        "json" | "raw" => Some(json!({
            "mode": "raw",
            "raw": s(body, "content"),
            "options": { "raw": { "language": if s(body, "type") == "json" { "json" } else { "text" } } },
        })),
        "formUrlEncoded" => Some(json!({
            "mode": "urlencoded",
            "urlencoded": arr(body, "items").iter().map(|row| json!({
                "key": s(row, "key"), "value": s(row, "value"), "type": "text", "disabled": !row_enabled(row),
            })).collect::<Vec<_>>(),
        })),
        "formData" => Some(json!({
            "mode": "formdata",
            "formdata": arr(body, "items").iter().map(|row| {
                let has_file = row.get("file").is_some_and(|file| !file.is_null() && file.as_str() != Some(""));
                json!({
                    "key": s(row, "key"),
                    "value": s(row, "value"),
                    "type": if has_file { "file" } else { "text" },
                    "src": row.get("file").cloned().unwrap_or(Value::Null),
                    "disabled": !row_enabled(row),
                })
            }).collect::<Vec<_>>(),
        })),
        "graphql" => Some(json!({
            "mode": "graphql",
            "graphql": { "query": s(body, "query"), "variables": s(body, "variables") },
        })),
        "binary" => Some(json!({ "mode": "file", "file": { "src": s(body, "fileName") } })),
        _ => None,
    }
}

fn postman_auth(req: &Value) -> Option<Value> {
    let auth = req.get("auth")?;
    let kind = auth_type(req);
    let placeholder = placeholder_auth(auth);
    let pair = |key: &str, value: &str| json!({ "key": key, "value": value, "type": "string" });
    match kind {
        "none" | "inherit" | "" => None,
        "bearer" => Some(json!({ "type": "bearer", "bearer": [pair("token", s(&placeholder, "token"))] })),
        "basic" => Some(json!({ "type": "basic", "basic": [
            pair("username", s(&placeholder, "username")), pair("password", s(&placeholder, "password")),
        ] })),
        "digest" => Some(json!({ "type": "digest", "digest": [
            pair("username", s(&placeholder, "username")), pair("password", s(&placeholder, "password")),
        ] })),
        "ntlm" => Some(json!({ "type": "ntlm", "ntlm": [
            pair("username", s(&placeholder, "username")), pair("password", s(&placeholder, "password")),
            pair("domain", s(&placeholder, "domain")), pair("workstation", s(&placeholder, "workstation")),
        ] })),
        "apiKey" => Some(json!({ "type": "apikey", "apikey": [
            pair("key", s(&placeholder, "key")), pair("value", s(&placeholder, "value")),
            pair("in", s(&placeholder, "location")),
        ] })),
        "oauth2" => Some(json!({ "type": "oauth2", "oauth2": [pair("accessToken", "{{token}}")] })),
        "awsSigV4" => Some(json!({ "type": "awsv4", "awsv4": [
            pair("accessKey", "<redacted>"), pair("secretKey", "<redacted>"),
            pair("region", s(&placeholder, "region")), pair("service", s(&placeholder, "service")),
        ] })),
        other => Some(json!({ "type": other })),
    }
}

fn postman_request_item(req: &Value) -> Value {
    let mut request = Map::new();
    request.insert("method".into(), json!(if s(req, "method").is_empty() { "GET" } else { s(req, "method") }));
    request.insert("header".into(), postman_headers(req));
    request.insert("url".into(), postman_url(req));
    if let Some(body) = postman_body(req.get("body").unwrap_or(&Value::Null)) {
        request.insert("body".into(), body);
    }
    if let Some(auth) = postman_auth(req) {
        request.insert("auth".into(), auth);
    }
    let description = req.get("description").and_then(Value::as_str).or_else(|| req.get("doc").and_then(|d| d.get("description")).and_then(Value::as_str));
    if let Some(description) = description.filter(|text| !text.trim().is_empty()) {
        request.insert("description".into(), json!(description));
    }
    let mut item = Map::new();
    item.insert("name".into(), json!(if s(req, "name").is_empty() { "未命名请求" } else { s(req, "name") }));
    item.insert("request".into(), Value::Object(request));
    // Pre/post scripts degrade to Postman events (exec arrays of lines).
    for (field, listen) in [("preScript", "prerequest"), ("postScript", "test")] {
        let script = s(req, field);
        if !script.trim().is_empty() {
            item.insert("event".into(), json!([{
                "listen": listen,
                "script": { "type": "text/javascript", "exec": script.lines().collect::<Vec<_>>() },
            }]));
        }
    }
    Value::Object(item)
}

fn postman_tree(requests: &[&Value]) -> Vec<Value> {
    fn build(rows: &[&Value], depth: usize) -> Vec<Value> {
        let mut out = Vec::new();
        let mut seen_folders: Vec<String> = Vec::new();
        for req in rows {
            let folder = normalize_folder_path(s(req, "folder"));
            if folder.is_empty() {
                out.push(postman_request_item(req));
                continue;
            }
            let segments: Vec<&str> = folder.split('/').collect();
            if depth >= segments.len() {
                out.push(postman_request_item(req));
                continue;
            }
            let head = segments[depth].to_string();
            if seen_folders.contains(&head) {
                // The first occurrence already collected all rows in this folder subtree.
                continue;
            } else {
                seen_folders.push(head.clone());
                let prefix = segments[..=depth].join("/");
                let children: Vec<&Value> = rows.iter().copied()
                    .filter(|row| normalize_folder_path(s(row, "folder")) == prefix || normalize_folder_path(s(row, "folder")).starts_with(&format!("{prefix}/")))
                    .collect();
                let nested = build(&children, depth + 1);
                out.push(json!({ "name": head, "item": nested }));
            }
        }
        out
    }
    build(requests, 0)
}

pub(crate) fn render_postman(snapshot: &Value, version: &str) -> String {
    let requests = all_requests(snapshot);
    let refs: Vec<&Value> = requests.iter().map(|item| &item.request).collect();
    let collections = arr(snapshot, "collections");
    let name = if collections.len() == 1 {
        s(&collections[0], "name").to_string()
    } else {
        "Reqora Export".into()
    };
    let schema = if version == "2.1" {
        "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
    } else {
        "https://schema.getpostman.com/json/collection/v2.0.0/collection.json"
    };
    let mut doc = json!({
        "info": {
            "name": if name.trim().is_empty() { "Reqora Export" } else { name.trim() },
            "schema": schema,
            "_postman_id": "reqora-export",
            "description": "由 Reqora 导出；鉴权值以 {{占位符}} 呈现。",
        },
        "item": postman_tree(&refs),
    });
    if version == "2.1" {
        let variables: Vec<Value> = environment_rows(snapshot).iter().map(|row| {
            let value = if row_secret(row) { String::new() } else { s(row, "value").to_string() };
            json!({ "key": s(row, "key"), "value": value, "type": if row_secret(row) { "secret" } else { "string" } })
        }).collect();
        if !variables.is_empty() {
            doc["variable"] = json!(variables);
        }
    }
    render_json(&doc)
}

pub(crate) fn render_postman_environment(snapshot: &Value) -> String {
    let active_id = s(snapshot, "activeEnvironmentId");
    let environments = arr(snapshot, "environments");
    let active = environments.iter()
        .find(|env| !active_id.is_empty() && s(env, "id") == active_id)
        .or_else(|| environments.first());
    let name = active.map(|env| s(env, "name")).filter(|name| !name.trim().is_empty()).unwrap_or("Reqora 环境");
    let rows = active.map(|env| arr(env, "variables")).unwrap_or(&[]);
    let values: Vec<Value> = rows.iter().map(|row| {
        let secret = row_secret(row);
        json!({
            "key": s(row, "key"),
            "value": if secret { "" } else { s(row, "value") },
            "type": if secret { "secret" } else { "default" },
            "enabled": row_enabled(row),
        })
    }).collect();
    render_json(&json!({
        "id": format!("reqora-env-{}", slug(name)),
        "name": name,
        "values": values,
        "_postman_variable_scope": "environment",
        "_postman_exported_using": "Reqora",
    }))
}

// ---------------------------------------------------------- OpenAPI / Swagger ----

fn split_url_parts(url: &str) -> (Option<String>, String) {
    if let Some(scheme_end) = url.find("://") {
        let rest = &url[scheme_end + 3..];
        let authority_end = rest.find('/').unwrap_or(rest.len());
        let server = format!("{}://{}", &url[..scheme_end], &rest[..authority_end]);
        let path = if authority_end < rest.len() { rest[authority_end..].to_string() } else { "/".into() };
        (Some(server), path)
    } else {
        (None, if url.is_empty() { "/".into() } else { url.to_string() })
    }
}

fn openapi_document(snapshot: &Value, version: &str) -> Value {
    let requests = all_requests(snapshot);
    let mut security_schemes = Map::new();
    let collections = arr(snapshot, "collections");
    let title = if collections.len() == 1 && !s(&collections[0], "name").trim().is_empty() {
        s(&collections[0], "name").trim().to_string()
    } else {
        "Reqora Export".into()
    };
    let mut paths = Map::new();
    let mut servers: Vec<String> = Vec::new();
    for item in &requests {
        let req = &item.request;
        let (server, path) = split_url_parts(s(req, "url"));
        if let Some(server) = server
            && !server.contains('{')
            && !servers.contains(&server)
        {
            servers.push(server);
        }
        let path = if path.is_empty() { "/".to_string() } else { path };
        let method = {
            let m = s(req, "method").to_ascii_lowercase();
            if m.is_empty() { "get".to_string() } else { m }
        };
        let entry = paths.entry(path.clone()).or_insert_with(|| json!({}));
        let mut operation = Map::new();
        operation.insert("summary".into(), json!(if s(req, "name").is_empty() { format!("{} {}", method.to_ascii_uppercase(), path) } else { s(req, "name").to_string() }));
        operation.insert("operationId".into(), json!(format!("{}_{}", method, slug(s(req, "name")))));
        let folder = normalize_folder_path(s(req, "folder"));
        let mut tags = Vec::new();
        if !folder.is_empty() {
            tags.extend(folder.split('/').map(str::to_string));
        }
        if tags.is_empty() {
            tags.push(item.collection.clone());
        }
        operation.insert("tags".into(), json!(tags));
        if let Some(op_meta) = req.get("openapiOperation").and_then(Value::as_object) {
            for key in ["operationId", "summary", "description", "security"] {
                if let Some(v) = op_meta.get(key) { operation.insert(key.into(), v.clone()); }
            }
        }
        if !operation.contains_key("security") {
            let mut owner_col = Value::Null;
            for col in collections {
                if arr(col, "items").iter().any(|item| s(item, "id") == s(req, "id")) {
                    owner_col = col.clone();
                    break;
                }
            }
            let resolved_auth = crate::openapi_security::resolve_request_auth(req, &owner_col);
            if let Some(sec) = crate::openapi_security::auth_to_security(&resolved_auth, &mut security_schemes) {
                operation.insert("security".into(), sec);
            }
        }
        let mut parameters = Vec::new();
        let mut push_param = |name: &str, location: &str, value: &str| {
            if name.is_empty() {
                return;
            }
            let schema = if value.parse::<f64>().is_ok() && !value.is_empty() { json!({ "type": "number" }) } else { json!({ "type": "string" }) };
            let mut param = json!({ "name": name, "in": location, "required": location == "path", "schema": schema });
            if !value.is_empty() {
                param["example"] = json!(value);
            }
            parameters.push(param);
        };
        // Path-level variables in `{id}` form.
        let mut rest = path.as_str();
        while let Some(open) = rest.find('{') {
            if rest[open..].starts_with("{{") {
                let close = rest[open..].find("}}").map(|i| open + i + 2).unwrap_or(rest.len());
                rest = &rest[close.min(rest.len())..];
                continue;
            }
            let Some(close) = rest[open..].find('}').map(|i| open + i) else { break; };
            let name = &rest[open + 1..close];
            if !name.trim().is_empty() {
                push_param(name.trim(), "path", "");
            }
            rest = &rest[close + 1..];
        }
        for (key, value, enabled) in query_pairs(req) {
            if enabled {
                push_param(&key, "query", &value);
            }
        }
        for (key, value, enabled) in header_rows(req) {
            if enabled && !key.eq_ignore_ascii_case("content-type") && !key.eq_ignore_ascii_case("content-length") {
                push_param(&key, "header", &value);
            }
        }
        if !parameters.is_empty() {
            operation.insert("parameters".into(), json!(parameters));
        }
        let body = req.get("body").cloned().unwrap_or(Value::Null);
        let body_kind = s(&body, "type");
        if !matches!(body_kind, "none" | "" | "binary") {
            let (mime, schema) = match body_kind {
                "json" => {
                    let content = s(&body, "content");
                    let schema = serde_json::from_str::<Value>(content).map(|value| infer_schema(&value))
                        .unwrap_or_else(|_| json!({ "type": "object" }));
                    ("application/json", schema)
                }
                "formUrlEncoded" | "formData" => {
                    let mime = if body_kind == "formData" { "multipart/form-data" } else { "application/x-www-form-urlencoded" };
                    let mut properties = Map::new();
                    for row in arr(&body, "items") {
                        let key = s(row, "key");
                        if key.is_empty() { continue; }
                        let type_name = "string";
                        properties.insert(key.to_string(), json!({ "type": type_name }));
                    }
                    (mime, json!({ "type": "object", "properties": properties }))
                }
                _ => ("text/plain", json!({ "type": "string" })),
            };
            let mut media = json!({ "schema": schema });
            let text = body_text(req);
            if !text.is_empty() {
                if body_kind == "json" {
                    if let Ok(value) = serde_json::from_str::<Value>(&text) {
                        media["example"] = value;
                    } else {
                        media["example"] = json!(text);
                    }
                } else {
                    media["example"] = json!(text);
                }
            }
            operation.insert("requestBody".into(), json!({
                "required": true,
                "content": { mime: media },
            }));
        }
        operation.insert("responses".into(), json!({
            "200": { "description": "OK", "content": { "application/json": { "example": { "ok": true } } } }
        }));
        if let Some(obj) = entry.as_object_mut() {
            obj.insert(method, Value::Object(operation));
        }
    }
    let mut doc = Map::new();
    doc.insert("openapi".into(), json!(version));
    if version == "3.1.0" {
        doc.insert("jsonSchemaDialect".into(), json!("https://json-schema.org/draft/2020-12/schema"));
    }
    doc.insert("info".into(), json!({
        "title": title,
        "version": "1.0.0",
        "description": "由 Reqora 导出；鉴权值以占位符呈现。",
        "x-reqora-export": export_meta("openapi", version),
    }));
    if !servers.is_empty() {
        doc.insert("servers".into(), json!(servers.iter().map(|url| json!({ "url": url })).collect::<Vec<_>>()));
    }
    doc.insert("paths".into(), Value::Object(paths));
    // Include data models as component schemas.
    let mut schemas = Map::new();
    for model in arr(snapshot, "dataModels") {
        let name = s(model, "name");
        if name.is_empty() { continue; }
        let schema = model.get("schemaText").and_then(Value::as_str)
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .unwrap_or_else(|| json!({ "type": "object" }));
        schemas.insert(name.to_string(), schema);
    }
    let mut components = Map::new();
    if !schemas.is_empty() { components.insert("schemas".into(), Value::Object(schemas)); }
    if !security_schemes.is_empty() { components.insert("securitySchemes".into(), Value::Object(security_schemes)); }
    if !components.is_empty() { doc.insert("components".into(), Value::Object(components)); }
    Value::Object(doc)
}

fn infer_schema(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut properties = Map::new();
            for (key, child) in map {
                properties.insert(key.clone(), infer_schema(child));
            }
            json!({ "type": "object", "properties": properties })
        }
        Value::Array(items) => {
            let item_schema = items.first().map(infer_schema).unwrap_or_else(|| json!({}));
            json!({ "type": "array", "items": item_schema })
        }
        Value::String(_) => json!({ "type": "string" }),
        Value::Bool(_) => json!({ "type": "boolean" }),
        Value::Number(number) => {
            if number.is_i64() || number.is_u64() { json!({ "type": "integer" }) } else { json!({ "type": "number" }) }
        }
        Value::Null => json!({ "nullable": true }),
    }
}

fn to_swagger2(document: &Value) -> Value {
    let mut out = Map::new();
    out.insert("swagger".into(), json!("2.0"));
    let mut info = document.get("info").cloned().unwrap_or_else(|| json!({ "title": "Reqora Export", "version": "1.0.0" }));
    if let Some(obj) = info.as_object_mut() {
        obj.insert("x-reqora-export".into(), export_meta("swagger", "2.0"));
    }
    out.insert("info".into(), info);
    if let Some(server) = document.get("servers").and_then(Value::as_array).and_then(|list| list.first()).and_then(|s| s.get("url")).and_then(Value::as_str) {
        if let Some((scheme, rest)) = server.split_once("://") {
            let (host, base) = match rest.split_once('/') {
                Some((host, path)) => (host, format!("/{path}")),
                None => (rest, String::new()),
            };
            out.insert("host".into(), json!(host));
            out.insert("schemes".into(), json!([scheme]));
            if !base.is_empty() {
                out.insert("basePath".into(), json!(base));
            }
        } else {
            out.insert("x-reqora-server".into(), json!(server));
        }
    }
    let mut paths = Map::new();
    if let Some(source_paths) = document.get("paths").and_then(Value::as_object) {
        for (path, raw_item) in source_paths {
            let mut path_item = Map::new();
            let Some(item) = raw_item.as_object() else { continue; };
            for (method, operation) in item {
                let Some(op) = operation.as_object() else { continue; };
                let mut next = Map::new();
                for key in ["summary", "description", "tags", "operationId", "deprecated"] {
                    if let Some(value) = op.get(key) {
                        next.insert(key.into(), value.clone());
                    }
                }
                let mut parameters: Vec<Value> = Vec::new();
                let mut consumes: Vec<String> = Vec::new();
                let mut produces: Vec<String> = Vec::new();
                for raw in op.get("parameters").and_then(Value::as_array).into_iter().flatten() {
                    let Some(param) = raw.as_object() else { continue; };
                    let location = param.get("in").and_then(Value::as_str).unwrap_or("query");
                    let schema = param.get("schema").and_then(Value::as_object);
                    let type_name = schema.and_then(|s| s.get("type")).and_then(Value::as_str).unwrap_or("string");
                    let required = param.get("required").and_then(Value::as_bool).unwrap_or(location == "path");
                    let mut converted = json!({
                        "name": param.get("name").cloned().unwrap_or(Value::Null),
                        "in": location,
                        "type": type_name,
                        "required": required || location == "path",
                    });
                    if let Some(example) = param.get("example") {
                        converted["x-example"] = example.clone();
                    }
                    if let Some(description) = param.get("description") {
                        converted["description"] = description.clone();
                    }
                    parameters.push(converted);
                }
                if let Some(body) = op.get("requestBody").and_then(Value::as_object)
                    && let Some(content) = body.get("content").and_then(Value::as_object)
                {
                    for (mime, raw_media) in content {
                        consumes.push(mime.clone());
                        let Some(media) = raw_media.as_object() else { continue; };
                        let schema = media.get("schema").cloned().unwrap_or_else(|| json!({ "type": "object" }));
                        if mime.contains("x-www-form-urlencoded") || mime.contains("multipart/form-data") {
                            if let Some(props) = schema.get("properties").and_then(Value::as_object) {
                                for (name, prop) in props {
                                    let type_name = if prop.get("format").and_then(Value::as_str) == Some("binary")
                                        && mime.contains("multipart")
                                    {
                                        "file"
                                    } else {
                                        "string"
                                    };
                                    let mut param = json!({ "name": name, "in": "formData", "type": type_name });
                                    if let Some(example) = media.get("example").and_then(|e| e.get(name)) {
                                        param["x-example"] = example.clone();
                                    }
                                    parameters.push(param);
                                }
                            }
                        } else {
                            parameters.push(json!({
                                "name": "body",
                                "in": "body",
                                "required": body.get("required").and_then(Value::as_bool).unwrap_or(false),
                                "schema": schema,
                            }));
                        }
                    }
                }
                if !parameters.is_empty() {
                    next.insert("parameters".into(), json!(parameters));
                }
                if !consumes.is_empty() {
                    next.insert("consumes".into(), json!(consumes));
                }
                let mut responses = Map::new();
                if let Some(source_responses) = op.get("responses").and_then(Value::as_object) {
                    for (status, raw_response) in source_responses {
                        let Some(response) = raw_response.as_object() else { continue; };
                        let mut entry = json!({ "description": response.get("description").cloned().unwrap_or(json!("")) });
                        if let Some(content) = response.get("content").and_then(Value::as_object)
                            && let Some((mime, raw_media)) = content.iter().next()
                        {
                            produces.push(mime.clone());
                            if let Some(media) = raw_media.as_object() {
                                if let Some(schema) = media.get("schema") {
                                    entry["schema"] = schema.clone();
                                }
                                if let Some(example) = media.get("example") {
                                    entry["examples"] = json!({ mime: example });
                                }
                            }
                        }
                        responses.insert(status.clone(), entry);
                    }
                }
                next.insert("responses".into(), Value::Object(responses));
                if !produces.is_empty() {
                    next.insert("produces".into(), json!(produces));
                }
                path_item.insert(method.clone(), Value::Object(next));
            }
            paths.insert(path.clone(), Value::Object(path_item));
        }
    }
    out.insert("paths".into(), Value::Object(paths));
    if let Some(schemas) = document.get("components").and_then(|c| c.get("schemas")).cloned() {
        out.insert("definitions".into(), schemas);
    }
    Value::Object(out)
}

// -------------------------------------------------------------- Insomnia ----

fn insomnia_rows(rows: &[Value]) -> Value {
    json!(usable_rows(rows).iter().map(|row| json!({
        "name": s(row, "key"), "value": s(row, "value"), "disabled": !row_enabled(row),
    })).collect::<Vec<_>>())
}

fn insomnia_body(body: &Value) -> Option<Value> {
    match s(body, "type") {
        "none" | "" => None,
        "json" => Some(json!({ "mimeType": "application/json", "text": s(body, "content") })),
        "raw" => Some(json!({ "mimeType": "text/plain", "text": s(body, "content") })),
        "graphql" => Some(json!({ "mimeType": "application/graphql", "text": s(body, "query") })),
        "formUrlEncoded" | "formData" => Some(json!({
            "mimeType": if s(body, "type") == "formData" { "multipart/form-data" } else { "application/x-www-form-urlencoded" },
            "params": arr(body, "items").iter().map(|row| json!({
                "name": s(row, "key"), "value": s(row, "value"), "disabled": !row_enabled(row),
            })).collect::<Vec<_>>(),
        })),
        _ => None,
    }
}

fn render_insomnia(snapshot: &Value, v5: bool) -> String {
    let requests = all_requests(snapshot);
    let environments = arr(snapshot, "environments");
    let workspace_name = arr(snapshot, "collections").first().map(|c| s(c, "name")).filter(|n| !n.is_empty()).unwrap_or("Reqora Export");
    if v5 {
        let mut children = Vec::new();
        for item in &requests {
            let req = &item.request;
            let mut node = Map::new();
            node.insert("_id".into(), json!(uid("req")));
            node.insert("_type".into(), json!("request"));
            node.insert("parentId".into(), json!(format!("fld_{}", slug(&item.collection))));
            node.insert("name".into(), json!(s(req, "name")));
            node.insert("method".into(), json!(s(req, "method")));
            node.insert("url".into(), json!(full_url(req)));
            node.insert("headers".into(), insomnia_rows(arr(req, "headers")));
            if let Some(body) = insomnia_body(req.get("body").unwrap_or(&Value::Null)) {
                node.insert("body".into(), body);
            }
            children.push(Value::Object(node));
        }
        let mut envs = Map::new();
        for env in environments {
            let mut data = Map::new();
            for row in arr(env, "variables") {
                let key = s(row, "key");
                if key.is_empty() { continue; }
                data.insert(key.to_string(), json!(if row_secret(row) { "{{".to_string() + key + "}}" } else { s(row, "value").to_string() }));
            }
            envs.insert(s(env, "name").to_string(), json!({ "data": data }));
        }
        let collection = json!({
            "_id": format!("req_col_{}", slug(workspace_name)),
            "_type": "collection.insomnia.rest/5.0",
            "name": workspace_name,
            "meta": { "description": "由 Reqora 导出；鉴权值以占位符呈现。" },
            "environments": envs,
            "requests": children,
        });
        return render_json(&json!({
            "_type": "export",
            "__export_format": 5,
            "__export_date": now_ms().to_string(),
            "__export_source": "reqora.gpui",
            "resources": [collection],
        }));
    }
    let workspace_id = format!("wrk_{}", slug(workspace_name));
    let mut resources = vec![json!({
        "_id": workspace_id, "_type": "workspace", "parentId": Value::Null,
        "name": workspace_name, "description": "由 Reqora 导出",
        "scope": "collection", "modified": now_ms(), "created": now_ms(),
    })];
    let mut seen_groups: HashSet<String> = HashSet::new();
    for item in &requests {
        let req = &item.request;
        let folder = normalize_folder_path(s(req, "folder"));
        let mut parent = workspace_id.clone();
        let mut prefix = String::new();
        for segment in folder.split('/').filter(|segment| !segment.is_empty()) {
            prefix = if prefix.is_empty() { segment.to_string() } else { format!("{prefix}/{segment}") };
            let group_id = format!("fld_{}", slug(&format!("{}-{prefix}", item.collection)));
            if seen_groups.insert(group_id.clone()) {
                resources.push(json!({
                    "_id": group_id, "_type": "request_group", "parentId": parent.clone(),
                    "name": segment, "description": "",
                }));
            }
            parent = group_id;
        }
        let mut node = json!({
            "_id": uid("req"),
            "_type": "request",
            "parentId": parent,
            "name": s(req, "name"),
            "method": s(req, "method"),
            "url": full_url(req),
            "headers": insomnia_rows(arr(req, "headers")),
            "description": "",
            "modified": now_ms(),
            "created": now_ms(),
        });
        if let Some(body) = insomnia_body(req.get("body").unwrap_or(&Value::Null)) {
            node["body"] = body;
        }
        if let Some(auth) = postman_auth(req) {
            node["authentication"] = auth;
        }
        resources.push(node);
    }
    for env in environments {
        let mut data = Map::new();
        for row in arr(env, "variables") {
            let key = s(row, "key");
            if key.is_empty() { continue; }
            data.insert(key.to_string(), json!(if row_secret(row) { "{{".to_string() + key + "}}" } else { s(row, "value").to_string() }));
        }
        resources.push(json!({
            "_id": uid("env"), "_type": "environment", "parentId": workspace_id,
            "name": s(env, "name"), "data": data, "modified": now_ms(),
        }));
    }
    render_json(&json!({
        "_type": "export",
        "__export_format": 4,
        "__export_date": now_ms().to_string(),
        "__export_source": "reqora.gpui",
        "resources": resources,
    }))
}

// -------------------------------------------------------------- HAR / cURL ----

fn render_har(snapshot: &Value) -> String {
    let requests = all_requests(snapshot);
    let entries: Vec<Value> = requests.iter().map(|item| {
        let req = &item.request;
        let url = full_url(req);
        let headers: Vec<Value> = header_rows(req).into_iter().filter(|(_, _, enabled)| *enabled).map(|(key, value, _)| json!({ "name": key, "value": value })).collect();
        let query: Vec<Value> = query_pairs(req).into_iter().filter(|(_, _, enabled)| *enabled).map(|(key, value, _)| json!({ "name": key, "value": value })).collect();
        let text = body_text(req);
        let mut request = json!({
            "method": if s(req, "method").is_empty() { "GET" } else { s(req, "method") },
            "url": url,
            "httpVersion": "HTTP/1.1",
            "cookies": [],
            "headers": headers,
            "queryString": query,
            "headersSize": -1,
            "bodySize": text.len(),
        });
        if !text.is_empty() {
            request["postData"] = json!({
                "mimeType": if s(req.get("body").unwrap_or(&Value::Null), "type") == "json" { "application/json" } else { "text/plain" },
                "text": text,
            });
        }
        json!({
            "startedDateTime": "1970-01-01T00:00:00.000Z",
            "time": 0,
            "request": request,
            "response": {
                "status": 0,
                "statusText": "",
                "httpVersion": "HTTP/1.1",
                "cookies": [],
                "headers": [],
                "content": { "size": 0, "mimeType": "application/json", "text": "" },
                "redirectURL": "",
                "headersSize": -1,
                "bodySize": -1,
            },
            "cache": {},
            "timings": { "blocked": -1, "dns": -1, "connect": -1, "send": 0, "wait": 0, "receive": 0, "ssl": -1 },
        })
    }).collect();
    render_json(&json!({
        "log": {
            "version": "1.2",
            "creator": { "name": "Reqora", "version": env!("CARGO_PKG_VERSION") },
            "entries": entries,
        }
    }))
}

fn shell_quote(text: &str) -> String {
    if text.is_empty() {
        return "''".into();
    }
    if text.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '/' | ':' | '@' | '%' | '+' | '=' | ',' | '{' | '}')) {
        return text.to_string();
    }
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn curl_command(req: &Value) -> String {
    let method = if s(req, "method").is_empty() { "GET".into() } else { s(req, "method").to_ascii_uppercase() };
    let mut lines = vec![format!("curl -X {method} {}", shell_quote(&full_url(req)))];
    for (key, value, enabled) in header_rows(req) {
        if !enabled {
            continue;
        }
        let shown = if crate::redact::is_sensitive_name(&key) && value.is_empty() { "{{token}}".to_string() } else { value };
        lines.push(format!("  -H {}", shell_quote(&format!("{key}: {shown}"))));
    }
    let body = req.get("body").cloned().unwrap_or(Value::Null);
    match s(&body, "type") {
        "json" | "raw" => {
            let text = body_text(req);
            if !text.is_empty() {
                lines.push(format!("  --data-raw {}", shell_quote(&text)));
            }
        }
        "formUrlEncoded" => {
            let text = body_text(req);
            if !text.is_empty() {
                lines.push(format!("  --data-urlencode {}", shell_quote(&text)));
            }
        }
        "formData" => {
            for row in arr(&body, "items") {
                if row_enabled(row) && !s(row, "key").is_empty() {
                    lines.push(format!("  -F {}", shell_quote(&format!("{}={}", s(row, "key"), s(row, "value")))));
                }
            }
        }
        _ => {}
    }
    match auth_type(req) {
        "basic" => {
            lines.push("  -u '{{username}}:{{password}}'".into());
        }
        "awsSigV4" => {
            let auth = req.get("auth").cloned().unwrap_or(Value::Null);
            let region = s(&auth, "region");
            let service = s(&auth, "service");
            if !region.is_empty() || !service.is_empty() {
                lines.push(format!("  # AWS SigV4：--aws-sigv4 \"aws:amz:{region}:{service}\"，密钥已省略"));
            }
        }
        "mtls" => {
            lines.push("  # mTLS：--cert <client.pem> --key <client.key>，证书已省略".into());
        }
        _ => {}
    }
    lines.join(" \\\n")
}

fn render_curl(snapshot: &Value) -> String {
    let requests = all_requests(snapshot);
    if requests.is_empty() {
        return "# 工作区中没有可导出的接口\n".into();
    }
    let blocks: Vec<String> = requests.iter().map(|item| {
        let req = &item.request;
        let location = [item.collection.as_str(), s(req, "folder"), s(req, "name")]
            .into_iter().filter(|part| !part.trim().is_empty()).collect::<Vec<_>>().join(" / ");
        format!("# {location}\n{}", curl_command(req))
    }).collect();
    format!("{}\n", blocks.join("\n\n"))
}

// --------------------------------------------------------- 文档 Markdown/HTML ----

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn markdown_cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn render_markdown(snapshot: &Value) -> String {
    let mut out = String::new();
    let collections = arr(snapshot, "collections");
    let title = if collections.len() == 1 && !s(&collections[0], "name").trim().is_empty() {
        s(&collections[0], "name").trim().to_string()
    } else {
        "Reqora API 文档".into()
    };
    out.push_str(&format!("# {title}\n\n"));
    out.push_str("> 由 Reqora 导出；鉴权值以占位符呈现。\n\n");
    // Shared doc pages first.
    let pages = snapshot.get("docPages").or_else(|| snapshot.get("docs")).and_then(Value::as_array);
    if let Some(pages) = pages {
        for page in pages {
            let page_title = s(page, "title");
            if page_title.trim().is_empty() && s(page, "body").trim().is_empty() {
                continue;
            }
            out.push_str(&format!("## {}\n\n", if page_title.trim().is_empty() { "说明" } else { page_title.trim() }));
            let body = s(page, "body");
            if !body.trim().is_empty() {
                out.push_str(body.trim());
                out.push_str("\n\n");
            }
        }
    }
    let requests = all_requests(snapshot);
    let mut current_collection = String::new();
    for item in &requests {
        let req = &item.request;
        if item.collection != current_collection {
            current_collection = item.collection.clone();
            out.push_str(&format!("## 集合：{current_collection}\n\n"));
        }
        let method = if s(req, "method").is_empty() { "GET" } else { s(req, "method") };
        let name = if s(req, "name").is_empty() { "未命名请求" } else { s(req, "name") };
        out.push_str(&format!("### {method} {} — {name}\n\n", s(req, "url")));
        if !s(req, "folder").is_empty() {
            out.push_str(&format!("- 文件夹：`{}`\n", s(req, "folder")));
        }
        out.push_str(&format!("- 方法：`{method}`\n- URL：`{}`\n\n", s(req, "url")));
        let description = req.get("description").and_then(Value::as_str)
            .or_else(|| req.get("doc").and_then(|doc| doc.get("description")).and_then(Value::as_str)).unwrap_or("");
        if !description.trim().is_empty() {
            out.push_str(description.trim());
            out.push_str("\n\n");
        }
        let headers = header_rows(req);
        if !headers.iter().any(|(key, _, _)| key.eq_ignore_ascii_case("content-type") && false) {
            let rows: Vec<&(String, String, bool)> = headers.iter().filter(|(_, _, enabled)| *enabled).collect();
            if !rows.is_empty() {
                out.push_str("#### 请求头\n\n| 名称 | 值 |\n| --- | --- |\n");
                for (key, value, _) in rows {
                    let shown = if crate::redact::is_sensitive_name(key) && value.is_empty() { "{{token}}" } else { value };
                    out.push_str(&format!("| `{}` | `{}` |\n", markdown_cell(key), markdown_cell(shown)));
                }
                out.push('\n');
            }
        }
        let query = query_pairs(req);
        if !query.is_empty() {
            out.push_str("#### 查询参数\n\n| 名称 | 值 | 启用 |\n| --- | --- | --- |\n");
            for (key, value, enabled) in query {
                out.push_str(&format!("| `{}` | `{}` | {} |\n", markdown_cell(&key), markdown_cell(&value), if enabled { "是" } else { "否" }));
            }
            out.push('\n');
        }
        let text = body_text(req);
        if !text.trim().is_empty() {
            out.push_str("#### 请求体\n\n");
            let body_kind = s(req.get("body").unwrap_or(&Value::Null), "type");
            let language = if body_kind == "json" { "json" } else { "text" };
            out.push_str(&format!("```{language}\n{}\n```\n\n", crate::redact::redact_free_text(&text)));
        }
        let assertions = arr(req, "assertions");
        if !assertions.is_empty() {
            out.push_str("#### 断言\n\n");
            for assertion in assertions {
                out.push_str(&format!("- `{}`\n", s(assertion, "expression")));
            }
            out.push('\n');
        }
    }
    if requests.is_empty() {
        out.push_str("暂无接口。\n");
    }
    out
}

fn docs_style() -> &'static str {
    "body{margin:0;font-family:system-ui,-apple-system,'Segoe UI',sans-serif;color:#1f2328;background:#f6f8fa}\
header{background:#0f172a;color:#fff;padding:20px 28px}header h1{margin:0;font-size:20px}\
main{display:flex;gap:20px;max-width:1180px;margin:20px auto;padding:0 20px}\
nav{width:220px;flex:none;background:#fff;border:1px solid #d0d7de;border-radius:10px;padding:12px;height:fit-content}\
nav a{display:block;padding:5px 6px;color:#0969da;text-decoration:none;font-size:13px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}\
section{flex:1;min-width:0}article{background:#fff;border:1px solid #d0d7de;border-radius:10px;padding:16px 18px;margin-bottom:14px}\
.method{font-weight:700;margin-right:8px}pre{background:#f6f8fa;border:1px solid #d0d7de;border-radius:8px;padding:10px;overflow:auto;font-size:12px}\
table{border-collapse:collapse;width:100%;font-size:12px;margin:8px 0}th,td{border:1px solid #d0d7de;padding:5px 8px;text-align:left}\
input,textarea{width:100%;box-sizing:border-box;font:12px ui-monospace,monospace;padding:6px;border:1px solid #d0d7de;border-radius:6px}\
button{background:#0969da;color:#fff;border:0;border-radius:6px;padding:6px 14px;cursor:pointer}\
.probe{background:#f6f8fa;border:1px dashed #8c959f;border-radius:8px;padding:10px;margin-top:10px}"
}

fn render_docsite(snapshot: &Value) -> String {
    let requests = all_requests(snapshot);
    let collections = arr(snapshot, "collections");
    let title = if collections.len() == 1 && !s(&collections[0], "name").trim().is_empty() {
        s(&collections[0], "name").trim().to_string()
    } else {
        "Reqora API 文档".into()
    };
    let mut nav = String::new();
    let mut sections = String::new();
    for (index, item) in requests.iter().enumerate() {
        let req = &item.request;
        let method = if s(req, "method").is_empty() { "GET" } else { s(req, "method") };
        let name = if s(req, "name").is_empty() { "未命名请求" } else { s(req, "name") };
        let anchor = format!("req-{index}");
        nav.push_str(&format!("<a href=\"#{anchor}\">{method} {}</a>", escape_html(name)));
        let mut headers_html = String::new();
        for (key, value, enabled) in header_rows(req) {
            if enabled {
                let shown = if crate::redact::is_sensitive_name(&key) && value.is_empty() { "{{token}}".to_string() } else { value };
                headers_html.push_str(&format!("<tr><td>{}</td><td>{}</td></tr>", escape_html(&key), escape_html(&shown)));
            }
        }
        let mut params_html = String::new();
        for (key, value, enabled) in query_pairs(req) {
            if enabled {
                params_html.push_str(&format!("<tr><td>{}</td><td>{}</td></tr>", escape_html(&key), escape_html(&value)));
            }
        }
        let body = body_text(req);
        let body_kind = s(req.get("body").unwrap_or(&Value::Null), "type");
        let description = req.get("description").and_then(Value::as_str)
            .or_else(|| req.get("doc").and_then(|doc| doc.get("description")).and_then(Value::as_str)).unwrap_or("");
        let mut article = format!(
            "<article id=\"{anchor}\"><h2><span class=\"method\">{}</span>{}</h2><p><code>{}</code></p>",
            escape_html(method), escape_html(name), escape_html(&full_url(req)),
        );
        if !description.trim().is_empty() {
            article.push_str(&format!("<p>{}</p>", escape_html(description.trim())));
        }
        if !headers_html.is_empty() {
            article.push_str(&format!("<h3>请求头</h3><table><tr><th>名称</th><th>值</th></tr>{headers_html}</table>"));
        }
        if !params_html.is_empty() {
            article.push_str(&format!("<h3>查询参数</h3><table><tr><th>名称</th><th>值</th></tr>{params_html}</table>"));
        }
        if !body.trim().is_empty() {
            let language = if body_kind == "json" { "json" } else { "text" };
            article.push_str(&format!("<h3>请求体</h3><pre><code class=\"language-{language}\">{}</code></pre>", escape_html(&crate::redact::redact_free_text(&body))));
        }
        let data_body = escape_html(body.trim());
        let data_headers = escape_html(&header_rows(req).into_iter().filter(|(_, _, enabled)| *enabled)
            .map(|(key, value, _)| format!("{key}: {value}")).collect::<Vec<_>>().join("\n"));
        article.push_str(&format!(
            "<div class=\"probe\"><h3>在线调试</h3><label>URL <input class=\"probe-url\" value=\"{}\"></label>\
<label>Headers <textarea class=\"probe-headers\" rows=\"2\">{}</textarea></label>\
<label>Body <textarea class=\"probe-body\" rows=\"3\">{}</textarea></label>\
<p><button onclick=\"probe(this,'{}','{}')\">发送请求</button></p><pre class=\"probe-out\">尚未发送</pre></div>",
            escape_html(&full_url(req)), data_headers, data_body, escape_html(method), data_headers.replace('\n', "\\n").replace('\'', "\\'"),
        ));
        article.push_str("</article>");
        sections.push_str(&article);
    }
    if requests.is_empty() {
        sections.push_str("<article><p>暂无接口。</p></article>");
    }
    let mut shared = String::new();
    if let Some(pages) = snapshot.get("docPages").or_else(|| snapshot.get("docs")).and_then(Value::as_array) {
        for page in pages {
            let page_title = s(page, "title");
            let body = s(page, "body");
            if page_title.trim().is_empty() && body.trim().is_empty() { continue; }
            shared.push_str(&format!("<article><h2>{}</h2><pre style=\"white-space:pre-wrap\">{}</pre></article>", escape_html(page_title), escape_html(body)));
        }
    }
    let script = "async function probe(btn,method,headerText){\
const box=btn.closest('.probe');const url=box.querySelector('.probe-url').value;\
const headers={};for(const line of box.querySelector('.probe-headers').value.split('\\n')){const i=line.indexOf(':');if(i>0)headers[line.slice(0,i).trim()]=line.slice(i+1).trim();}\
const init={method,headers};if(!['GET','HEAD'].includes(method)){init.body=box.querySelector('.probe-body').value;}\
const out=box.querySelector('.probe-out');out.textContent='请求中…';\
try{const res=await fetch(url,init);const text=await res.text();out.textContent=res.status+' '+res.statusText+'\\n'+text.slice(0,4000);}catch(e){out.textContent='请求失败：'+e;}}";
    format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title><style>{}</style></head>\
<body><header><h1>{title}</h1><p>由 Reqora 导出 · 鉴权值以占位符呈现</p></header>\
<main><nav><strong>接口目录</strong>{nav}</nav><section>{shared}{sections}</section></main><script>{script}</script></body></html>\n",
        docs_style(), title = escape_html(&title),
    )
}

fn encrypt_docsite(html: &str, password: &str) -> Result<String, String> {
    use base64::Engine as _;
    use ring::{aead, pbkdf2, rand::{SecureRandom, SystemRandom}};
    use std::num::NonZeroU32;

    let random = SystemRandom::new();
    let mut salt = [0u8; 16];
    random.fill(&mut salt).map_err(|_| "无法生成加密盐".to_string())?;
    let mut iv = [0u8; 12];
    random.fill(&mut iv).map_err(|_| "无法生成加密 IV".to_string())?;
    let mut key = [0u8; 32];
    let iterations = NonZeroU32::new(200_000).expect("non-zero iterations");
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, iterations, &salt, password.as_bytes(), &mut key);
    let unbound = aead::UnboundKey::new(&aead::AES_256_GCM, &key)
        .map_err(|_| "AES-256-GCM 初始化失败".to_string())?;
    let sealing = aead::LessSafeKey::new(unbound);
    let mut in_out = html.as_bytes().to_vec();
    sealing.seal_in_place_append_tag(
        aead::Nonce::assume_unique_for_key(iv),
        aead::Aad::empty(),
        &mut in_out,
    ).map_err(|_| "文档站加密失败".to_string())?;
    let mut payload = Vec::with_capacity(16 + 12 + in_out.len());
    payload.extend_from_slice(&salt);
    payload.extend_from_slice(&iv);
    payload.extend_from_slice(&in_out);
    let encoded = base64::engine::general_purpose::STANDARD.encode(&payload);
    Ok(format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Reqora 加密文档站</title>\
<style>body{{margin:0;font-family:system-ui,-apple-system,'Segoe UI',sans-serif;background:#0f172a;color:#e2e8f0;display:flex;align-items:center;justify-content:center;min-height:100vh}}\
main{{background:#1e293b;padding:28px 32px;border-radius:14px;width:min(420px,90vw)}}input{{width:100%;box-sizing:border-box;padding:10px;margin:12px 0;border-radius:8px;border:1px solid #334155;background:#0f172a;color:#e2e8f0}}\
button{{width:100%;padding:10px;border:0;border-radius:8px;background:#3b82f6;color:#fff;cursor:pointer}}p{{font-size:13px;color:#94a3b8}}</style></head>\
<body><main><h1>Reqora 加密文档站</h1><p>此文档站使用 AES-256-GCM 加密，请输入密码解锁。</p><input id=\"pw\" type=\"password\" placeholder=\"文档站密码\" autofocus><button onclick=\"unlock()\">解锁文档</button><p id=\"err\"></p></main>\
<script id=\"payload\" type=\"application/octet-stream\">{encoded}</script>\
<script>async function unlock(){{const err=document.getElementById('err');err.textContent='';const pw=document.getElementById('pw').value;if(!pw){{err.textContent='请输入密码';return;}}\
try{{const b64=document.getElementById('payload').textContent.trim();const raw=atob(b64);const bytes=Uint8Array.from(raw,c=>c.charCodeAt(0));\
const salt=bytes.slice(0,16),iv=bytes.slice(16,28),data=bytes.slice(28);const enc=new TextEncoder();\
const material=await crypto.subtle.importKey('raw',enc.encode(pw),'PBKDF2',false,['deriveKey']);\
const key=await crypto.subtle.deriveKey({{name:'PBKDF2',salt,iterations:200000,hash:'SHA-256'}},material,{{name:'AES-GCM',length:256}},false,['decrypt']);\
const plain=await crypto.subtle.decrypt({{name:'AES-GCM',iv}},key,data);\
document.open();document.write(new TextDecoder().decode(plain));document.close();}}catch(e){{err.textContent='密码错误或文件已损坏';}}}}</script></body></html>\n"
    ))
}

// -------------------------------------------------------------- SDK ----

fn sdk_method_name(req: &Value, index: usize) -> String {
    let mut name = String::new();
    for ch in s(req, "name").chars() {
        if ch.is_ascii_alphanumeric() {
            if name.is_empty() {
                name.push(ch.to_ascii_lowercase());
            } else {
                name.push(ch);
            }
        } else if !name.is_empty() && !name.ends_with('_') {
            name.push('_');
        }
    }
    let name = name.trim_matches('_').to_string();
    if name.is_empty() { format!("request_{}", index + 1) } else { name }
}

fn render_sdk_ts(snapshot: &Value) -> String {
    let requests = all_requests(snapshot);
    let mut out = String::new();
    out.push_str("// Generated by Reqora. Auth values are placeholders; fill them in your environment.\n");
    out.push_str("export const BASE_URL = (globalThis as { __REQORA_BASE_URL?: string }).__REQORA_BASE_URL ?? '';\n\n");
    out.push_str("async function request<T = unknown>(method: string, path: string, headers: Record<string, string> = {}, body?: unknown): Promise<T> {\n");
    out.push_str("  const url = /^https?:\\/\\//.test(path) ? path : `${BASE_URL}${path}`;\n");
    out.push_str("  const response = await fetch(url, {\n    method,\n    headers: { ...(body === undefined ? {} : { 'Content-Type': 'application/json' }), ...headers },\n    body: body === undefined ? undefined : JSON.stringify(body),\n  });\n");
    out.push_str("  if (!response.ok) throw new Error(`HTTP ${response.status}: ${await response.text()}`);\n  return response.json() as Promise<T>;\n}\n\n");
    // Model types.
    for model in arr(snapshot, "dataModels") {
        let name = s(model, "name");
        if name.is_empty() { continue; }
        out.push_str(&format!("export type {name} = Record<string, unknown>;\n"));
    }
    for (index, item) in requests.iter().enumerate() {
        let req = &item.request;
        let method = if s(req, "method").is_empty() { "GET" } else { s(req, "method") };
        let name = sdk_method_name(req, index);
        let url = full_url(req);
        let has_body = !matches!(s(req.get("body").unwrap_or(&Value::Null), "type"), "none" | "" | "binary");
        out.push_str(&format!("\nexport function {name}({}headers: Record<string, string> = {{}}) {{\n  return request<unknown>(\"{}\", \"{}\", headers{}, );\n}}\n",
            if has_body { "body?: unknown, " } else { "" },
            method,
            url.replace('\\', "\\\\").replace('"', "\\\""),
            if has_body { "body" } else { "" },
        ));
    }
    out
}

fn python_literal(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\'', "\\'").replace('\n', "\\n")
}

fn render_sdk_python(snapshot: &Value) -> String {
    let requests = all_requests(snapshot);
    let mut out = String::new();
    out.push_str("# Generated by Reqora. Auth values are placeholders; fill them in your environment.\n");
    out.push_str("import json\nimport os\n\nimport requests\n\n");
    out.push_str("BASE_URL = os.environ.get(\"REQORA_BASE_URL\", \"\")\n\n\n");
    out.push_str("def _request(method: str, path: str, headers=None, body=None):\n");
    out.push_str("    url = path if path.startswith((\"http://\", \"https://\")) else BASE_URL + path\n");
    out.push_str("    response = requests.request(method, url, headers=headers or {}, json=body)\n");
    out.push_str("    response.raise_for_status()\n    try:\n        return response.json()\n    except ValueError:\n        return response.text\n\n\n");
    for (index, item) in requests.iter().enumerate() {
        let req = &item.request;
        let method = if s(req, "method").is_empty() { "GET" } else { s(req, "method") };
        let name = sdk_method_name(req, index);
        let url = python_literal(&full_url(req));
        let has_body = !matches!(s(req.get("body").unwrap_or(&Value::Null), "type"), "none" | "" | "binary");
        out.push_str(&format!(
            "def {name}(headers=None{}) -> object:\n    return _request(\"{method}\", \"{url}\", headers=headers{})\n\n",
            if has_body { ", body=None" } else { "" },
            if has_body { ", body=body" } else { "" },
        ));
    }
    out
}

// -------------------------------------------------------- 测试资产 / Bruno / OpenCollection ----

fn placeholder_key(key: &str) -> String {
    let cleaned: String = key.chars().map(|ch| if ch.is_ascii_alphanumeric() || ch == '_' { ch } else { '_' }).collect();
    format!("{{{{{}}}}}", if cleaned.is_empty() { "secret".into() } else { cleaned })
}

fn build_test_assets(snapshot: &Value) -> Value {
    let requests = all_requests(snapshot);
    let variable_names: Vec<String> = environment_rows(snapshot).iter().filter_map(|row| {
        let key = s(row, "key").trim();
        if key.is_empty() { None } else { Some(key.to_string()) }
    }).collect();
    let assertions: Vec<Value> = requests.iter().flat_map(|item| arr(&item.request, "assertions").iter().cloned()).collect();
    let scripts: Vec<Value> = snapshot.get("scriptLibrary").and_then(Value::as_array).cloned().unwrap_or_default();
    json!({
        "schema": "reqora.test.v1",
        "generator": export_meta("test-assets", "1"),
        "collections": arr(snapshot, "collections").iter().map(|collection| json!({
            "name": s(collection, "name"),
            "requests": arr(collection, "items").iter().filter_map(|item| {
                item.get("url").and_then(Value::as_str)?;
                Some(json!({
                    "name": s(item, "name"),
                    "method": s(item, "method"),
                    "url": s(item, "url"),
                    "folder": s(item, "folder"),
                    "assertions": arr(item, "assertions").iter().map(|a| json!({
                        "name": s(a, "name"), "source": s(a, "source"),
                        "path": s(a, "path"), "op": s(a, "op"), "value": s(a, "value"),
                    })).collect::<Vec<_>>(),
                }))
            }).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "cases": snapshot.get("cases").cloned().unwrap_or_else(|| json!([])),
        "scenarios": snapshot.get("scenarios").cloned().unwrap_or_else(|| json!([])),
        "suites": snapshot.get("suites").cloned().unwrap_or_else(|| json!([])),
        "assertions": assertions,
        "scripts": scripts,
        "mockRules": snapshot.get("mockRules").cloned().unwrap_or_else(|| json!([])),
        "variableNames": variable_names,
        "counts": {
            "requests": requests.len(),
            "cases": arr(snapshot, "cases").len(),
            "scenarios": arr(snapshot, "scenarios").len(),
            "suites": arr(snapshot, "suites").len(),
        },
    })
}

fn bru_placeholder(key: &str) -> String {
    placeholder_key(key)
}

fn bru_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ").trim().to_string()
}

fn bru_path_part(text: &str) -> String {
    let cleaned: String = bru_line(text).chars().map(|ch| if ch == '/' || ch == '\\' || ch.is_control() { '_' } else { ch }).collect();
    let cleaned = cleaned.trim_start_matches('.').trim_start_matches('_').to_string();
    if cleaned.is_empty() { "unnamed".into() } else { cleaned }
}

fn degradation_warnings(snapshot: &Value) -> Vec<String> {
    let mut warnings: Vec<String> = Vec::new();
    let mut protocols: HashSet<String> = HashSet::new();
    let mut has_graphql = false;
    for item in all_requests(snapshot) {
        let req = &item.request;
        let protocol = s(req, "protocol");
        if !protocol.is_empty() && protocol != "http" {
            protocols.insert(protocol.to_string());
        }
        if s(req.get("body").unwrap_or(&Value::Null), "type") == "graphql" {
            has_graphql = true;
        }
        if req.get("mqtt").is_some_and(|v| !v.is_null()) {
            protocols.insert("mqtt 订阅 / 发布语义".into());
        }
        if req.get("soap").is_some_and(|v| !v.is_null()) {
            protocols.insert("SOAP 信封 / WS-Security".into());
        }
        for assertion in arr(req, "assertions") {
            let op = s(assertion, "op");
            if !["eq", "ne", "gt", "gte", "lt", "lte", "contains"].contains(&op) {
                warnings.push(format!("Reqora 特有断言运算符 {op} 在 Bruno / OpenCollection 中没有等价表达，这些断言未带走。"));
            }
            let source = s(assertion, "source");
            if source == "latency" || source == "text" {
                warnings.push(format!("断言来源 {source}（耗时 / 全文匹配）无法在目标格式表达，这些断言未带走。"));
            }
        }
    }
    if !protocols.is_empty() || has_graphql {
        let mut names: Vec<String> = protocols.into_iter().collect();
        names.sort();
        let suffix = if has_graphql { "、GraphQL query/variables 降级为普通 body" } else { "" };
        warnings.push(format!("非 HTTP 协议能力未带走：{}{suffix}。Bruno .bru 与 OpenCollection 只表达 HTTP 请求；GraphQL / gRPC / MQTT / SOAP / WS / TCP 的请求体、订阅、信封、流式语义无法表达。", names.join("、")));
    }
    warnings.push("集合级继承鉴权、环境级全局 Header、双轨断言中的脚本 test() 结果与运行历史无法在 .bru / OpenCollection 表达，未带走；鉴权值一律以 {{占位符}} 或 <redacted> 表示。".into());
    warnings.dedup();
    warnings
}

fn bru_request_file(req: &Value, seq: usize) -> String {
    let method = if s(req, "method").is_empty() { "GET".to_string() } else { s(req, "method").to_ascii_lowercase() };
    let mut blocks = Vec::new();
    blocks.push(format!("meta {{\n  name: {}\n  type: http\n  seq: {seq}\n}}", bru_line(s(req, "name"))));
    blocks.push(format!(
        "{method} {{\n  url: {}\n  body: {}\n  auth: none\n}}",
        bru_line(&full_url(req)),
        if matches!(s(req.get("body").unwrap_or(&Value::Null), "type"), "none" | "") { "none" } else { "json" },
    ));
    let header_list = header_rows(req);
    let headers: Vec<&(String, String, bool)> = header_list.iter().filter(|(key, _, _)| !key.is_empty()).collect();
    if !headers.is_empty() {
        let mut block = String::from("headers {\n");
        for (key, value, enabled) in headers {
            let value = if value.is_empty() || crate::redact::is_sensitive_name(key) { bru_placeholder(key) } else { bru_line(value) };
            block.push_str(&format!("  {}{}: {value}\n", if *enabled { "" } else { "~" }, bru_line(key)));
        }
        block.push('}');
        blocks.push(block);
    }
    let body = body_text(req);
    if !body.is_empty() {
        let mut block = String::from("body:json {\n");
        for line in body.lines() {
            block.push_str(&format!("  {line}\n"));
        }
        block.push('}');
        blocks.push(block);
    }
    let assertions = arr(req, "assertions");
    if !assertions.is_empty() {
        let mut block = String::from("assert {\n");
        for assertion in assertions {
            let source = s(assertion, "source");
            let path = match source {
                "status" => "res.status".to_string(),
                "header" => format!("res.headers.{}", bru_line(s(assertion, "path"))),
                "latency" => "res.responseTime".into(),
                _ => {
                    let p = bru_line(s(assertion, "path"));
                    if p.is_empty() { "res.body".into() } else { p }
                }
            };
            let op = if s(assertion, "op") == "ne" { "neq" } else { s(assertion, "op") };
            block.push_str(&format!("  {path}: {op} {}\n", bru_line(s(assertion, "value"))));
        }
        block.push('}');
        blocks.push(block);
    }
    for (field, block_name) in [("preScript", "script:pre-request"), ("postScript", "tests")] {
        let script = s(req, field);
        if !script.trim().is_empty() {
            let mut block = format!("{block_name} {{\n");
            for line in script.lines() {
                block.push_str(&format!("  {line}\n"));
            }
            block.push('}');
            blocks.push(block);
        }
    }
    format!("{}\n", blocks.join("\n\n"))
}

fn render_bruno(snapshot: &Value) -> String {
    let warnings = degradation_warnings(snapshot);
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let collections = arr(snapshot, "collections");
    let root_name = if collections.len() == 1 && !s(&collections[0], "name").trim().is_empty() {
        s(&collections[0], "name").trim().to_string()
    } else {
        "Reqora Export".into()
    };
    files.insert("bruno.json".into(), format!("{}\n", serde_json::to_string_pretty(&json!({
        "version": "1", "name": root_name, "type": "collection",
    })).unwrap_or_default()));
    let mut seq = 0usize;
    let mut used: HashSet<String> = HashSet::new();
    for collection in collections {
        let prefix: Vec<String> = if collections.len() == 1 {
            Vec::new()
        } else {
            vec![bru_path_part(s(collection, "name"))]
        };
        let mut folder_paths: HashSet<String> = HashSet::new();
        for request in arr(collection, "items") {
            if s(request, "url").trim().is_empty() {
                continue;
            }
            seq += 1;
            let mut parts = prefix.clone();
            parts.extend(normalize_folder_path(s(request, "folder")).split('/').filter(|p| !p.is_empty()).map(bru_path_part));
            let file_stem = parts.iter().chain(std::iter::once(&bru_path_part(s(request, "name")))).cloned().collect::<Vec<_>>().join("/");
            let mut path = format!("{file_stem}.bru");
            let mut suffix = 2usize;
            while used.contains(&path) {
                path = format!("{file_stem}-{suffix}.bru");
                suffix += 1;
            }
            used.insert(path.clone());
            files.insert(path, bru_request_file(request, seq));
            if !parts.is_empty() {
                folder_paths.insert(parts.join("/"));
            }
        }
        let mut sorted: Vec<String> = folder_paths.into_iter().collect();
        sorted.sort();
        for folder in sorted {
            let path = format!("{folder}/folder.bru");
            if used.contains(&path) { continue; }
            let name = folder.rsplit('/').next().unwrap_or(&folder);
            files.insert(path, format!("meta {{\n  name: {}\n  type: folder\n}}\n", bru_line(name)));
        }
    }
    files.insert("WARNINGS.md".into(), format!("# Reqora → Bruno 降级报告\n\n{}\n", warnings.iter().map(|line| format!("- {line}")).collect::<Vec<_>>().join("\n")));
    format!("{}\n", serde_json::to_string_pretty(&json!({
        "schema": "reqora.bruno.v1",
        "files": files,
        "warnings": warnings,
    })).unwrap_or_default())
}

fn render_opencollection(snapshot: &Value) -> String {
    let warnings = degradation_warnings(snapshot);
    let requests = all_requests(snapshot);
    let collections = arr(snapshot, "collections");
    let title = if collections.len() == 1 && !s(&collections[0], "name").trim().is_empty() {
        s(&collections[0], "name").trim().to_string()
    } else {
        "Reqora Export".into()
    };
    let request_rows: Vec<Value> = requests.iter().map(|item| {
        let req = &item.request;
        let mut row = Map::new();
        row.insert("name".into(), json!(s(req, "name")));
        let folder = [item.collection.clone(), normalize_folder_path(s(req, "folder"))].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" / ");
        if !folder.is_empty() {
            row.insert("folder".into(), json!(folder));
        }
        row.insert("method".into(), json!(if s(req, "method").is_empty() { "GET" } else { s(req, "method") }));
        row.insert("url".into(), json!(full_url(req)));
        row.insert("headers".into(), json!(header_rows(req).into_iter().map(|(key, value, enabled)| {
            let value = if value.is_empty() || crate::redact::is_sensitive_name(&key) { bru_placeholder(&key) } else { value };
            json!({ "key": key, "value": value, "enabled": enabled })
        }).collect::<Vec<_>>()));
        let body = body_text(req);
        if !body.is_empty() {
            row.insert("body".into(), json!(body));
        }
        let assertions = arr(req, "assertions");
        if !assertions.is_empty() {
            row.insert("assertions".into(), json!(assertions.iter().map(|a| json!({
                "name": s(a, "name"), "source": s(a, "source"), "path": s(a, "path"), "op": s(a, "op"), "value": s(a, "value"),
            })).collect::<Vec<_>>()));
        }
        for (field, key) in [("preScript", "preScript"), ("postScript", "postScript")] {
            if !s(req, field).is_empty() {
                row.insert(key.into(), json!(s(req, field)));
            }
        }
        Value::Object(row)
    }).collect();
    let variables: Vec<Value> = environment_rows(snapshot).iter().filter(|row| !s(row, "key").is_empty()).map(|row| json!({
        "key": s(row, "key"),
        "value": bru_placeholder(s(row, "key")),
        "secret": row_secret(row),
    })).collect();
    let warning_rows: Vec<Value> = warnings.iter().enumerate().map(|(index, message)| json!({
        "code": format!("DEGRADE-{}", index + 1),
        "message": message,
    })).collect();
    to_yaml(&json!({
        "opencollection": "1.0.0",
        "info": {
            "name": title,
            "summary": "由 Reqora 导出；warnings[] 列出未带走的降级项",
            "x-reqora-export": export_meta("opencollection", "1.0.0"),
        },
        "variables": variables,
        "requests": request_rows,
        "warnings": warning_rows,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snapshot() -> Value {
        json!({
            "collections": [{
                "id": "c1", "name": "商城", "items": [
                    {
                        "id": "r1", "name": "登录", "method": "POST", "url": "https://api.test/login",
                        "folder": "用户", "headers": [
                            { "id": "h1", "key": "Authorization", "value": "Bearer secret-token-value", "enabled": true },
                            { "id": "h2", "key": "Accept", "value": "application/json", "enabled": true }
                        ],
                        "query": [], "body": { "type": "json", "content": "{\"user\":\"a\"}" },
                        "auth": { "type": "bearer", "token": "secret-token-value" },
                    },
                    {
                        "id": "r2", "name": "列表", "method": "GET", "url": "https://api.test/items/:id",
                        "headers": [], "query": [{ "id": "q1", "key": "page", "value": "1", "enabled": true }],
                        "body": { "type": "none" }, "auth": { "type": "none" },
                    }
                ]
            }],
            "environments": [{ "id": "e1", "name": "开发", "variables": [
                { "id": "v1", "key": "BASE", "value": "https://api.test", "enabled": true, "secret": false },
                { "id": "v2", "key": "TOKEN", "value": "s3cr3t", "enabled": true, "secret": true },
            ]}],
            "activeEnvironmentId": "e1",
            "dataModels": [{ "id": "m1", "name": "用户", "schemaText": "{\"type\":\"object\"}" }],
        })
    }

    #[test]
    fn registry_has_21_formats_in_11_families() {
        assert_eq!(EXPORT_FORMAT_GROUPS.len(), 11);
        assert_eq!(EXPORT_FORMATS.len(), 21);
        assert_eq!(EXPORT_FORMATS.iter().filter(|spec| spec.family == ExportFamily::Openapi).count(), 4);
        assert_eq!(EXPORT_FORMATS.iter().filter(|spec| spec.encrypted).count(), 1);
        let all_ids: HashSet<&str> = EXPORT_FORMATS.iter().map(|spec| spec.id).collect();
        assert_eq!(all_ids.len(), 21);
    }

    #[test]
    fn yaml_round_trips_nested_openapi_documents() {
        let original = json!({
            "openapi": "3.0.3",
            "info": { "title": "Demo", "version": "1.0.0" },
            "paths": {
                "/items/{id}": { "get": { "summary": "Get item", "parameters": [
                    { "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }
                ] } }
            }
        });
        let yaml = to_yaml(&original);
        let parsed = parse_yaml(&yaml).expect("yaml parses");
        assert_eq!(parsed["openapi"], "3.0.3");
        assert_eq!(parsed["paths"]["/items/{id}"]["get"]["parameters"][0]["name"], "id");
        assert_eq!(parsed["paths"]["/items/{id}"]["get"]["parameters"][0]["required"], true);
    }

    #[test]
    fn yaml_round_trips_quoted_keys_and_escaped_strings() {
        let doc = json!({
            "a\"b": "value",
            "quote\"\\slash": "line 1\nline 2",
            "emoji🙂": "中文：\"quoted\"\\tail",
            "nested": {
                "key with: colon": ["", "null", "true", "42", "a\"b"]
            }
        });
        let yaml = to_yaml(&doc);
        assert_eq!(parse_yaml(&yaml).expect("special characters must round-trip"), doc);
    }

    #[test]
    fn yaml_block_scalar_preserves_hash_blank_lines_tabs_and_comments() {
        let text = "description: |\n  # Heading\n\n  second\tline\nnext: 1 # numeric comment\n";
        let parsed = parse_yaml(text).expect("yaml parses");
        assert_eq!(parsed["description"], "# Heading\n\nsecond\tline");
        assert_eq!(parsed["next"], 1);
    }

    #[test]
    fn yaml_folded_blocks_and_flow_trailing_commas_preserve_data() {
        let parsed = parse_yaml(
            "message: >\n  first\n  continued\n\n  paragraph\n    indented\n  final\n\
             values: [\"line\\nbreak\", 'it''s', 2,]\n\
             map: {a: 1, \"quoted: key\": \"value\",}\n",
        )
        .expect("yaml parses");
        assert_eq!(
            parsed["message"],
            "first continued\nparagraph\n  indented\nfinal"
        );
        assert_eq!(parsed["values"], json!(["line\nbreak", "it's", 2]));
        assert_eq!(parsed["map"], json!({"a": 1, "quoted: key": "value"}));
        let eof = parse_yaml("message: >\n  first\n  final\n").expect("yaml parses");
        assert_eq!(eof["message"], "first final\n");
    }

    #[test]
    fn yaml_strip_chomping_unclosed_quotes_and_bom_are_safe() {
        let parsed = parse_yaml("a: |-\n  one\n  two\nb: >-\n  x\n  y\n")
            .expect("strip chomping must parse");
        assert_eq!(parsed["a"], "one\ntwo");
        assert_eq!(parsed["b"], "x y");
        assert_eq!(
            parse_yaml("a: | # comment\n  one").expect("commented block header")["a"],
            "one"
        );
        assert!(parse_yaml("a: \"unterminated\n").is_err());
        assert!(parse_yaml("a: 'unterminated\n").is_err());

        let with_bom = parse_yaml("\u{feff}openapi: 3.0.3\npaths: {}\n")
            .expect("UTF-8 BOM must not become part of the first key");
        assert_eq!(with_bom["openapi"], "3.0.3");
    }

    #[test]
    fn format_detection_covers_all_import_formats() {
        assert_eq!(detect_format("{\"info\":{\"name\":\"c\",\"schema\":\"https://schema.getpostman.com/json/collection/v2.1.0/collection.json\"},\"item\":[]}"), "postman");
        assert_eq!(detect_format("{\"openapi\":\"3.0.3\",\"paths\":{}}"), "openapi");
        assert_eq!(detect_format("openapi: 3.0.3\ninfo:\n  title: Demo\n"), "openapi");
        assert_eq!(detect_format("{\"log\":{\"entries\":[]}}"), "har");
        let insomnia = json!({ "_type": "export", "__export_format": 4, "resources": [] });
        assert_eq!(detect_format(&insomnia.to_string()), "insomnia");
        assert_eq!(detect_format("curl -X POST https://api.test/a -d 'x=1'"), "unknown");
        assert_eq!(detect_format("GET https://api.test/a\nX-Test: 1\n"), "unknown");
        assert_eq!(detect_format("### list\nGET https://api.test/a\n"), "http");
        assert_eq!(detect_format("schema: reqora.test.v1\ncases: []\n"), "test-assets");
        assert_eq!(detect_format("meta {\n  name: login\n}\nget {\n  url: https://api.test/x\n}\n"), "bruno");
    }

    #[test]
    fn preview_and_import_curl_uses_actual_parser() {
        let preview = preview_import("curl -X POST 'https://api.test/login?x=1' -H 'Content-Type: application/json' -d '{\"ok\":true}'");
        assert_eq!(preview.format, "curl");
        assert!(preview.error.is_none(), "{:?}", preview.error);
        assert_eq!(preview.request_count, 1);
        assert_eq!(preview.collection_names, vec!["cURL 导入"]);
    }

    #[test]
    fn preview_rejects_zip_and_empty_content() {
        assert!(preview_import("   ").error.is_some());
        assert!(preview_import("PK\u{3}\u{4}zip-bytes").error.is_some());
    }

    #[test]
    fn postman_environment_and_openapi_preview_report_metadata() {
        let env = r#"{"name":"Prod","values":[{"key":"baseUrl","value":"https://p.test","enabled":true},{"key":"token","value":"x","enabled":true,"type":"secret"}]}"#;
        assert_eq!(detect_format(env), "postman-env");
        let preview = preview_import(env);
        assert_eq!(preview.format, "postman-env");
        assert_eq!(preview.environment_names, vec!["Prod"]);
        assert_eq!(preview.variable_names, vec!["baseUrl", "token"]);

        let spec = r#"{"openapi":"3.0.3","info":{"title":"Demo","version":"1"},"components":{"schemas":{"User":{"type":"object"}}},"paths":{"/users/{id}":{"get":{"summary":"Get user","parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"}}]}}}}"#;
        let preview = preview_import(spec);
        assert_eq!(preview.format, "openapi");
        assert_eq!(preview.collection_names, vec!["Demo"]);
        assert_eq!(preview.request_count, 1);
        assert_eq!(preview.model_names, vec!["User"]);
    }

    #[test]
    fn import_into_existing_collection_overwrites_same_identity() {
        let snapshot = json!({
            "collections": [{ "id": "c1", "name": "目标", "items": [{
                "id": "orig", "name": "旧接口", "method": "GET", "url": "https://api.test/items/{id}",
                "folder": "用户", "preScript": "local-script", "headers": [], "query": [],
            }] }],
            "environments": [{ "id": "e1", "name": "Prod", "variables": [
                { "id": "v1", "key": "BASE", "value": "local", "enabled": true, "secret": false }
            ] }],
            "dataModels": [],
        });
        let content = r#"{"openapi":"3.0.3","info":{"title":"Demo","version":"1"},"servers":[{"url":"https://api.test"}],"paths":{"/items/{id}":{"get":{"summary":"新名称","tags":["用户"]}}}}"#;
        let parsed = parse_import(content, "openapi").expect("parse");
        let mut target = ImportTarget::new();
        target.collection_id = Some("c1".into());
        let (next, summary) = apply_import(&snapshot, &parsed, &target, "openapi");
        assert_eq!(summary.added_requests, 0);
        assert_eq!(summary.overwritten_requests, 1);
        assert_eq!(next["collections"][0]["items"].as_array().unwrap().len(), 1);
        assert_eq!(next["collections"][0]["items"][0]["name"], "新名称");
        assert_eq!(next["collections"][0]["items"][0]["id"], "orig");
        assert_eq!(next["collections"][0]["items"][0]["preScript"], "local-script");
    }

    #[test]
    fn import_creates_new_collection_with_folder_modes_and_merges_envs() {
        let snapshot = json!({
            "collections": [{ "id": "c1", "name": "目标", "items": [] }],
            "environments": [{ "id": "e1", "name": "Prod", "variables": [
                { "id": "v1", "key": "BASE", "value": "local", "enabled": true, "secret": false }
            ] }],
            "dataModels": [],
        });
        let env = r#"{"name":"Prod","values":[{"key":"BASE","value":"remote"},{"key":"NEW","value":"added"}]}"#;
        let parsed = parse_import(env, "postman-env").expect("parse");
        let mut target = ImportTarget::new();
        target.folder_mode = "prefix".into();
        target.folder = "imported".into();
        let (next, summary) = apply_import(&snapshot, &parsed, &target, "postman-env");
        assert_eq!(summary.added_environments, 0);
        assert_eq!(summary.merged_environments, 1);
        let envs = next["environments"].as_array().unwrap();
        assert_eq!(envs.len(), 1);
        let vars = envs[0]["variables"].as_array().unwrap();
        assert_eq!(vars[0]["value"], "local");
        assert_eq!(vars.len(), 2);
        assert_eq!(vars[1]["key"], "NEW");

        let parsed_openapi = parse_import(r#"{"openapi":"3.0.3","info":{"title":"Fresh","version":"1"},"paths":{"/a":{"get":{"summary":"A","tags":["T"]}}}}"#, "openapi").unwrap();
        let mut target2 = ImportTarget::new();
        target2.folder_mode = "prefix".into();
        target2.folder = "inbox".into();
        target2.preserve_source_folders = true;
        let (next2, summary2) = apply_import(&snapshot, &parsed_openapi, &target2, "openapi");
        assert_eq!(summary2.added_requests, 1);
        let cols = next2["collections"].as_array().unwrap();
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[1]["name"], "Fresh");
        assert_eq!(cols[1]["items"][0]["folder"], "inbox/T");
    }

    #[test]
    fn canonical_url_ignores_query_and_normalizes_path_variables() {
        assert_eq!(
            canonical_request_url("HTTPS://API.Test/Items/:id?token=1#frag"),
            "https://api.test/Items/{id}"
        );
        assert_eq!(canonical_request_url("https://{{host}}/a/:id"), "https://{{host}}/a/{id}");
    }

    #[test]
    fn render_export_redacts_secrets_for_every_format() {
        let snap = sample_snapshot();
        for spec in EXPORT_FORMATS {
            let password = if spec.encrypted { Some("pw-123456") } else { None };
            let text = render_export(&snap, spec.id, password).unwrap_or_else(|error| panic!("{}: {error}", spec.id));
            assert!(!text.contains("s3cr3t"), "{} leaked env secret", spec.id);
            assert!(!text.contains("secret-token-value"), "{} leaked auth token", spec.id);
        }
    }

    #[test]
    fn encrypted_docsite_requires_password_and_decrypts_with_ring() {
        assert!(render_export(&sample_snapshot(), "docsite-encrypted", None).is_err());
        assert!(render_export(&sample_snapshot(), "docsite-encrypted", Some("")).is_err());
        let text = render_export(&sample_snapshot(), "docsite-encrypted", Some("pw-123456")).expect("encrypted");
        assert!(text.contains("crypto.subtle"));
        assert!(!text.contains("登录"));
        // Verify the payload really decrypts with the same PBKDF2/AES-GCM parameters.
        use base64::Engine as _;
        let marker = "<script id=\"payload\" type=\"application/octet-stream\">";
        let start = text.find(marker).unwrap() + marker.len();
        let end = text[start..].find("</script>").unwrap() + start;
        let bytes = base64::engine::general_purpose::STANDARD.decode(&text[start..end]).unwrap();
        assert!(bytes.len() > 28);
        let mut key = [0u8; 32];
        ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, std::num::NonZeroU32::new(200_000).unwrap(), &bytes[..16], b"pw-123456", &mut key);
        let mut iv = [0u8; 12];
        iv.copy_from_slice(&bytes[16..28]);
        let key = ring::aead::LessSafeKey::new(ring::aead::UnboundKey::new(&ring::aead::AES_256_GCM, &key).unwrap());
        let mut data = bytes[28..].to_vec();
        let plain = key.open_in_place(ring::aead::Nonce::assume_unique_for_key(iv), ring::aead::Aad::empty(), &mut data).unwrap();
        let html = String::from_utf8_lossy(plain);
        assert!(html.contains("登录"));
    }

    #[test]
    fn openapi_export_has_real_paths_and_models() {
        let text = render_export(&sample_snapshot(), "openapi-303-json", None).unwrap();
        let doc: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(doc["openapi"], "3.0.3");
        assert!(doc["paths"]["/login"]["post"].is_object());
        assert_eq!(doc["components"]["schemas"]["用户"]["type"], "object");
    }

    #[test]
    fn postman_and_curl_use_placeholder_auth() {
        let postman: Value = serde_json::from_str(&render_export(&sample_snapshot(), "postman-v21", None).unwrap()).unwrap();
        let tree = &postman["item"];
        let login = tree.as_array().unwrap().iter().find(|item| item["name"] == "用户").unwrap();
        let req = &login["item"][0]["request"];
        assert_eq!(req["auth"]["type"], "bearer");
        let curl = render_export(&sample_snapshot(), "curl", None).unwrap();
        assert!(curl.contains("curl -X POST https://api.test/login"), "{curl}");
        assert!(curl.contains("{{token}}"), "{curl}");
    }

    #[test]
    fn postman_round_trips_digest_auth_without_exporting_credentials() {
        let mut snap = sample_snapshot();
        snap["collections"][0]["items"][0]["auth"] = json!({
            "type": "digest",
            "username": "alice",
            "password": "digest-password",
        });
        let exported = render_export(&snap, "postman-v21", None).unwrap();
        assert!(!exported.contains("digest-password"));
        let postman: Value = serde_json::from_str(&exported).unwrap();
        let login = postman["item"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["name"] == "用户")
            .unwrap();
        assert_eq!(login["item"][0]["request"]["auth"]["type"], "digest");
        let imported = parse_import(&exported, "postman").unwrap();
        assert_eq!(imported.collections[0]["items"][0]["auth"]["type"], "digest");
        assert_eq!(
            imported.collections[0]["items"][0]["auth"]["password"],
            "{{password}}"
        );
    }

    #[test]
    fn markdown_docsite_and_sdk_include_requests() {
        let md = render_export(&sample_snapshot(), "markdown", None).unwrap();
        assert!(md.contains("POST https://api.test/login"));
        assert!(md.contains("#### 请求体"));
        let html = render_export(&sample_snapshot(), "docsite", None).unwrap();
        assert!(html.contains("在线调试"));
        assert!(html.contains("登录"));
        let ts = render_export(&sample_snapshot(), "sdk-ts", None).unwrap();
        assert!(ts.contains("export function"));
        let py = render_export(&sample_snapshot(), "sdk-python", None).unwrap();
        assert!(py.contains("def "));
    }

    #[test]
    fn bruno_and_opencollection_include_degradation_warnings() {
        let bruno: Value = serde_json::from_str(&render_export(&sample_snapshot(), "bruno-collection", None).unwrap()).unwrap();
        assert_eq!(bruno["schema"], "reqora.bruno.v1");
        assert!(bruno["files"].as_object().unwrap().keys().any(|path| path.ends_with(".bru")));
        assert!(!bruno["warnings"].as_array().unwrap().is_empty());
        let yaml = render_export(&sample_snapshot(), "opencollection-v1", None).unwrap();
        let parsed = parse_yaml(&yaml).unwrap();
        assert_eq!(parsed["opencollection"], "1.0.0");
        assert!(parsed["requests"].as_array().is_some_and(|rows| rows.len() == 2));
        assert!(parsed["warnings"].as_array().is_some_and(|rows| !rows.is_empty()));
    }

    #[test]
    fn http_file_and_har_and_insomnia_parsers_produce_requests() {
        let http = parse_import("### login\nPOST https://api.test/login\nContent-Type: application/json\n\n{\"a\":1}\n", "http").unwrap();
        assert_eq!(http.collections[0]["items"][0]["method"], "POST");
        assert_eq!(http.collections[0]["items"][0]["name"], "login");
        assert_eq!(http.collections[0]["items"][0]["body"]["type"], "json");

        let har = parse_import(r#"{"log":{"entries":[{"request":{"method":"GET","url":"https://api.test/x?page=2","headers":[{"name":"X-A","value":"1"}],"postData":{"mimeType":"application/json","text":"{\"ok\":true}"}}}]}}"#, "har").unwrap();
        assert_eq!(har.collections[0]["items"].as_array().unwrap().len(), 1);
        assert_eq!(har.collections[0]["items"][0]["query"][0]["key"], "page");

        let sleepless = json!({
            "_type": "export", "__export_format": 4,
            "resources": [
                {"_id": "wrk", "_type": "workspace", "name": "Demo"},
                {"_id": "g1", "_type": "request_group", "parentId": "wrk", "name": "Auth"},
                {"_id": "r1", "_type": "request", "parentId": "g1", "name": "Login", "method": "POST", "url": "https://api.test/login", "headers": [{"name": "Accept", "value": "application/json"}]}
            ]
        });
        let parsed = parse_import(&sleepless.to_string(), "insomnia").unwrap();
        assert_eq!(parsed.collections[0]["name"], "Demo");
        assert_eq!(parsed.collections[0]["items"][0]["folder"], "Auth");
    }

    #[test]
    fn httpie_raw_json_and_hurl_response_separator_parse_without_dead_branches() {
        let httpie = parse_import(
            "http https://api.test/users X-A:1 count:=3 active:=true name:=\"Ada\"",
            "httpie",
        ).unwrap();
        let item = &httpie.collections[0]["items"][0];
        assert_eq!(item["body"]["type"], "json");
        assert_eq!(serde_json::from_str::<Value>(item["body"]["content"].as_str().unwrap()).unwrap(),
            json!({"count": 3, "active": true, "name": "Ada"}));
        assert_eq!(item["headers"].as_array().unwrap().len(), 1);

        let hurl = parse_import(
            "POST https://api.test/echo\nContent-Type: application/json\nHTTP/1.1 200 OK\nContent-Type: text/plain\n",
            "hurl",
        ).unwrap();
        let headers = hurl.collections[0]["items"][0]["headers"].as_array().unwrap();
        assert_eq!(headers.len(), 1);
        assert_eq!(headers[0]["key"], "Content-Type");
    }

    #[test]
    fn postman_tree_deduplicates_folder_heads() {
        let mut snap = sample_snapshot();
        let mut duplicate = snap["collections"][0]["items"][0].clone();
        duplicate["name"] = "登录副本".into();
        snap["collections"][0]["items"].as_array_mut().unwrap().push(duplicate);
        let text = render_export(&snap, "postman-v21", None).unwrap();
        let doc: Value = serde_json::from_str(&text).unwrap();
        let items = doc["item"].as_array().unwrap();
        assert_eq!(items.len(), 2, "root has the root-level request plus the 用户 folder");
        let folder = items.iter().find(|item| item["name"] == "用户").unwrap();
        assert_eq!(folder["item"].as_array().unwrap().len(), 2);
    }
}
