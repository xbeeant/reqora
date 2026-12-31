//! Full zh/en localization aligned with Web `src/i18n` (`useT` dictionaries).
//!
//! `web_i18n.json` is generated from the Web namespace dictionaries and carries
//! every Web key (`core.*`, `request.*`, `modals.*`, ...). `gpui_i18n.json`
//! supplies English coverage for GPUI-specific static/templated labels that do
//! not exist verbatim in the Web dictionaries. UI widgets translate through
//! `localize_text`, while keyed lookups use `t` / `tv` like Web `useT`.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn from_code(code: &str) -> Self {
        if code.eq_ignore_ascii_case("en") { Self::En } else { Self::Zh }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Zh => "zh",
            Self::En => "en",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Zh => Self::En,
            Self::En => Self::Zh,
        }
    }
}

thread_local! {
    static CURRENT: Cell<Lang> = const { Cell::new(Lang::Zh) };
}

pub fn get_lang() -> Lang {
    CURRENT.with(Cell::get)
}

pub fn set_lang(lang: Lang) {
    CURRENT.with(|current| current.set(lang));
}

#[derive(Deserialize)]
struct WebRaw {
    zh: HashMap<String, String>,
    en: HashMap<String, String>,
}

#[derive(Deserialize)]
struct GpuiRaw {
    gpui: HashMap<String, String>,
    #[serde(default)]
    keys: GpuiKeys,
}

#[derive(Deserialize, Default)]
struct GpuiKeys {
    #[serde(default)]
    zh: HashMap<String, String>,
    #[serde(default)]
    en: HashMap<String, String>,
}

#[derive(Clone, Debug)]
enum Part {
    Lit(String),
    Wild,
}

#[derive(Clone, Debug)]
struct Pattern {
    lits: Vec<String>,
    en_lits: Vec<String>,
    literal_len: usize,
    min_len: usize,
}

impl Pattern {
    fn apply(&self, text: &str) -> Option<String> {
        let wilds = self.lits.len().saturating_sub(1);
        if wilds == 0 {
            return (self.lits[0] == text).then(|| self.en_lits[0].clone());
        }
        if text.len() < self.min_len {
            return None;
        }
        let prefix = &self.lits[0];
        let suffix = &self.lits[wilds];
        if !text.starts_with(prefix) || !text.ends_with(suffix) {
            return None;
        }
        let mut cursor = prefix.len();
        let mut cap_limit = text.len().checked_sub(suffix.len())?;
        if cursor > cap_limit {
            return None;
        }
        let mut caps = Vec::with_capacity(wilds);
        for literal in &self.lits[1..wilds] {
            let rel = text[cursor..cap_limit].find(literal.as_str())?;
            let end = cursor + rel;
            caps.push(text[cursor..end].to_string());
            cursor = end + literal.len();
            cap_limit = text.len().checked_sub(suffix.len())?;
            if cursor > cap_limit {
                return None;
            }
        }
        caps.push(text[cursor..cap_limit].to_string());
        let mut out = String::with_capacity(text.len() + 8);
        for index in 0..=wilds {
            out.push_str(&self.en_lits[index]);
            if index < wilds {
                out.push_str(&caps[index]);
            }
        }
        Some(out)
    }
}

struct Dicts {
    zh: HashMap<String, String>,
    en: HashMap<String, String>,
    gpui_zh: HashMap<String, String>,
    gpui_en: HashMap<String, String>,
    exact: HashMap<String, String>,
    by_first: HashMap<char, Vec<Pattern>>,
    wild_patterns: Vec<Pattern>,
}

fn parse_parts(text: &str) -> Vec<Part> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut literal = String::new();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'{' {
            if bytes.get(index + 1) == Some(&b'{') {
                literal.push_str("{{");
                index += 2;
                continue;
            }
            if let Some(close) = text[index + 1..].find('}') {
                let inner = &text[index + 1..index + 1 + close];
                let ident_ok = |name: &str| {
                    name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                };
                let is_placeholder = inner.is_empty()
                    || inner.starts_with(':')
                    || inner.split_once(':').map(|(name, _)| ident_ok(name)).unwrap_or_else(|| ident_ok(inner));
                if is_placeholder {
                    if !literal.is_empty() {
                        parts.push(Part::Lit(std::mem::take(&mut literal)));
                    }
                    parts.push(Part::Wild);
                    index += close + 2;
                    continue;
                }
            }
        }
        if byte == b'}' && bytes.get(index + 1) == Some(&b'}') {
            literal.push_str("}}");
            index += 2;
            continue;
        }
        let Some(ch) = text[index..].chars().next() else { break };
        literal.push(ch);
        index += ch.len_utf8();
    }
    if !literal.is_empty() {
        parts.push(Part::Lit(literal));
    }
    parts
}

fn segments(parts: &[Part]) -> (Vec<String>, usize) {
    let mut lits = vec![String::new()];
    let mut wilds = 0usize;
    for part in parts {
        match part {
            Part::Lit(text) => {
                if let Some(lit) = lits.last_mut() { lit.push_str(text); }
            }
            Part::Wild => {
                wilds += 1;
                lits.push(String::new());
            }
        }
    }
    (lits, wilds)
}

fn compile_pattern(zh: &str, en: &str) -> Option<Pattern> {
    let zh_parts = parse_parts(zh);
    let en_parts = parse_parts(en);
    let (lits, wilds) = segments(&zh_parts);
    let (en_lits, en_wilds) = segments(&en_parts);
    if wilds == 0 || wilds != en_wilds {
        return None;
    }
    let literal_len: usize = lits.iter().map(String::len).sum();
    Some(Pattern { lits, en_lits, literal_len, min_len: literal_len })
}

fn insert_entry(exact: &mut HashMap<String, String>, patterns: &mut Vec<Pattern>, zh: String, en: String) {
    if let Some(pattern) = compile_pattern(&zh, &en) {
        patterns.push(pattern);
    } else {
        exact.entry(zh).or_insert(en);
    }
}

fn dicts() -> &'static Dicts {
    static DICTS: OnceLock<Dicts> = OnceLock::new();
    DICTS.get_or_init(|| {
        let web: WebRaw = serde_json::from_str(include_str!("web_i18n.json")).expect("web_i18n.json");
        let gpui: GpuiRaw = serde_json::from_str(include_str!("gpui_i18n.json")).expect("gpui_i18n.json");
        let mut keys: Vec<&String> = web.zh.keys().collect();
        keys.sort();
        let mut exact = HashMap::new();
        let mut patterns = Vec::new();
        let overrides: std::collections::HashSet<&str> =
            gpui.gpui.keys().map(String::as_str).collect();
        for key in keys {
            if let (Some(zh), Some(en)) = (web.zh.get(key), web.en.get(key))
                && !overrides.contains(zh.as_str())
            {
                insert_entry(&mut exact, &mut patterns, zh.clone(), en.clone());
            }
        }
        // GPUI-specific phrases override generic Web matches when the source
        // text is identical; remaining Web templates stay available.
        let mut gpui_keys: Vec<&String> = gpui.gpui.keys().collect();
        gpui_keys.sort();
        for zh in gpui_keys {
            if let Some(en) = gpui.gpui.get(zh) {
                insert_entry(&mut exact, &mut patterns, zh.clone(), en.clone());
            }
        }
        patterns.sort_by(|left, right| {
            right.literal_len.cmp(&left.literal_len)
                .then_with(|| right.lits[0].len().cmp(&left.lits[0].len()))
        });
        let mut by_first: HashMap<char, Vec<Pattern>> = HashMap::new();
        let mut wild_patterns = Vec::new();
        for pattern in patterns {
            if let Some(first) = pattern.lits[0].chars().next() {
                by_first.entry(first).or_default().push(pattern);
            } else {
                wild_patterns.push(pattern);
            }
        }
        Dicts {
            zh: web.zh,
            en: web.en,
            gpui_zh: gpui.keys.zh,
            gpui_en: gpui.keys.en,
            exact,
            by_first,
            wild_patterns,
        }
    })
}

fn interpolate(template: &str, vars: &[(&str, &str)]) -> String {
    let mut text = template.to_string();
    for (name, value) in vars {
        text = text.split(&format!("{{{name}}}")).collect::<Vec<_>>().join(value);
    }
    text
}

/// Keyed lookup aligned with Web `t(key)` (current language, zh fallback, raw key).
pub fn t(key: &str) -> String {
    t_for(get_lang(), key)
}

pub fn t_for(lang: Lang, key: &str) -> String {
    let dicts = dicts();
    match lang {
        Lang::En => dicts.en.get(key)
            .or_else(|| dicts.gpui_en.get(key))
            .or_else(|| dicts.zh.get(key))
            .or_else(|| dicts.gpui_zh.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_string()),
        Lang::Zh => dicts.zh.get(key)
            .or_else(|| dicts.gpui_zh.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_string()),
    }
}

/// Keyed lookup with `{name}` interpolation.
pub fn tv(key: &str, vars: &[(&str, &str)]) -> String {
    interpolate(&t(key), vars)
}

pub fn tv_for(lang: Lang, key: &str, vars: &[(&str, &str)]) -> String {
    interpolate(&t_for(lang, key), vars)
}

pub fn has_key(key: &str) -> bool {
    let dicts = dicts();
    (dicts.zh.contains_key(key) || dicts.gpui_zh.contains_key(key))
        && (dicts.en.contains_key(key) || dicts.gpui_en.contains_key(key))
}

pub fn key_count() -> (usize, usize) {
    let dicts = dicts();
    (dicts.zh.len() + dicts.gpui_zh.len(), dicts.en.len() + dicts.gpui_en.len())
}

fn has_cjk(text: &str) -> bool {
    text.chars().any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch))
}

/// User/data text renderer: never translated, even if it matches a UI word.
pub fn data_text(text: &str) -> String {
    text.to_string()
}

/// Translate a source-language UI string into the current language.
/// Unknown strings (user data, raw code, already translated output) pass through.
pub fn localize_text(text: &str) -> String {
    if get_lang() == Lang::Zh || !has_cjk(text) {
        return text.to_string();
    }
    let dicts = dicts();
    if let Some(en) = dicts.exact.get(text) {
        return en.clone();
    }
    if let Some(first) = text.chars().next()
        && let Some(candidates) = dicts.by_first.get(&first)
    {
        for pattern in candidates {
            if let Some(en) = pattern.apply(text) {
                return en;
            }
        }
    }
    for pattern in &dicts.wild_patterns {
        if let Some(en) = pattern.apply(text) {
            return en;
        }
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpui_dictionary_has_no_duplicate_translation_pairs_with_web() {
        // Compiled-in JSON constants: parsing failures are a build bug.
        let web: WebRaw = serde_json::from_str(include_str!("web_i18n.json")).expect("web_i18n.json");
        let gpui: GpuiRaw = serde_json::from_str(include_str!("gpui_i18n.json")).expect("gpui_i18n.json");
        let mut web_en_by_zh: HashMap<&str, std::collections::HashSet<&str>> = HashMap::new();
        let mut web_pairs: std::collections::HashSet<(&str, &str)> = std::collections::HashSet::new();
        for (key, zh) in &web.zh {
            if let Some(en) = web.en.get(key) {
                web_en_by_zh.entry(zh.as_str()).or_default().insert(en.as_str());
                web_pairs.insert((zh.as_str(), en.as_str()));
            }
        }
        let redundant: Vec<(&String, &String)> = gpui.gpui.iter()
            .filter(|(zh, en)| web_pairs.contains(&(zh.as_str(), en.as_str()))
                && web_en_by_zh.get(zh.as_str()).is_some_and(|values| values.len() == 1))
            .collect();
        assert!(redundant.is_empty(), "GPUI overrides duplicate unambiguous Web pairs: {redundant:?}");
        assert_eq!(web.zh.len(), 2279);
        assert_eq!(web.zh.len(), web.en.len());
    }

    #[test]
    fn web_dictionary_is_complete_and_keyed_lookup_follows_use_t() {
        let (zh, en) = key_count();
        assert_eq!(zh, 2282, "all Web namespace keys plus GPUI-only keys are bundled");
        assert_eq!(en, 2282);
        assert!(has_key("core.lang.title"));
        assert!(has_key("request.editor.send"));
        assert_eq!(t_for(Lang::Zh, "core.lang.title"), "切换界面语言");
        assert_eq!(t_for(Lang::En, "core.lang.title"), "Switch UI language");
        assert_eq!(t_for(Lang::En, "missing.key"), "missing.key");
        assert_eq!(t_for(Lang::Zh, "missing.key"), "missing.key");
        assert_eq!(
            tv_for(Lang::En, "core.requestCount", &[("count", "3")]),
            "3 APIs"
        );
        assert_eq!(
            tv_for(Lang::Zh, "core.requestCount", &[("count", "3")]),
            "3 接口"
        );
    }

    #[test]
    fn localize_text_translates_exact_web_and_gpui_phrases() {
        set_lang(Lang::Zh);
        assert_eq!(localize_text("并发压测"), "并发压测");
        set_lang(Lang::En);
        assert_eq!(localize_text("并发压测"), "Concurrent Benchmark");
        assert_eq!(localize_text("全局搜索"), "Global Search");
        assert_eq!(localize_text("多行编辑"), "Multiline editor");
        assert_eq!(localize_text("界面语言"), "Interface language");
        assert_eq!(localize_text("关闭"), "Close");
        assert_eq!(localize_text("设置…"), "Settings…");
        assert_eq!(localize_text("随机中文姓名"), "Random Chinese name");
        assert_eq!(localize_text("工作区已保存"), "Workspace saved");
        assert_eq!(
            localize_text("工作区已被外部写入修改，强制保存未完成"),
            "Workspace was modified by an external write; the forced save did not complete"
        );
        assert_eq!(
            localize_text("刷新（保留外部改动）"),
            "Reload (keep external changes)"
        );
        assert_eq!(localize_text("备份并覆盖"), "Back up and overwrite");
        assert_eq!(
            localize_text("仅保存配置；当前 GPUI 提供手动 Git 同步与外部写入监听（2 秒 + 聚焦），不伪造后台定时或云端同步"),
            "Saved as configuration only; GPUI currently offers manual Git sync and external-write watching (2s + focus), without faking background timers or cloud sync"
        );
        assert_eq!(localize_text("https://api.test"), "https://api.test");
        assert_eq!(localize_text("自定义项目名"), "自定义项目名");
        set_lang(Lang::Zh);
    }

    #[test]
    fn templates_match_placeholders_without_touching_double_braces() {
        set_lang(Lang::En);
        assert_eq!(localize_text("共 12 步"), "12 steps");
        assert_eq!(localize_text("已选中 3 个接口"), "Selected 3 endpoints");
        assert_eq!(localize_text("接口：[users]"), "Endpoint: [users]");
        assert_eq!(localize_text("循环 4 次"), "Loop 4 times");
        assert_eq!(localize_text("历史 3.5 KB"), "History 3.5 KB");
        assert_eq!(localize_text("剩余 {{变量}} 不翻译"), "剩余 {{变量}} 不翻译");
        assert_eq!(localize_text("支持 {{变量}} 补全"), "支持 {{变量}} 补全");
        set_lang(Lang::Zh);
        assert_eq!(localize_text("共 12 步"), "共 12 步");
    }

    #[test]
    fn ui_copy_translates_but_user_data_text_never_does() {
        set_lang(Lang::En);
        assert_eq!(localize_text("登录"), "Sign In");
        assert_eq!(localize_text("成功"), "Success");
        assert_eq!(localize_text("取消"), "Cancel");
        assert_eq!(data_text("登录"), "登录");
        assert_eq!(data_text("成功"), "成功");
        assert_eq!(data_text("取消"), "取消");
        assert_eq!(data_text("响应体"), "响应体");
        set_lang(Lang::Zh);
    }

    #[test]
    fn language_toggle_and_thread_local_switch_are_independent() {
        set_lang(Lang::Zh);
        assert_eq!(get_lang(), Lang::Zh);
        assert_eq!(Lang::Zh.toggle(), Lang::En);
        assert_eq!(Lang::En.toggle(), Lang::Zh);
        assert_eq!(Lang::from_code("en"), Lang::En);
        assert_eq!(Lang::from_code("zh-CN"), Lang::Zh);
        set_lang(Lang::En);
        assert_eq!(t("core.lang.title"), "Switch UI language");
        set_lang(Lang::Zh);
        assert_eq!(t("core.lang.title"), "切换界面语言");
    }

    #[test]
    fn gpui_badge_copy_has_zh_and_en() {
        assert_eq!(t_for(Lang::Zh, "GPUI"), "GPUI");
        assert_eq!(t_for(Lang::En, "GPUI"), "GPUI");
        assert_eq!(t_for(Lang::Zh, "GPUI 版"), "GPUI 版");
        assert_eq!(t_for(Lang::En, "GPUI 版"), "GPUI build");
        assert_eq!(t_for(Lang::Zh, "Reqora · GPUI 版"), "Reqora · GPUI 版");
        assert_eq!(t_for(Lang::En, "Reqora · GPUI 版"), "Reqora · GPUI build");
    }
}
