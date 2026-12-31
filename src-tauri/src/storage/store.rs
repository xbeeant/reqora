//! 连接管理、共享行/JSON 辅助函数、边界校验与旧版 JSON 导入。

use super::*;
use reqora_core::config::{Config, MAX_WORKSPACE_BYTES, MIN_WORKSPACE_BYTES};
use reqora_core::error::AppError;
use serde_json::{Map, json};
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub(crate) fn strip_request_runtime_cache(item: &mut serde_json::Map<String, Value>) {
    if let Some(Value::Object(request)) = item.get_mut("request") {
        request.remove("__collection");
    }
}

impl WorkspaceStore {
    pub fn new(config: &Config, dir: PathBuf, vault: Vault) -> Result<Self, AppError> {
        fs::create_dir_all(&dir)
            .map_err(|error| AppError::Storage(format!("创建项目数据目录失败: {error}")))?;
        Ok(Self {
            inner: Mutex::new(StoreInner { dir, conn: None }),
            max_bytes: AtomicUsize::new(config.max_workspace_bytes),
            vault,
        })
    }

    /// Apply the "snapshot storage limit" setting at runtime. Values outside
    /// the shared config bounds are rejected instead of silently truncating
    /// future saves. Returns the effective limit in bytes.
    pub fn set_max_bytes(&self, limit: u64) -> Result<usize, AppError> {
        if !(MIN_WORKSPACE_BYTES..=MAX_WORKSPACE_BYTES).contains(&limit) {
            return Err(AppError::InvalidInput(format!(
                "快照存储上限必须在 {} 字节到 {} MiB 之间",
                MIN_WORKSPACE_BYTES,
                MAX_WORKSPACE_BYTES / (1024 * 1024),
            )));
        }
        let bytes = limit as usize;
        self.max_bytes.store(bytes, Ordering::Relaxed);
        Ok(bytes)
    }

    /// Ceiling currently in force (for diagnostics / runtime info).
    pub fn max_bytes(&self) -> usize {
        self.max_bytes.load(Ordering::Relaxed)
    }

    /// Absolute path of the active project's data directory.
    pub fn dir(&self) -> PathBuf {
        self.lock_inner().map(|inner| inner.dir.clone()).unwrap_or_default()
    }

    pub fn set_dir(&self, dir: PathBuf) -> Result<(), AppError> {
        fs::create_dir_all(&dir)
            .map_err(|error| AppError::Storage(format!("创建项目数据目录失败: {error}")))?;
        let mut inner = self.lock_inner()?;
        // Dropping the old connection closes it; the next call re-opens lazily.
        inner.conn = None;
        inner.dir = dir;
        Ok(())
    }
}

impl WorkspaceStore {
    pub(crate) fn lock_inner(&self) -> Result<std::sync::MutexGuard<'_, StoreInner>, AppError> {
        self.inner
            .lock()
            .map_err(|_| AppError::Internal("工作区存储锁不可用".into()))
    }

    /// Run `work` with an open connection, opening one lazily on first use.
    pub(crate) fn with_conn<T>(
        &self,
        work: impl FnOnce(&mut Connection) -> Result<T, AppError>,
    ) -> Result<(PathBuf, T), AppError> {
        let mut inner = self.lock_inner()?;
        if inner.conn.is_none() {
            let conn = open_db(&inner.dir)?;
            inner.conn = Some(conn);
        }
        let dir = inner.dir.clone();
        let conn = inner
            .conn
            .as_mut()
            .ok_or_else(|| AppError::Internal("数据库连接不可用".into()))?;
        let result = work(conn)?;
        Ok((dir, result))
    }
}

pub(crate) fn open_db(dir: &Path) -> Result<Connection, AppError> {
    fs::create_dir_all(dir)
        .map_err(|error| AppError::Storage(format!("创建项目数据目录失败: {error}")))?;
    let conn = Connection::open(dir.join(DB_FILE))
        .map_err(|error| AppError::Storage(format!("打开工作区数据库失败: {error}")))?;
    conn.pragma_update(None, "busy_timeout", 5_000)
        .map_err(|error| AppError::Storage(format!("设置 busy_timeout 失败: {error}")))?;
    enable_wal(&conn, "设置 WAL 失败")?;
    ensure_schema(&conn)?;
    Ok(conn)
}

pub(crate) fn enable_wal(conn: &Connection, context: &str) -> Result<(), AppError> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match conn.pragma_update(None, "journal_mode", "WAL") {
            Ok(()) => return Ok(()),
            Err(error) if is_sqlite_busy(&error) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                return Err(AppError::Storage(format!("{context}: {error}")));
            }
        }
    }
}

fn is_sqlite_busy(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(code, _)
            if matches!(
                code.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            )
    )
}

pub(crate) fn row_updated_at(value: Option<&Value>) -> i64 {
    match value.and_then(Value::as_i64) {
        Some(millis) if millis > 0 => millis,
        // No fallback to "now": a fabricated timestamp would make a row with
        // unknown age win or lose LWW by accident. The frontend stamps every
        // edit before persisting; 0 simply means "unknown / oldest".
        _ => 0,
    }
}

pub(crate) fn data_json(value: Option<&Value>) -> Result<String, AppError> {
    serde_json::to_string(value.unwrap_or(&json!({})))
        .map_err(|error| AppError::Storage(format!("序列化行数据失败: {error}")))
}

pub(crate) fn str_field(row: &Map<String, Value>, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub(crate) fn opt_str_field(row: &Map<String, Value>, key: &str) -> Option<String> {
    row.get(key).and_then(Value::as_str).map(str::to_string)
}

pub(crate) fn bool_field_or(row: &Map<String, Value>, key: &str, default: bool) -> bool {
    row.get(key).and_then(Value::as_bool).unwrap_or(default)
}

/// 物理占用（已用页 × 页大小，扣除 freelist 空闲页）。页数是 O(1) 读取，
/// 不会像 `SUM(LENGTH(data))` 那样在每次自动保存时扫描全部历史/回收站数据。
pub(crate) fn live_storage_bytes(tx: &Connection) -> Result<u64, AppError> {
    let read = |pragma: &str| -> Result<i64, AppError> {
        tx.query_row(pragma, [], |row| row.get(0))
            .map_err(|error| AppError::Storage(format!("读取 {pragma} 失败: {error}")))
    };
    let page_size = read("PRAGMA page_size")?;
    let page_count = read("PRAGMA page_count")?;
    let freelist = read("PRAGMA freelist_count")?;
    Ok((page_count - freelist).max(0) as u64 * page_size.max(0) as u64)
}

/// 行级保存的总容量门禁。超限返回错误 → 事务未提交，与整份保存"本次保存已跳过"
/// 的语义一致；错误文案直接给出占用/上限与调高路径，避免再退化成"权限失败"。
/// `size_before` 是本次写入前的物理占用：已经超限的库仍然允许"不再变大"的写入
/// （删除 / 清理 / 调低数据量），否则用户会被锁死在无法保存也无法清理的状态。
pub(crate) fn ensure_within_workspace_limit(
    tx: &Connection,
    max_bytes: usize,
    size_before: u64,
) -> Result<(), AppError> {
    let used = live_storage_bytes(tx)?;
    let limit = max_bytes as u64;
    if used <= limit || used <= size_before {
        return Ok(());
    }
    const MIB: u64 = 1024 * 1024;
    let used_mib = used.div_ceil(MIB);
    let limit_mib = limit.div_ceil(MIB);
    Err(AppError::Storage(format!(
        "工作区已占用 {used_mib} MiB，超过当前上限 {limit_mib} MiB，本次保存已回滚；请在「设置 → 引擎与存储」调高「快照存储上限」（最高 {} MiB），或清理历史记录 / 用例",
        MAX_WORKSPACE_BYTES / MIB,
    )))
}

pub(crate) fn omit_keys(value: &Value, keys: &[&str]) -> Value {
    match value {
        Value::Object(map) => {
            let rest: Map<String, Value> = map
                .iter()
                .filter(|(key, _)| !keys.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            Value::Object(rest)
        }
        other => other.clone(),
    }
}

pub(crate) fn meta_value(conn: &Connection, key: &str) -> Result<Option<Value>, AppError> {
    let mut statement = conn
        .prepare("SELECT value FROM meta WHERE key = ?1")
        .map_err(|error| AppError::Storage(format!("读取 meta 失败: {error}")))?;
    let mut rows = statement
        .query(rusqlite::params![key])
        .map_err(|error| AppError::Storage(format!("读取 meta 失败: {error}")))?;
    if let Some(row) = rows
        .next()
        .map_err(|error| AppError::Storage(format!("读取 meta 失败: {error}")))? {
        let raw: String = row
            .get(0)
            .map_err(|error| AppError::Storage(format!("读取 meta 失败: {error}")))?;
        Ok(serde_json::from_str(&raw).ok())
    } else {
        Ok(None)
    }
}

pub(crate) fn parse_data(raw: &str) -> Result<Value, AppError> {
    serde_json::from_str(raw).map_err(|error| AppError::Storage(format!("行数据损坏: {error}")))
}

pub(crate) fn read_simple_rows(conn: &Connection, table: &str, order_column: &str) -> Result<Value, AppError> {
    let mut statement = conn
        .prepare(&format!("SELECT data FROM {table} ORDER BY {order_column}, id"))
        .map_err(|error| AppError::Storage(format!("读取 {table} 失败: {error}")))?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| AppError::Storage(format!("读取 {table} 失败: {error}")))?;
    let mut out = Vec::new();
    for row in rows {
        let raw = row.map_err(|error| AppError::Storage(format!("读取 {table} 失败: {error}")))?;
        out.push(parse_data(&raw)?);
    }
    Ok(Value::Array(out))
}

pub(crate) fn read_revisions(conn: &Connection) -> Result<Value, AppError> {
    let mut statement = conn
        .prepare("SELECT request_id, data FROM request_revision ORDER BY at DESC, id")
        .map_err(|error| AppError::Storage(format!("读取修订失败: {error}")))?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| AppError::Storage(format!("读取修订失败: {error}")))?;
    let mut by_request: std::collections::HashMap<String, Vec<Value>> =
        std::collections::HashMap::new();
    for row in rows {
        let (request_id, raw) =
            row.map_err(|error| AppError::Storage(format!("读取修订失败: {error}")))?;
        by_request.entry(request_id).or_default().push(parse_data(&raw)?);
    }
    if by_request.is_empty() {
        return Ok(Value::Null);
    }
    let map: Map<String, Value> = by_request
        .into_iter()
        .map(|(key, value)| (key, Value::Array(value)))
        .collect();
    Ok(Value::Object(map))
}

pub(crate) fn import_legacy_json_if_needed(conn: &mut Connection, vault: &Vault) -> Result<(), AppError> {
    if let Some(flag) = meta_value(conn, LEGACY_IMPORTED_KEY)?
        && flag == json!(true)
    {
        return Ok(());
    }
    let already_has_rows = {
        let count: i64 = conn
            .query_row("SELECT (SELECT COUNT(*) FROM entity) + (SELECT COUNT(*) FROM history) + (SELECT COUNT(*) FROM trash)", [], |row| row.get(0))
            .map_err(|error| AppError::Storage(format!("检查数据库失败: {error}")))?;
        count > 0
    };
    if already_has_rows {
        return Ok(());
    }
    // The data directory is not available through the connection; the caller
    // (load) passes it via the store, so look for the sibling files relative
    // to the database path.
    let db_path = conn
        .path()
        .map(PathBuf::from)
        .ok_or_else(|| AppError::Internal("数据库路径不可用".into()))?;
    let dir = db_path
        .parent()
        .map(|path| path.to_path_buf())
        .ok_or_else(|| AppError::Internal("数据库路径不可用".into()))?;

    let legacy_snapshot = read_legacy_snapshot(&dir)?;
    if let Some(snapshot) = legacy_snapshot {
        let sealed = vault.seal(&snapshot)?;
        let object = sealed
            .as_object()
            .cloned()
            .ok_or_else(|| AppError::Storage("旧版工作区数据必须是 JSON 对象".into()))?;
        // Legacy JSON files stay on disk untouched (by design), but their
        // credentials must not be copied into SQLite in plaintext.
        // Legacy import is an unchecked one-time migration: no WebView holds
        // a revision yet, so there is nothing to conflict with.
        let _ = store_snapshot(conn, &object, None, false)?;
    }
    conn.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
        rusqlite::params![LEGACY_IMPORTED_KEY, "true"],
    )
    .map_err(|error| AppError::Storage(format!("写入导入标记失败: {error}")))?;
    Ok(())
}

/// Read the legacy split files (manifest.json + `<key>.json`) or the older
/// single workspace.json. Returns None when neither exists.
pub(crate) fn read_legacy_snapshot(dir: &Path) -> Result<Option<Value>, AppError> {
    let manifest_path = dir.join(MANIFEST_FILE);
    if manifest_path.exists() {
        let raw = fs::read_to_string(&manifest_path)
            .map_err(|error| AppError::Storage(format!("读取 manifest 失败: {error}")))?;
        let manifest: Manifest = serde_json::from_str(&raw)
            .map_err(|_| AppError::Storage("manifest.json 损坏，无法解析".into()))?;
        let mut map = Map::new();
        for key in manifest.keys {
            if !is_safe_key(&key) {
                continue;
            }
            let file = dir.join(format!("{key}.json"));
            if !file.exists() {
                continue;
            }
            let raw = fs::read_to_string(&file)
                .map_err(|error| AppError::Storage(format!("读取 {key}.json 失败: {error}")))?;
            let value: Value = serde_json::from_str(&raw)
                .map_err(|_| AppError::Storage(format!("{key}.json 损坏，无法解析")))?;
            map.insert(key, value);
        }
        return Ok(Some(Value::Object(map)));
    }
    let legacy = dir.join(LEGACY_FILE);
    if legacy.exists() {
        let raw = fs::read_to_string(&legacy)
            .map_err(|error| AppError::Storage(error.to_string()))?;
        return Ok(Some(serde_json::from_str(&raw).map_err(|_| {
            AppError::Storage("工作区数据损坏，无法解析；可在界面中重置工作区".into())
        })?));
    }
    Ok(None)
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
struct Manifest {
    format: String,
    version: u8,
    keys: Vec<String>,
}

pub(crate) fn is_safe_key(key: &str) -> bool {
    !key.is_empty()
        && key != "manifest"
        && key.len() <= 64
        && key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

pub(crate) fn validate_snapshot(value: &Value) -> Result<(), AppError> {
    let object = value
        .as_object()
        .ok_or_else(|| AppError::Storage("工作区快照必须是 JSON 对象".into()))?;

    if object.get("version").and_then(Value::as_u64) != Some(1) {
        return Err(AppError::Storage("不支持的工作区快照版本".into()));
    }

    for (key, limit) in [
        ("collections", MAX_COLLECTIONS),
        ("environments", MAX_ENVIRONMENTS),
        ("history", MAX_HISTORY),
        ("cases", MAX_CASES),
        ("scenarios", MAX_SCENARIOS),
    ] {
        let items = object
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| AppError::Storage(format!("快照缺少数组字段 {key}")))?;
        if items.len() > limit {
            return Err(AppError::Storage(format!(
                "{key} 条目数超过上限 {limit}"
            )));
        }
    }

    // trash is newer than v1 snapshots: missing is fine, present must be valid.
    if let Some(trash) = object.get("trash") {
        let items = trash
            .as_array()
            .ok_or_else(|| AppError::Storage("trash 必须是数组".into()))?;
        if items.len() > MAX_TRASH {
            return Err(AppError::Storage(format!(
                "trash 条目数超过上限 {MAX_TRASH}"
            )));
        }
    }

    // mcpServers is likewise newer than v1: optional, but bounded.
    if let Some(servers) = object.get("mcpServers") {
        let items = servers
            .as_array()
            .ok_or_else(|| AppError::Storage("mcpServers 必须是数组".into()))?;
        if items.len() > MAX_MCP_SERVERS {
            return Err(AppError::Storage(format!(
                "mcpServers 条目数超过上限 {MAX_MCP_SERVERS}"
            )));
        }
    }

    if let Some(active) = object.get("activeEnvironmentId")
        && !(active.is_null() || active.is_string())
    {
        return Err(AppError::Storage("activeEnvironmentId 类型不合法".into()));
    }

    if let Some(settings) = object.get("settings")
        && !settings.is_object()
    {
        return Err(AppError::Storage("settings 必须是对象".into()));
    }

    Ok(())
}
