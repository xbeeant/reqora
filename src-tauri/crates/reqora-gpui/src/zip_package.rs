//! ZIP / multi-workspace package import & export with strict archive safety.
//!
//! Safety limits (enforced before and during decompression):
//! - rejects `..`, absolute paths, backslash traversal, drive letters and symlinks;
//! - rejects Zip64 / multi-disk / encrypted entries;
//! - caps entry count (512), per-entry uncompressed size (16 MiB), total
//!   uncompressed bytes (64 MiB), and per-entry compression ratio (200:1 once
//!   uncompressed size > 1 MiB);
//! - verifies CRC32 of every decompressed entry.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Read;

use crate::transfer::{self, ImportPreview, ImportResult, ImportTarget};

pub const MAX_ZIP_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 512;
pub const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_RATIO: f64 = 200.0;

const EOCD_SIG: u32 = 0x0605_4b50;
const CDIR_SIG: u32 = 0x0201_4b50;
const LOCAL_SIG: u32 = 0x0403_4b50;
const ZIP_STORE: u16 = 0;
const ZIP_DEFLATE: u16 = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntry {
    pub name: String,
    pub data: Vec<u8>,
}

pub struct PackageExportEntry {
    pub path: String,
    pub content: String,
}

fn read_u16(bytes: &[u8], pos: usize) -> Result<u16, String> {
    let slice = bytes.get(pos..pos + 2).ok_or_else(|| "ZIP 文件截断".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], pos: usize) -> Result<u32, String> {
    let slice = bytes.get(pos..pos + 4).ok_or_else(|| "ZIP 文件截断".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Validate an archive entry path and reject zip-slip, absolute paths, backslash
/// traversal, drive prefixes, NUL bytes, and empty segments.
pub fn validate_entry_path(name: &str) -> Result<String, String> {
    if name.is_empty() || name.contains('\0') {
        return Err("ZIP 包含空文件名或 NUL 字节".into());
    }
    if name.starts_with('/') || name.starts_with('\\') {
        return Err(format!("ZIP 路径不允许绝对路径：{name}"));
    }
    if name.contains('\\') {
        return Err(format!("ZIP 路径不允许反斜杠：{name}"));
    }
    let first = name.split('/').next().unwrap_or("");
    if first.len() == 2 && first.as_bytes()[1] == b':' && first.as_bytes()[0].is_ascii_alphabetic() {
        return Err(format!("ZIP 路径不允许盘符：{name}"));
    }
    let clean = name.strip_suffix('/').unwrap_or(name);
    if clean.is_empty() {
        return Ok(name.to_string());
    }
    for seg in clean.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("ZIP 路径包含非法段（.. / 空段）：{name}"));
        }
    }
    Ok(clean.to_string())
}

fn find_eocd(bytes: &[u8]) -> Result<usize, String> {
    if bytes.len() < 22 {
        return Err("文件不是有效的 ZIP（太小）".into());
    }
    let min_pos = bytes.len().saturating_sub(22 + 65535);
    let mut pos = bytes.len() - 22;
    loop {
        if read_u32(bytes, pos)? == EOCD_SIG {
            return Ok(pos);
        }
        if pos == min_pos {
            break;
        }
        pos -= 1;
    }
    Err("找不到 ZIP 中央目录结尾记录（EOCD）".into())
}

fn decompress_entry(data: &[u8], method: u16, comp_size: usize, uncomp_size: u64) -> Result<Vec<u8>, String> {
    if uncomp_size > MAX_ENTRY_BYTES {
        return Err(format!("ZIP 单文件超过 16MB 上限（{uncomp_size} 字节）"));
    }
    if uncomp_size > 1024 * 1024 {
        let ratio = uncomp_size as f64 / comp_size.max(1) as f64;
        if ratio > MAX_RATIO {
            return Err(format!("ZIP 压缩比异常（{ratio:.0}:1），疑似解压炸弹"));
        }
    }
    let limit = MAX_ENTRY_BYTES.min(uncomp_size.saturating_add(1024));
    match method {
        ZIP_STORE => {
            if comp_size != uncomp_size as usize {
                return Err("ZIP store 条目压缩/解压长度不一致".into());
            }
            Ok(data.to_vec())
        }
        ZIP_DEFLATE => {
            let mut decoder = flate2::read::DeflateDecoder::new(data);
            let mut out = Vec::with_capacity(uncomp_size.min(1024 * 1024) as usize);
            let mut buf = [0u8; 8192];
            loop {
                let n = decoder.read(&mut buf).map_err(|e| format!("ZIP deflate 解压失败：{e}"))?;
                if n == 0 {
                    break;
                }
                if out.len() as u64 + n as u64 > limit {
                    return Err("ZIP 解压后体积超出声明或上限（疑似解压炸弹）".into());
                }
                out.extend_from_slice(&buf[..n]);
            }
            Ok(out)
        }
        other => Err(format!("ZIP 不支持的压缩方法 {other}（仅支持 store/deflate）")),
    }
}

/// Safely extract a ZIP archive into memory after validating structure and limits.
pub fn read_zip_entries(bytes: &[u8]) -> Result<Vec<ZipEntry>, String> {
    if bytes.len() > MAX_ZIP_BYTES {
        return Err("ZIP 文件超过 32MB 上限".into());
    }
    if bytes.len() < 4 || &bytes[..4] != b"PK\x03\x04" {
        return Err("不是 ZIP 文件（缺少 PK\\x03\\x04 头）".into());
    }
    let eocd = find_eocd(bytes)?;
    let disk_no = read_u16(bytes, eocd + 4)?;
    let cd_disk = read_u16(bytes, eocd + 6)?;
    let disk_entries = read_u16(bytes, eocd + 8)?;
    let total_entries = read_u16(bytes, eocd + 10)? as usize;
    if disk_no != 0 || cd_disk != 0 || disk_entries as usize != total_entries {
        return Err("不支持多磁盘 ZIP 分卷".into());
    }
    if total_entries == 0 {
        return Err("ZIP 压缩包为空".into());
    }
    if total_entries > MAX_ENTRIES {
        return Err(format!("ZIP 条目数超过上限 {MAX_ENTRIES}"));
    }
    let cd_size = read_u32(bytes, eocd + 12)? as usize;
    let cd_offset = read_u32(bytes, eocd + 16)? as usize;
    let cd_end = cd_offset.checked_add(cd_size).ok_or_else(|| "ZIP 目录偏移溢出".to_string())?;
    if cd_end > bytes.len() || cd_end > eocd {
        return Err("ZIP 中央目录越界".into());
    }

    let mut entries = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();
    let mut total_uncompressed = 0u64;
    let mut pos = cd_offset;
    for _ in 0..total_entries {
        if pos.checked_add(46).is_none_or(|end| end > cd_end) {
            return Err("ZIP 中央目录条目越界".into());
        }
        if read_u32(bytes, pos)? != CDIR_SIG {
            return Err("ZIP 中央目录签名损坏".into());
        }
        let flags = read_u16(bytes, pos + 8)?;
        let method = read_u16(bytes, pos + 10)?;
        let crc = read_u32(bytes, pos + 16)?;
        let comp_size_u32 = read_u32(bytes, pos + 20)?;
        let uncomp_size_u32 = read_u32(bytes, pos + 24)?;
        let name_len = read_u16(bytes, pos + 28)? as usize;
        let extra_len = read_u16(bytes, pos + 30)? as usize;
        let comment_len = read_u16(bytes, pos + 32)? as usize;
        let external_attrs = read_u32(bytes, pos + 38)?;
        let local_offset = read_u32(bytes, pos + 42)? as usize;
        if comp_size_u32 == u32::MAX || uncomp_size_u32 == u32::MAX || local_offset as u32 == u32::MAX {
            return Err("不支持 Zip64 条目".into());
        }
        if flags & 1 != 0 {
            return Err("不支持加密 ZIP 条目，请先解密后导入".into());
        }
        let name_end = pos + 46 + name_len;
        let entry_end = name_end + extra_len + comment_len;
        if entry_end > cd_end {
            return Err("ZIP 中央目录条目名称越界".into());
        }
        let raw_name = std::str::from_utf8(&bytes[pos + 46..name_end]).map_err(|_| "ZIP 文件名不是合法 UTF-8".to_string())?;
        // Unix mode symlink (S_IFLNK = 0o120000) in high 16 bits.
        let mode = (external_attrs >> 16) & 0o170000;
        if mode == 0o120000 {
            return Err(format!("ZIP 包含符号链接，已拒绝：{raw_name}"));
        }
        let is_dir = raw_name.ends_with('/');
        if is_dir {
            validate_entry_path(raw_name)?;
            pos = entry_end;
            continue;
        }
        let name = validate_entry_path(raw_name)?;
        if !seen_paths.insert(name.clone()) {
            return Err(format!("ZIP 包含重复路径：{name}"));
        }

        if local_offset.checked_add(30).is_none_or(|end| end > bytes.len()) {
            return Err("ZIP 本地头偏移越界".into());
        }
        if read_u32(bytes, local_offset)? != LOCAL_SIG {
            return Err("ZIP 本地头签名损坏".into());
        }
        let local_name_len = read_u16(bytes, local_offset + 26)? as usize;
        let local_extra_len = read_u16(bytes, local_offset + 28)? as usize;
        let data_start = local_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(local_name_len))
            .and_then(|v| v.checked_add(local_extra_len))
            .ok_or_else(|| "ZIP 本地头长度溢出".to_string())?;
        let comp_size = comp_size_u32 as usize;
        let data_end = data_start.checked_add(comp_size).ok_or_else(|| "ZIP 数据长度溢出".to_string())?;
        if data_end > bytes.len() || data_end > cd_offset {
            return Err(format!("ZIP 条目数据越界：{name}"));
        }
        let total_next = total_uncompressed.saturating_add(uncomp_size_u32 as u64);
        if total_next > MAX_TOTAL_BYTES {
            return Err("ZIP 总解压大小超过 64MB 上限".into());
        }
        total_uncompressed = total_next;
        let data = decompress_entry(&bytes[data_start..data_end], method, comp_size, uncomp_size_u32 as u64)?;
        let actual_crc = crc32fast::hash(&data);
        if actual_crc != crc {
            return Err(format!("ZIP 条目 CRC32 校验失败：{name}"));
        }
        entries.push(ZipEntry { name, data });
        pos = entry_end;
    }
    if entries.is_empty() {
        return Err("ZIP 中没有可导入的文件".into());
    }
    Ok(entries)
}

/// Write a deterministic store-method ZIP archive (CRC32 + central directory).
pub fn write_zip_archive(entries: &[PackageExportEntry]) -> Result<Vec<u8>, String> {
    if entries.is_empty() {
        return Err("打包导出至少需要一个文件".into());
    }
    if entries.len() > MAX_ENTRIES {
        return Err(format!("打包文件数超过上限 {MAX_ENTRIES}"));
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    let mut total = 0u64;
    for entry in entries {
        let clean = validate_entry_path(&entry.path)?;
        if clean.ends_with('/') {
            return Err(format!("导出文件路径不能是目录：{clean}"));
        }
        let data = entry.content.as_bytes();
        total += data.len() as u64;
        if total > MAX_TOTAL_BYTES {
            return Err("打包内容总大小超过 64MB".into());
        }
        let crc = crc32fast::hash(data);
        let size = data.len() as u32;
        let offset = out.len() as u32;
        let name_bytes = clean.as_bytes();

        push_u32(&mut out, LOCAL_SIG);
        push_u16(&mut out, 20);
        push_u16(&mut out, 0x0800); // UTF-8 flag
        push_u16(&mut out, ZIP_STORE);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u32(&mut out, crc);
        push_u32(&mut out, size);
        push_u32(&mut out, size);
        push_u16(&mut out, name_bytes.len() as u16);
        push_u16(&mut out, 0);
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        push_u32(&mut central, CDIR_SIG);
        push_u16(&mut central, 20);
        push_u16(&mut central, 20);
        push_u16(&mut central, 0x0800);
        push_u16(&mut central, ZIP_STORE);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u32(&mut central, crc);
        push_u32(&mut central, size);
        push_u32(&mut central, size);
        push_u16(&mut central, name_bytes.len() as u16);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u32(&mut central, 0o100644 << 16);
        push_u32(&mut central, offset);
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    push_u32(&mut out, EOCD_SIG);
    push_u16(&mut out, 0);
    push_u16(&mut out, 0);
    push_u16(&mut out, entries.len() as u16);
    push_u16(&mut out, entries.len() as u16);
    push_u32(&mut out, cd_size);
    push_u32(&mut out, cd_offset);
    push_u16(&mut out, 0);
    Ok(out)
}

fn slug_name(name: &str, index: usize) -> String {
    let cleaned: String = name.chars().map(|c| {
        if c.is_alphanumeric() || c == '-' || c == '_' || c.is_ascii() { c } else { '-' }
    }).filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim_matches('-');
    let base = if trimmed.is_empty() { format!("collection-{index}") } else { trimmed.to_string() };
    format!("{index:02}-{base}")
}

/// Build a ZIP package containing per-collection Postman collections, environments,
/// and a `reqora-pack.json` manifest. Secrets are redacted via `render_postman`.
pub fn build_workspace_zip(snapshot: &Value, include_environments: bool) -> Result<Vec<u8>, String> {
    let collections: Vec<Value> = snapshot.get("collections").and_then(Value::as_array).cloned().unwrap_or_default();
    if collections.is_empty() && snapshot.get("environments").and_then(Value::as_array).map(Vec::is_empty).unwrap_or(true) {
        return Err("当前项目没有可导出的集合或环境".into());
    }
    let safe = crate::redact::redact_snapshot(snapshot);
    let mut files: Vec<PackageExportEntry> = Vec::new();
    let mut manifest_cols = Vec::new();
    for (index, col) in collections.iter().enumerate() {
        let name = col.get("name").and_then(Value::as_str).unwrap_or("集合").to_string();
        let single = json!({
            "collections": [col],
            "environments": [],
            "activeEnvironmentId": "",
        });
        let content = crate::redact::redact_free_text(&transfer::render_postman(&single, "2.1"));
        let path = format!("collections/{}.postman_collection.json", slug_name(&name, index + 1));
        manifest_cols.push(json!({ "name": name, "path": path }));
        files.push(PackageExportEntry { path, content });
    }
    if include_environments {
        let envs: Vec<Value> = safe.get("environments").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut env_files = Vec::new();
        for (index, env) in envs.iter().enumerate() {
            let name = env.get("name").and_then(Value::as_str).unwrap_or("环境").to_string();
            let single = json!({
                "environments": [env],
                "activeEnvironmentId": env.get("id").cloned().unwrap_or(Value::Null),
            });
            let content = crate::redact::redact_free_text(&transfer::render_postman_environment(&single));
            let path = format!("environments/{}.postman_environment.json", slug_name(&name, index + 1));
            env_files.push(json!({ "name": name, "path": path }));
            files.push(PackageExportEntry { path, content });
        }
        if !env_files.is_empty() {
            // Index manifest declared after env_files so it can list them.
            let manifest = json!({
                "format": "reqora.workspace-pack",
                "version": 1,
                "collections": manifest_cols,
                "environments": env_files,
            });
            files.push(PackageExportEntry {
                path: "reqora-pack.json".into(),
                content: serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".into()),
            });
            return write_zip_archive(&files);
        }
    }
    let manifest = json!({
        "format": "reqora.workspace-pack",
        "version": 1,
        "collections": manifest_cols,
        "environments": [],
    });
    files.push(PackageExportEntry {
        path: "reqora-pack.json".into(),
        content: serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".into()),
    });
    write_zip_archive(&files)
}

pub fn is_zip_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && &bytes[..4] == b"PK\x03\x04"
}

fn is_importable_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower == "reqora-pack.json" || lower.ends_with(".md") || lower.ends_with(".png") || lower.ends_with(".jpg") {
        return false;
    }
    [".json", ".yaml", ".yml", ".har", ".http", ".rest", ".curl", ".sh", ".txt", ".hurl", ".bru"]
        .iter().any(|ext| lower.ends_with(ext))
}

fn is_archive_noise(name: &str) -> bool {
    name.starts_with("__MACOSX/") || name.rsplit('/').next().unwrap_or("").starts_with("._")
}

fn merge_import_results(results: Vec<(String, ImportResult)>) -> ImportResult {
    let mut merged = ImportResult::default();
    for (source, mut res) in results {
        merged.collections.append(&mut res.collections);
        merged.environments.append(&mut res.environments);
        merged.models.append(&mut res.models);
        for w in res.warnings {
            merged.warnings.push(format!("{source}: {w}"));
        }
    }
    merged
}

/// Parse a set of named text files (or one ZIP archive) into a merged ImportResult.
pub fn parse_multi_files(files: Vec<(String, Vec<u8>)>) -> Result<ImportResult, String> {
    let mut expanded: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total = 0u64;
    for (name, bytes) in files {
        let clean = validate_entry_path(&name)?;
        if is_archive_noise(&clean) {
            continue;
        }
        if is_zip_bytes(&bytes) {
            for entry in read_zip_entries(&bytes)? {
                total += entry.data.len() as u64;
                if total > MAX_TOTAL_BYTES {
                    return Err("批量导入解压总大小超过 64MB 上限".into());
                }
                if !is_archive_noise(&entry.name) {
                    expanded.push((entry.name, entry.data));
                }
            }
        } else {
            total += bytes.len() as u64;
            if total > MAX_TOTAL_BYTES {
                return Err("批量导入文件总大小超过 64MB 上限".into());
            }
            expanded.push((clean, bytes));
        }
    }
    if expanded.is_empty() {
        return Err("所选文件中没有可导入的接口/集合/环境文件".into());
    }
    if expanded.len() > MAX_ENTRIES {
        return Err(format!("一次最多导入 {MAX_ENTRIES} 个文件"));
    }
    let mut groups: Vec<(String, String, String)> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    for (name, bytes) in &expanded {
        if !is_importable_name(name) {
            skipped.push(name.clone());
            continue;
        }
        let text = String::from_utf8_lossy(bytes).into_owned();
        if text.trim().is_empty() {
            skipped.push(format!("{name}（空文件）"));
            continue;
        }
        let fmt = transfer::detect_format(&text);
        let format = if fmt == "unknown" { "curl" } else { fmt };
        groups.push((name.clone(), format.to_string(), text));
    }
    if groups.is_empty() {
        return Err("ZIP / 多文件中没有可识别的集合、环境或 OpenAPI/HAR 文件".into());
    }
    // Group workspace members by top-level directory so multi-workspace archives
    // keep their project structure when imported.
    let mut by_workspace: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
    for (name, format, text) in groups {
        let prefix = name.split('/').next().unwrap_or("");
        let reserved = matches!(prefix, "collections" | "environments" | "__MACOSX");
        let key = if name.contains('/') && !reserved { prefix.to_string() } else { String::new() };
        by_workspace.entry(key).or_default().push((name, format, text));
    }
    let multi_workspace = by_workspace.len() > 1 || (by_workspace.len() == 1 && !by_workspace.contains_key(""));
    let mut all_results: Vec<(String, ImportResult)> = Vec::new();
    for (ws_key, items) in by_workspace {
        let mut ws_results = Vec::new();
        for (name, format, text) in items {
            match transfer::parse_import(&text, &format) {
                Ok(res) => ws_results.push((name, res)),
                Err(err) => skipped.push(format!("{name}：{err}")),
            }
        }
        let mut res = merge_import_results(ws_results);
        if multi_workspace && !ws_key.is_empty() {
            for col in &mut res.collections {
                if let Some(obj) = col.as_object_mut() {
                    let col_name = obj.get("name").and_then(Value::as_str).unwrap_or("集合");
                    obj.insert("name".into(), json!(format!("{ws_key} / {col_name}")));
                }
            }
        }
        if !res.collections.is_empty() || !res.environments.is_empty() || !res.models.is_empty() {
            all_results.push((ws_key, res));
        }
    }
    if all_results.is_empty() {
        return Err(format!("没有成功解析的文件（{}）", skipped.into_iter().take(3).collect::<Vec<_>>().join("；")));
    }
    let mut merged = merge_import_results(all_results);
    merged.warnings.extend(skipped.into_iter().map(|s| format!("跳过 {s}")));
    if merged.collections.is_empty() && merged.environments.is_empty() && merged.models.is_empty() {
        return Err("未解析到任何集合、环境或数据模型".into());
    }
    Ok(merged)
}

pub fn preview_from_result(format: &str, package_files: usize, result: &ImportResult) -> ImportPreview {
    let mut variable_names = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for env in &result.environments {
        if let Some(rows) = env.get("variables").and_then(Value::as_array) {
            for row in rows {
                let key = row.get("key").and_then(Value::as_str).unwrap_or("").trim();
                if !key.is_empty() && seen.insert(key.to_string()) {
                    variable_names.push(key.to_string());
                }
            }
        }
    }
    ImportPreview {
        format: format.to_string(),
        collection_names: result.collections.iter().filter_map(|c| c.get("name").and_then(Value::as_str).map(str::to_string)).collect(),
        request_count: result.collections.iter().map(|c| c.get("items").and_then(Value::as_array).map(Vec::len).unwrap_or(0)).sum(),
        environment_names: result.environments.iter().filter_map(|e| e.get("name").and_then(Value::as_str).map(str::to_string)).collect(),
        model_names: result.models.iter().filter_map(|m| m.get("name").and_then(Value::as_str).map(str::to_string)).collect(),
        variable_names,
        warnings: result.warnings.clone(),
        error: None,
        package_files: Some(package_files),
    }
}

pub fn apply_package_import(snapshot: &Value, parsed: &ImportResult) -> (Value, transfer::ImportSummary) {
    // Each collection in a package keeps its own identity rather than being
    // flattened into the user's currently selected target collection.
    let target = ImportTarget {
        collection_id: None,
        new_collection_name: None,
        folder_mode: "keep".into(),
        folder: String::new(),
        preserve_source_folders: true,
    };
    transfer::apply_import(snapshot, parsed, &target, "reqora-zip")
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write;

    fn deflated_zip(name: &str, content: &[u8]) -> Vec<u8> {
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(content).unwrap();
        let comp = enc.finish().unwrap();
        let crc = crc32fast::hash(content);
        let mut out = Vec::new();
        push_u32(&mut out, LOCAL_SIG);
        push_u16(&mut out, 20);
        push_u16(&mut out, 0x0800);
        push_u16(&mut out, ZIP_DEFLATE);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u32(&mut out, crc);
        push_u32(&mut out, comp.len() as u32);
        push_u32(&mut out, content.len() as u32);
        push_u16(&mut out, name.len() as u16);
        push_u16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&comp);
        let cd_off = out.len() as u32;
        let mut central = Vec::new();
        push_u32(&mut central, CDIR_SIG);
        push_u16(&mut central, 20);
        push_u16(&mut central, 20);
        push_u16(&mut central, 0x0800);
        push_u16(&mut central, ZIP_DEFLATE);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u32(&mut central, crc);
        push_u32(&mut central, comp.len() as u32);
        push_u32(&mut central, content.len() as u32);
        push_u16(&mut central, name.len() as u16);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u32(&mut central, 0o100644 << 16);
        push_u32(&mut central, 0);
        central.extend_from_slice(name.as_bytes());
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        push_u32(&mut out, EOCD_SIG);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u16(&mut out, 1);
        push_u16(&mut out, 1);
        push_u32(&mut out, cd_size);
        push_u32(&mut out, cd_off);
        push_u16(&mut out, 0);
        out
    }

    #[test]
    fn rejects_zip_slip_absolute_backslash_and_drive_paths() {
        for bad in ["../evil.json", "a/../../evil.json", "/abs/evil.json", "C:/evil.json", "a\\..\\evil.json", "a/./b.json", ""] {
            assert!(validate_entry_path(bad).is_err(), "should reject {bad}");
        }
        assert!(validate_entry_path("ws-a/collection.json").is_ok());

        let malicious = deflated_zip("../evil.json", b"{}");
        let err = read_zip_entries(&malicious).unwrap_err();
        assert!(err.contains(".."), "{err}");
    }

    #[test]
    fn deflate_roundtrip_and_crc_tamper_detection() {
        let zip_bytes = deflated_zip("ws/collection.json", br#"{"hello":"world","n":123}"#);
        let entries = read_zip_entries(&zip_bytes).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "ws/collection.json");
        assert_eq!(entries[0].data, br#"{"hello":"world","n":123}"#);

        let mut bad_crc = zip_bytes.clone();
        let cd = bad_crc.windows(4).position(|w| w == CDIR_SIG.to_le_bytes()).unwrap();
        bad_crc[cd + 16] ^= 0xff;
        assert!(read_zip_entries(&bad_crc).unwrap_err().contains("CRC32"));
    }

    #[test]
    fn rejects_decompression_bomb_and_oversize_declared_entries() {
        let bomb = vec![0u8; 2 * 1024 * 1024];
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&bomb).unwrap();
        let comp = enc.finish().unwrap();
        let ratio = bomb.len() as f64 / comp.len().max(1) as f64;
        if ratio > MAX_RATIO {
            let err = decompress_entry(&comp, ZIP_DEFLATE, comp.len(), bomb.len() as u64).unwrap_err();
            assert!(err.contains("压缩比"), "{err}");
        }
        assert!(decompress_entry(&[], ZIP_STORE, 0, MAX_ENTRY_BYTES + 1).unwrap_err().contains("16MB"));
    }

    #[test]
    fn multi_workspace_zip_export_and_import_roundtrip() {
        let snapshot = json!({
            "collections": [
                { "id": "c1", "name": "订单服务", "items": [{ "id": "r1", "name": "创建订单", "method": "POST", "url": "https://api.test/orders", "headers": [{ "key": "Authorization", "value": "Bearer super-secret-token" }] }] },
                { "id": "c2", "name": "用户服务", "items": [{ "id": "r2", "name": "查询用户", "method": "GET", "url": "https://api.test/users/1" }] }
            ],
            "environments": [{ "id": "e1", "name": "测试环境", "variables": [{ "key": "BASE", "value": "https://api.test", "secret": false }] }]
        });
        let zip_bytes = build_workspace_zip(&snapshot, true).unwrap();
        let entries = read_zip_entries(&zip_bytes).unwrap();
        assert!(entries.iter().any(|e| e.name == "reqora-pack.json"));
        let joined: String = entries.iter().map(|e| String::from_utf8_lossy(&e.data).into_owned()).collect();
        assert!(!joined.contains("super-secret-token"), "导出 ZIP 不应泄露密钥");

        let parsed = parse_multi_files(vec![("pack.zip".into(), zip_bytes)]).unwrap();
        assert_eq!(parsed.collections.len(), 2);
        assert_eq!(parsed.environments.len(), 1);

        let base = json!({ "collections": [{ "id": "orig", "name": "原有集合", "items": [] }], "environments": [] });
        let (next, summary) = apply_package_import(&base, &parsed);
        assert_eq!(summary.added_requests, 2);
        assert_eq!(next["collections"].as_array().unwrap().len(), 3);
        assert!(next["environments"].as_array().unwrap().iter().any(|e| e["name"] == "测试环境"));
    }

    #[test]
    fn multi_file_directory_prefix_preserves_workspace_names() {
        let f1 = br#"{"info":{"name":"A","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},"item":[{"name":"one","request":{"method":"GET","url":"https://a.test/1"}}]}"#;
        let f2 = br#"{"info":{"name":"B","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},"item":[{"name":"two","request":{"method":"GET","url":"https://b.test/2"}}]}"#;
        let parsed = parse_multi_files(vec![
            ("workspace-one/a.json".into(), f1.to_vec()),
            ("workspace-two/b.json".into(), f2.to_vec()),
        ]).unwrap();
        let names: Vec<&str> = parsed.collections.iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), 2);
        assert!(names.iter().all(|n| n.contains(" / ")), "{names:?}");
    }
}
