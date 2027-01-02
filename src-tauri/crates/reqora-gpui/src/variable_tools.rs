//! Pure `{{variable}}` autocomplete helpers aligned with Web `VariableInput`
//! (`src/lib/variables.ts`, `src/lib/template.ts`, `src/lib/dynamic.ts`).

use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariableSource { Global, Folder, Collection, Environment, Data, Local, Path, Dynamic }

impl VariableSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Global => "全局变量",
            Self::Folder => "文件夹变量",
            Self::Collection => "集合变量",
            Self::Environment => "环境变量",
            Self::Data => "数据 / 迭代变量",
            Self::Local => "本地 / 会话变量",
            Self::Path => "路径参数",
            Self::Dynamic => "动态变量",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Folder => "folder",
            Self::Collection => "collection",
            Self::Environment => "environment",
            Self::Data => "data",
            Self::Local => "local",
            Self::Path => "path",
            Self::Dynamic => "dynamic",
        }
    }
    /// Lowest → highest precedence. Path/dynamic are display-only.
    pub fn rank(self) -> u8 {
        match self {
            Self::Global => 0,
            Self::Folder => 1,
            Self::Collection => 2,
            Self::Environment => 3,
            Self::Data => 4,
            Self::Local => 5,
            Self::Path => 6,
            Self::Dynamic => 7,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariablePreview {
    pub key: String,
    pub value: String,
    pub source: VariableSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableSuggestion {
    pub key: String,
    pub insert: String,
    pub source: VariableSource,
    pub value: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionTrigger {
    pub start: usize,
    pub end: usize,
    pub query: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKeyAction { None, Next, Prev, Accept, Dismiss }

const DYNAMIC_CATALOG: &[(&str, &str, Option<&str>)] = &[
    ("$timestamp", "秒级 Unix 时间戳", None),
    ("$timestampMs", "毫秒级 Unix 时间戳", None),
    ("$isoDate", "ISO 8601 日期时间（UTC）", None),
    ("$date", "YYYY-MM-DD", None),
    ("$time", "HH:mm:ss", None),
    ("$randomInt", "随机整数（默认 0–100）", None),
    ("$randomInt(1,100)", "指定范围内的随机整数", None),
    ("$randomFloat", "随机浮点数，两位小数", None),
    ("$boolean", "true 或 false", None),
    ("$string", "随机字母串（默认 8 位）", None),
    ("$cname", "随机中文姓名", None),
    ("$name", "随机英文姓名", None),
    ("$email", "随机邮箱", None),
    ("$phone", "随机手机号", None),
    ("$idCard", "随机身份证号", None),
    ("$ip", "随机 IPv4 地址", None),
    ("$url", "随机 URL", None),
    ("$guid", "随机 UUID v4", None),
    ("$uuid", "随机 UUID v4（$guid 别名）", None),
    ("$province", "随机省级行政区", None),
    ("$city", "随机城市", None),
    ("$ctitle", "随机中文标题", None),
    ("$cparagraph", "随机中文段落", None),
    ("$isoTimestamp", "当前 UTC ISO 时间戳", Some("通用")),
    ("$randomUUID", "随机 36 位 UUID", Some("通用")),
    ("$randomAlphaNumeric", "随机字母或数字字符", Some("文本 / 数字 / 颜色")),
    ("$randomBoolean", "随机 true / false", Some("文本 / 数字 / 颜色")),
    ("$randomColor", "随机颜色名", Some("文本 / 数字 / 颜色")),
    ("$randomHexColor", "随机十六进制颜色值", Some("文本 / 数字 / 颜色")),
    ("$randomAbbreviation", "随机缩写（SQL、JSON…）", Some("文本 / 数字 / 颜色")),
    ("$randomIP", "随机 IPv4 地址", Some("网络与 IP")),
    ("$randomIPV6", "随机 IPv6 地址", Some("网络与 IP")),
    ("$randomMACAddress", "随机 MAC 地址", Some("网络与 IP")),
    ("$randomPassword", "随机 15 位字母数字密码", Some("网络与 IP")),
    ("$randomLocale", "随机两位语言代码（ISO 639-1）", Some("网络与 IP")),
    ("$randomUserAgent", "随机 User-Agent", Some("网络与 IP")),
    ("$randomProtocol", "随机 http / https", Some("网络与 IP")),
    ("$randomSemver", "随机语义化版本号", Some("网络与 IP")),
    ("$randomFirstName", "随机英文名", Some("姓名")),
    ("$randomLastName", "随机英文姓", Some("姓名")),
    ("$randomFullName", "随机英文姓名", Some("姓名")),
    ("$randomNamePrefix", "随机姓名前缀（Dr.、Ms.…）", Some("姓名")),
    ("$randomNameSuffix", "随机姓名后缀（I、MD…）", Some("姓名")),
    ("$randomJobArea", "随机工作领域", Some("职业")),
    ("$randomJobDescriptor", "随机职位修饰词", Some("职业")),
    ("$randomJobTitle", "随机职位名称", Some("职业")),
    ("$randomJobType", "随机职位类型", Some("职业")),
    ("$randomPhoneNumber", "随机十位电话号码", Some("电话 / 地址 / 位置")),
    ("$randomPhoneNumberExt", "随机带区号的电话号码", Some("电话 / 地址 / 位置")),
    ("$randomCity", "随机城市名", Some("电话 / 地址 / 位置")),
    ("$randomStreetName", "随机街道名", Some("电话 / 地址 / 位置")),
    ("$randomStreetAddress", "随机街道地址", Some("电话 / 地址 / 位置")),
    ("$randomCountry", "随机国家", Some("电话 / 地址 / 位置")),
    ("$randomCountryCode", "随机两位国家代码（ISO 3166-1）", Some("电话 / 地址 / 位置")),
    ("$randomLatitude", "随机纬度", Some("电话 / 地址 / 位置")),
    ("$randomLongitude", "随机经度", Some("电话 / 地址 / 位置")),
    ("$randomAvatarImage", "随机头像 URL", Some("图片")),
    ("$randomImageUrl", "随机图片 URL", Some("图片")),
    ("$randomAbstractImage", "随机抽象图片 URL", Some("图片")),
    ("$randomAnimalsImage", "随机动物图片 URL", Some("图片")),
    ("$randomBusinessImage", "随机商务图片 URL", Some("图片")),
    ("$randomCatsImage", "随机猫咪图片 URL", Some("图片")),
    ("$randomCityImage", "随机城市图片 URL", Some("图片")),
    ("$randomFoodImage", "随机食物图片 URL", Some("图片")),
    ("$randomNightlifeImage", "随机夜景图片 URL", Some("图片")),
    ("$randomFashionImage", "随机时尚图片 URL", Some("图片")),
    ("$randomPeopleImage", "随机人物图片 URL", Some("图片")),
    ("$randomNatureImage", "随机自然图片 URL", Some("图片")),
    ("$randomSportsImage", "随机运动图片 URL", Some("图片")),
    ("$randomTransportImage", "随机交通图片 URL", Some("图片")),
    ("$randomImageDataUri", "随机图片 data URI", Some("图片")),
    ("$randomBankAccount", "随机 8 位银行账号", Some("金融")),
    ("$randomBankAccountName", "随机银行账户名称", Some("金融")),
    ("$randomCreditCardMask", "随机四位信用卡掩码", Some("金融")),
    ("$randomBankAccountBic", "随机 BIC 银行识别码", Some("金融")),
    ("$randomBankAccountIban", "随机 IBAN 国际银行账号", Some("金融")),
    ("$randomTransactionType", "随机交易类型", Some("金融")),
    ("$randomCurrencyCode", "随机三位货币代码（ISO 4217）", Some("金融")),
    ("$randomCurrencyName", "随机货币名称", Some("金融")),
    ("$randomCurrencySymbol", "随机货币符号", Some("金融")),
    ("$randomBitcoin", "随机比特币地址", Some("金融")),
    ("$randomCompanyName", "随机公司名", Some("商业")),
    ("$randomCompanySuffix", "随机公司后缀", Some("商业")),
    ("$randomBs", "随机商业话术", Some("商业")),
    ("$randomBsAdjective", "随机商业形容词", Some("商业")),
    ("$randomBsBuzz", "随机商业流行词", Some("商业")),
    ("$randomBsNoun", "随机商业名词", Some("商业")),
    ("$randomCatchPhrase", "随机广告语", Some("广告语")),
    ("$randomCatchPhraseAdjective", "随机广告语形容词", Some("广告语")),
    ("$randomCatchPhraseDescriptor", "随机广告语描述词", Some("广告语")),
    ("$randomCatchPhraseNoun", "随机广告语名词", Some("广告语")),
    ("$randomDatabaseColumn", "随机数据库列名", Some("数据库")),
    ("$randomDatabaseType", "随机数据库字段类型", Some("数据库")),
    ("$randomDatabaseCollation", "随机数据库排序规则", Some("数据库")),
    ("$randomDatabaseEngine", "随机数据库引擎", Some("数据库")),
    ("$randomDateFuture", "未来随机日期（ISO 8601）", Some("日期")),
    ("$randomDatePast", "过去随机日期（ISO 8601）", Some("日期")),
    ("$randomDateRecent", "近期随机日期（ISO 8601）", Some("日期")),
    ("$randomWeekday", "随机星期", Some("日期")),
    ("$randomMonth", "随机月份", Some("日期")),
    ("$randomDomainName", "随机域名", Some("域名 / 邮箱 / 用户名")),
    ("$randomDomainSuffix", "随机域名后缀", Some("域名 / 邮箱 / 用户名")),
    ("$randomDomainWord", "随机域名主体", Some("域名 / 邮箱 / 用户名")),
    ("$randomEmail", "随机邮箱地址", Some("域名 / 邮箱 / 用户名")),
    ("$randomExampleEmail", "example 域名的随机邮箱", Some("域名 / 邮箱 / 用户名")),
    ("$randomUserName", "随机用户名", Some("域名 / 邮箱 / 用户名")),
    ("$randomUrl", "随机 URL", Some("域名 / 邮箱 / 用户名")),
    ("$randomFileName", "随机文件名", Some("文件与目录")),
    ("$randomFileType", "随机文件类型", Some("文件与目录")),
    ("$randomFileExt", "随机文件扩展名", Some("文件与目录")),
    ("$randomCommonFileName", "随机常见文件名", Some("文件与目录")),
    ("$randomCommonFileType", "随机常见文件类型", Some("文件与目录")),
    ("$randomCommonFileExt", "随机常见扩展名", Some("文件与目录")),
    ("$randomFilePath", "随机文件路径", Some("文件与目录")),
    ("$randomDirectoryPath", "随机目录路径", Some("文件与目录")),
    ("$randomMimeType", "随机 MIME 类型", Some("文件与目录")),
    ("$randomPrice", "0.00–1000.00 随机价格", Some("零售")),
    ("$randomProduct", "随机商品", Some("零售")),
    ("$randomProductAdjective", "随机商品形容词", Some("零售")),
    ("$randomProductMaterial", "随机商品材质", Some("零售")),
    ("$randomProductName", "随机商品名称", Some("零售")),
    ("$randomDepartment", "随机商品品类", Some("零售")),
    ("$randomNoun", "随机名词", Some("语法")),
    ("$randomVerb", "随机动词", Some("语法")),
    ("$randomIngverb", "随机动名词", Some("语法")),
    ("$randomAdjective", "随机形容词", Some("语法")),
    ("$randomWord", "随机单词", Some("语法")),
    ("$randomWords", "若干随机单词", Some("语法")),
    ("$randomPhrase", "随机短句", Some("语法")),
    ("$randomLoremWord", "随机 lorem 单词", Some("Lorem ipsum")),
    ("$randomLoremWords", "若干 lorem 单词", Some("Lorem ipsum")),
    ("$randomLoremSentence", "随机 lorem 句子", Some("Lorem ipsum")),
    ("$randomLoremSentences", "2–6 句 lorem 文本", Some("Lorem ipsum")),
    ("$randomLoremParagraph", "随机 lorem 段落", Some("Lorem ipsum")),
    ("$randomLoremParagraphs", "3 段 lorem 文本", Some("Lorem ipsum")),
    ("$randomLoremText", "随机长度 lorem 文本", Some("Lorem ipsum")),
    ("$randomLoremSlug", "随机 lorem URL slug", Some("Lorem ipsum")),
    ("$randomLoremLines", "1–5 行 lorem 文本", Some("Lorem ipsum")),
];

pub fn detect_trigger(value: &str, caret: usize) -> Option<CompletionTrigger> {
    let mut caret = caret.min(value.len());
    while caret > 0 && !value.is_char_boundary(caret) {
        caret -= 1;
    }
    let before = &value[..caret];
    let open = before.rfind("{{")?;
    let query = &before[open + 2..];
    if query.contains(['{', '}']) {
        return None;
    }
    Some(CompletionTrigger { start: open, end: caret, query: query.to_string() })
}

fn path_variable_keys(url: &str) -> Vec<String> {
    let bytes = url.as_bytes();
    let end = url.find(['?', '#']).unwrap_or(bytes.len());
    let start = match url.find("://") {
        Some(scheme) => {
            let authority = scheme + 3;
            if authority >= end {
                end
            } else {
                url[authority..end].find('/').map(|slash| authority + slash).unwrap_or(end)
            }
        }
        None => 0,
    };
    if start >= end {
        return Vec::new();
    }
    let mut masked = bytes.to_vec();
    let mut cursor = 0usize;
    while cursor + 1 < masked.len() {
        if masked[cursor] == b'{'
            && masked[cursor + 1] == b'{'
            && let Some(close) = url[cursor + 2..].find("}}")
        {
            let end_index = cursor + 2 + close + 2;
            for byte in &mut masked[cursor..end_index] {
                *byte = 0;
            }
            cursor = end_index;
            continue;
        }
        cursor += 1;
    }
    let mut keys = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut index = start;
    while index < end {
        let marker = masked[index];
        if (marker == b':' || marker == b'{') && index + 1 < end {
            let name_start = index + 1;
            let first = masked[name_start];
            if first.is_ascii_alphabetic() || first == b'_' || first == b'$' {
                let mut name_end = name_start + 1;
                while name_end < end {
                    let byte = masked[name_end];
                    if byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte == b'-' {
                        name_end += 1;
                    } else {
                        break;
                    }
                }
                if marker == b'{' {
                    if name_end < end && masked[name_end] == b'}' {
                        let key = &url[name_start..name_end];
                        if seen.insert(key.to_string()) {
                            keys.push(key.to_string());
                        }
                        index = name_end + 1;
                        continue;
                    }
                } else {
                    let key = &url[name_start..name_end];
                    if seen.insert(key.to_string()) {
                        keys.push(key.to_string());
                    }
                    index = name_end;
                    continue;
                }
            }
        }
        index += 1;
    }
    keys
}

pub fn collect_scoped_variable_suggestions(
    scopes: &[VariablePreview],
    url: &str,
) -> Vec<VariableSuggestion> {
    let mut out = Vec::new();
    let mut taken: HashSet<String> = HashSet::new();
    let mut ordered: Vec<&VariablePreview> = scopes.iter().collect();
    // Highest precedence first; stable so equal-rank insertion order survives.
    ordered.sort_by_key(|preview| std::cmp::Reverse(preview.source.rank()));
    for preview in ordered {
        let key = preview.key.trim();
        if key.is_empty() || !taken.insert(key.to_string()) {
            continue;
        }
        out.push(VariableSuggestion {
            key: key.to_string(),
            insert: format!("{{{{{key}}}}}"),
            source: preview.source,
            value: Some(preview.value.clone()),
            detail: Some(preview.source.label().to_string()),
        });
    }
    for key in path_variable_keys(url) {
        if !taken.insert(key.clone()) {
            continue;
        }
        out.push(VariableSuggestion {
            key: key.clone(),
            insert: format!(":{key}"),
            source: VariableSource::Path,
            value: None,
            detail: Some("URL 路径参数，值在 Params -> 路径参数 中填写".into()),
        });
    }
    for (key, description, group) in DYNAMIC_CATALOG {
        if !taken.insert((*key).to_string()) {
            continue;
        }
        out.push(VariableSuggestion {
            key: (*key).to_string(),
            insert: format!("{{{{{key}}}}}"),
            source: VariableSource::Dynamic,
            value: None,
            detail: Some(match group {
                Some(group) => format!("{group} · {description}"),
                None => (*description).to_string(),
            }),
        });
    }
    out
}

pub fn collect_variable_suggestions(
    environment_variables: &[(String, String)],
    url: &str,
) -> Vec<VariableSuggestion> {
    let scopes: Vec<VariablePreview> = environment_variables
        .iter()
        .map(|(key, value)| VariablePreview {
            key: key.clone(),
            value: value.clone(),
            source: VariableSource::Environment,
        })
        .collect();
    collect_scoped_variable_suggestions(&scopes, url)
}

pub fn filter_variable_suggestions(
    suggestions: &[VariableSuggestion],
    query: &str,
    limit: usize,
) -> Vec<VariableSuggestion> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return suggestions.iter().take(limit).cloned().collect();
    }
    let mut starts = Vec::new();
    let mut includes = Vec::new();
    for item in suggestions {
        let key = item.key.to_lowercase();
        if key.starts_with(&needle) {
            starts.push(item.clone());
        } else if key.contains(&needle) {
            includes.push(item.clone());
        }
    }
    starts.into_iter().chain(includes).take(limit).collect()
}

fn clamp_char_boundary(value: &str, offset: usize) -> usize {
    let mut offset = offset.min(value.len());
    while offset > 0 && !value.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

pub fn apply_completion(value: &str, trigger: &CompletionTrigger, insert: &str) -> (String, usize) {
    let start = clamp_char_boundary(value, trigger.start);
    let end = clamp_char_boundary(value, trigger.end.max(start));
    let mut next = String::with_capacity(start + insert.len() + value.len() - end);
    next.push_str(&value[..start]);
    next.push_str(insert);
    next.push_str(&value[end..]);
    (next, start + insert.len())
}

pub fn completion_key_action(key: &str, ctrl_or_cmd: bool, alt: bool) -> CompletionKeyAction {
    if ctrl_or_cmd || alt {
        return CompletionKeyAction::None;
    }
    match key {
        "down" => CompletionKeyAction::Next,
        "up" => CompletionKeyAction::Prev,
        "enter" | "tab" => CompletionKeyAction::Accept,
        "escape" => CompletionKeyAction::Dismiss,
        _ => CompletionKeyAction::None,
    }
}

pub fn move_highlight(current: usize, len: usize, forward: bool) -> usize {
    if len == 0 {
        return 0;
    }
    if forward {
        (current + 1) % len
    } else {
        (current + len - 1) % len
    }
}

pub fn utf16_column(value: &str, byte_offset: usize) -> u32 {
    let mut offset = byte_offset.min(value.len());
    while offset > 0 && !value.is_char_boundary(offset) {
        offset -= 1;
    }
    value[..offset].encode_utf16().count() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_detection_handles_caret_braces_and_closure() {
        assert_eq!(
            detect_trigger("https://api.test/users/{{us", 27),
            Some(CompletionTrigger { start: 23, end: 27, query: "us".into() })
        );
        assert_eq!(detect_trigger("{{}}", 4), None);
        assert_eq!(detect_trigger("{{a}} {{b", 9), Some(CompletionTrigger { start: 6, end: 9, query: "b".into() }));
        assert_eq!(detect_trigger("{{a}}", 5), None);
        assert_eq!(detect_trigger("{{a}}", 3), Some(CompletionTrigger { start: 0, end: 3, query: "a".into() }));
        assert_eq!(detect_trigger("plain", 5), None);
        assert_eq!(detect_trigger("{{用户}}", 10), None);
    }

    #[test]
    fn suggestions_cover_env_path_dynamic_and_filter_order() {
        let env = vec![
            ("baseUrl".to_string(), "https://api.test".to_string()),
            ("token".to_string(), "secret".to_string()),
        ];
        let suggestions = collect_variable_suggestions(&env, "https://api.test/users/:id/{name}?x=:ignored");
        assert_eq!(suggestions[0].key, "baseUrl");
        assert_eq!(suggestions[0].insert, "{{baseUrl}}");
        assert_eq!(suggestions[0].value.as_deref(), Some("https://api.test"));
        let id = suggestions.iter().find(|item| item.key == "id").expect("id path var");
        assert_eq!(id.source, VariableSource::Path);
        assert_eq!(id.insert, ":id");
        let name = suggestions.iter().find(|item| item.key == "name").expect("name path var");
        assert_eq!(name.source, VariableSource::Path);
        assert_eq!(name.insert, ":name");
        assert!(suggestions.iter().any(|item| item.key == "$uuid" && item.source == VariableSource::Dynamic));
        assert!(suggestions.iter().any(|item| item.key == "$randomUUID"));
        assert!(!suggestions.iter().any(|item| item.key == "ignored"));
        assert!(!suggestions.iter().any(|item| item.key == "https"));
        let duplicates = collect_variable_suggestions(&env, "https://api.test/:baseUrl/{{:x}}");
        assert_eq!(duplicates.iter().filter(|item| item.key == "baseUrl").count(), 1);
        assert!(!duplicates.iter().any(|item| item.key == "x"));

        let base = filter_variable_suggestions(&suggestions, "base", 12);
        assert_eq!(base[0].key, "baseUrl");
        let contains = filter_variable_suggestions(&suggestions, "uuid", 12);
        assert_eq!(contains[0].key, "$uuid");
        let capped = filter_variable_suggestions(&suggestions, "", 3);
        assert_eq!(capped.len(), 3);
        assert_eq!(capped[0].key, "baseUrl");

        let trigger = detect_trigger("https://api.test/{{ us", 22).expect("trigger");
        let (next, caret) = apply_completion("https://api.test/{{ us/suffix", &trigger, "{{userId}}");
        assert_eq!(next, "https://api.test/{{userId}}/suffix");
        assert_eq!(caret, "https://api.test/{{userId}}".len());
        assert_eq!(&next[..caret], "https://api.test/{{userId}}");
    }

    #[test]
    fn apply_completion_clamps_invalid_multibyte_trigger_offsets() {
        // "中文" occupies bytes 0..6, so 2 and 5 are not char boundaries.
        let trigger = CompletionTrigger { start: 3, end: 5, query: String::new() };
        let (next, caret) = apply_completion("中文!", &trigger, "{{x}}");
        assert_eq!(next, "中{{x}}文!");
        assert_eq!(&next[..caret], "中{{x}}");
        let reversed = CompletionTrigger { start: 9, end: 1, query: String::new() };
        assert_eq!(apply_completion("中文", &reversed, "!"), ("中文!".into(), 7));
    }

    #[test]
    fn key_actions_highlight_cycle_and_utf16_column() {
        assert_eq!(completion_key_action("down", false, false), CompletionKeyAction::Next);
        assert_eq!(completion_key_action("up", false, false), CompletionKeyAction::Prev);
        assert_eq!(completion_key_action("enter", false, false), CompletionKeyAction::Accept);
        assert_eq!(completion_key_action("tab", false, false), CompletionKeyAction::Accept);
        assert_eq!(completion_key_action("escape", false, false), CompletionKeyAction::Dismiss);
        assert_eq!(completion_key_action("enter", true, false), CompletionKeyAction::None);
        assert_eq!(completion_key_action("down", false, true), CompletionKeyAction::None);
        assert_eq!(completion_key_action("a", false, false), CompletionKeyAction::None);
        assert_eq!(move_highlight(2, 3, true), 0);
        assert_eq!(move_highlight(0, 3, false), 2);
        assert_eq!(move_highlight(0, 0, true), 0);
        assert_eq!(utf16_column("a😀b", 5), 3);
        assert_eq!(utf16_column("abc", 99), 3);
    }
}
