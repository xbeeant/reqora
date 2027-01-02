//! 整份工作区快照的读写：快照 → 行、行 → 快照、备份/复制/重置、同步基线。

use super::*;
use reqora_core::config::MAX_WORKSPACE_BYTES;
use reqora_core::error::AppError;
use rusqlite::OptionalExtension;
use serde_json::{Map, json};
use std::fs;
use std::path::Path;

impl WorkspaceStore {
    pub fn default_snapshot() -> Value {
        json!({
            "version": 1,
            "seeded": false,
            "collections": [],
            "environments": [],
            "globals": [],
            "localVariables": [],
            "activeEnvironmentId": null,
            "history": [],
            "cases": [],
            "scenarios": [],
            "trash": [],
            "settings": {
                "timeoutSecs": 30,
                "followRedirects": true,
                "verifyTls": true
            }
        })
    }

    /// Merge the rows back into the single object the WebView expects.
    /// Envelopes written by `save()` are opened here, so the WebView only ever
    /// sees plaintext credentials; a decryption failure is surfaced instead of
    /// leaking ciphertext into the UI.
    pub fn load(&self) -> Result<Value, AppError> {
        let vault = &self.vault;
        let snapshot = self
            .with_conn(|conn| {
                import_legacy_json_if_needed(conn, vault)?;
                rebuild_snapshot(conn)
            })
            .map(|(_, snapshot)| snapshot)?;
        let opened = vault.open(&snapshot)?;
        validate_snapshot(&opened)?;
        Ok(opened)
    }

    /// Replace every row of the active project inside one transaction.
    /// Credential-shaped strings are sealed before any row is written; the
    /// caller's snapshot is never mutated. Unchecked (used by legacy callers
    /// such as project import / forced overwrite).
    pub fn save(&self, snapshot: &Value) -> Result<(), AppError> {
        self.save_impl(snapshot, None, false).map(|_| ())
    }

    /// Optimistic-lock save used by the WebView auto-save loop. When
    /// `expected_rev` is stale the transaction writes nothing at all; `force`
    /// is the explicit "back up and overwrite" escape hatch.
    pub fn save_checked(
        &self,
        snapshot: &Value,
        expected_rev: Option<i64>,
        force: bool,
    ) -> Result<SaveResult, AppError> {
        Ok(match self.save_impl(snapshot, expected_rev, force)? {
            StoreOutcome::Saved { rev, .. } => SaveResult::Saved(rev),
            StoreOutcome::Conflict(rev) => SaveResult::Conflict(rev),
        })
    }

    /// Current on-disk revision, read without taking a write lock.
    pub fn workspace_rev(&self) -> Result<WorkspaceRev, AppError> {
        self.with_conn(|conn| read_workspace_rev(conn))
            .map(|(_, rev)| rev)
    }

    pub(crate) fn save_impl(
        &self,
        snapshot: &Value,
        expected_rev: Option<i64>,
        force: bool,
    ) -> Result<StoreOutcome, AppError> {
        validate_snapshot(snapshot)?;
        let sealed = self.vault.seal(snapshot)?;
        let object = sealed
            .as_object()
            .ok_or_else(|| AppError::Storage("工作区快照必须是 JSON 对象".into()))?;
        let total = serde_json::to_vec(&sealed)
            .map_err(|error| AppError::Storage(format!("序列化快照失败: {error}")))?;
        let max_bytes = self.max_bytes();
        if total.len() > max_bytes {
            // This is NOT a filesystem permission problem. Historically the
            // generic STORAGE_ERROR envelope hid the real reason, so users saw
            // "无权限" while the actual cause was a 5 MiB cap that a real
            // project outgrew. Name the numbers and the exact remedy.
            return Err(AppError::Storage(format!(
                "工作区快照 {} MiB 超过当前上限 {} MiB，本次保存已跳过；请在「设置 → 引擎与存储」调高「快照存储上限」（最高 {} MiB），或清理历史记录 / 用例",
                total.len() / (1024 * 1024),
                max_bytes / (1024 * 1024),
                MAX_WORKSPACE_BYTES / (1024 * 1024),
            )));
        }
        self.with_conn(|conn| store_snapshot(conn, object, expected_rev, force))
            .map(|(_, outcome)| outcome)
    }

    // ------------------------------------------------- sync baseline ----
    //
    // The three-way-merge ancestor used to live in the WebView's
    // localStorage: clearing browser data (or shipping a new WebView data
    // directory) silently lost it and downgraded the next merge to plain LWW.
    // Keeping it in the project database means it follows the same backup,
    // project switch and data-root migration paths as the workspace itself.

    pub fn load_sync_baseline(&self, key: &str) -> Result<Option<Value>, AppError> {
        self.with_conn(|conn| {
            let raw = conn
                .query_row(
                    "SELECT payload FROM sync_baseline WHERE project_key = ?1",
                    rusqlite::params![key],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(|error| AppError::Storage(format!("读取同步基线失败: {error}")))?;
            match raw {
                None => Ok(None),
                Some(text) => serde_json::from_str::<Value>(&text)
                    .map(Some)
                    .map_err(|error| AppError::Storage(format!("解析同步基线失败: {error}"))),
            }
        })
        .map(|(_, value)| value)
    }

    pub fn save_sync_baseline(&self, key: &str, payload: &Value) -> Result<(), AppError> {
        let text = serde_json::to_string(payload)
            .map_err(|error| AppError::Storage(format!("序列化同步基线失败: {error}")))?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO sync_baseline (project_key, payload, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(project_key) DO UPDATE SET
                     payload = excluded.payload, updated_at = excluded.updated_at",
                rusqlite::params![key, text, crate::logging::now_millis() as i64],
            )
            .map_err(|error| AppError::Storage(format!("保存同步基线失败: {error}")))?;
            Ok(())
        })
        .map(|_| ())
    }

    pub fn clear_sync_baseline(&self, key: &str) -> Result<(), AppError> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM sync_baseline WHERE project_key = ?1",
                rusqlite::params![key],
            )
            .map_err(|error| AppError::Storage(format!("清除同步基线失败: {error}")))?;
            Ok(())
        })
        .map(|_| ())
    }

    /// Wipe baselines across every known project directory (used when the
    /// cloud server / account changes). Directories are supplied by the
    /// project registry; stale databases without the table are tolerated.
    pub fn clear_all_sync_baselines(&self, dirs: &[PathBuf]) -> Result<(), AppError> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM sync_baseline", [])
                .map_err(|error| AppError::Storage(format!("清除同步基线失败: {error}")))?;
            Ok(())
        })
        .map(|_| ())?;
        for dir in dirs {
            let db = dir.join(DB_FILE);
            if !db.exists() {
                continue;
            }
            let conn = Connection::open(&db)
                .map_err(|error| AppError::Storage(format!("打开项目数据库失败: {error}")))?;
            conn.execute_batch(SYNC_BASELINE_DDL)
                .map_err(|error| AppError::Storage(format!("初始化同步基线表失败: {error}")))?;
            conn.execute("DELETE FROM sync_baseline", [])
                .map_err(|error| AppError::Storage(format!("清除同步基线失败: {error}")))?;
        }
        Ok(())
    }

    /// Persist the process-wide cookie jar. Cookie values are credential-like
    /// and are sealed with the project vault before they reach SQLite.
    pub fn save_cookies(&self, cookies: &[serde_json::Value]) -> Result<(), AppError> {
        let payload = serde_json::to_string(cookies)
            .map_err(|error| AppError::Storage(format!("序列化 Cookie 失败: {error}")))?;
        let sealed = self.vault.seal_text(&payload)?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO meta (key, value) VALUES ('cookies', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![sealed],
            )
            .map_err(|error| AppError::Storage(format!("保存 Cookie 失败: {error}")))?;
            Ok(())
        })
        .map(|_| ())
    }

    /// Restore the cookie jar and prune rows that expired while the app was
    /// closed. Plaintext legacy rows remain readable so upgrades never lose
    /// cookies; new writes are always sealed.
    pub fn load_cookies(&self) -> Result<Vec<serde_json::Value>, AppError> {
        self.with_conn(|conn| {
            let raw = conn
                .query_row(
                    "SELECT value FROM meta WHERE key = 'cookies'",
                    [],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(|error| AppError::Storage(format!("读取 Cookie 失败: {error}")))?;
            let Some(raw) = raw else { return Ok(Vec::new()) };
            let plain = self.vault.open_text(&raw)?;
            let mut cookies: Vec<serde_json::Value> = serde_json::from_str(&plain)
                .map_err(|error| AppError::Storage(format!("Cookie 数据无效: {error}")))?;
            let now = crate::logging::now_millis();
            cookies.retain(|cookie| {
                cookie
                    .get("expiresAtMs")
                    .and_then(serde_json::Value::as_u64)
                    .map(|expires_at| expires_at > now)
                    .unwrap_or(true)
            });
            Ok(cookies)
        })
        .map(|(_, cookies)| cookies)
    }

    /// Copy the database file into a timestamped backup directory. Returns the
    /// directory path so the UI can show where the data went.
    pub fn backup(&self, reason: &str) -> Result<PathBuf, AppError> {
        let dir = self.with_conn(|conn| {
            let rows: i64 = conn
                .query_row(
                    "SELECT (SELECT COUNT(*) FROM entity) + (SELECT COUNT(*) FROM history)\
                     + (SELECT COUNT(*) FROM trash) + (SELECT COUNT(*) FROM request_revision)",
                    [],
                    |row| row.get(0),
                )
                .map_err(|error| AppError::Storage(format!("检查数据库失败: {error}")))?;
            if rows == 0 {
                return Err(AppError::Storage("当前没有可备份的工作区数据".into()));
            }
            // Fold the WAL back into the main file so a plain copy is complete.
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                .map_err(|error| AppError::Storage(format!("checkpoint 失败: {error}")))?;
            Ok(())
        })
        .map(|(dir, ())| dir)?;
        if !dir.join(DB_FILE).exists() {
            return Err(AppError::Storage("当前没有可备份的工作区数据".into()));
        }
        let backups_dir = dir.join(BACKUPS_DIR);
        fs::create_dir_all(&backups_dir)
            .map_err(|error| AppError::Storage(format!("创建备份目录失败: {error}")))?;

        let label: String = reason
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
            .take(32)
            .collect();
        let label = if label.is_empty() { "manual".to_string() } else { label };
        let target = backups_dir.join(format!(
            "workspace-{}-{}",
            crate::logging::now_millis(),
            label
        ));
        fs::create_dir_all(&target)
            .map_err(|error| AppError::Storage(format!("创建备份目录失败: {error}")))?;
        fs::copy(dir.join(DB_FILE), target.join(DB_FILE))
            .map_err(|error| AppError::Storage(format!("写入备份失败: {error}")))?;

        let mut folders: Vec<PathBuf> = fs::read_dir(&backups_dir)
            .map_err(|error| AppError::Storage(format!("读取备份目录失败: {error}")))?
            .filter_map(|entry| entry.ok().map(|item| item.path()))
            .filter(|path| path.is_dir())
            .collect();
        folders.sort();
        while folders.len() > MAX_BACKUPS {
            let oldest = folders.remove(0);
            let _ = fs::remove_dir_all(oldest);
        }
        Ok(target)
    }

    /// Copy the active workspace into `target` while the app keeps running.
    ///
    /// A raw file copy of a WAL database can capture a torn snapshot (the main
    /// file plus sidecars are not atomic together). This folds the WAL back
    /// into the main file under the same mutex every save takes, copies the
    /// data files, then opens the copy and runs `PRAGMA integrity_check` before
    /// the caller repoints the project registry.
    pub fn copy_to(&self, target: &Path) -> Result<(), AppError> {
        fs::create_dir_all(target)
            .map_err(|error| AppError::Storage(format!("创建目标数据目录失败: {error}")))?;
        let mut inner = self.lock_inner()?;
        if inner.conn.is_none() {
            inner.conn = Some(open_db(&inner.dir)?);
        }
        let source = inner.dir.clone();
        {
            let conn = inner
                .conn
                .as_ref()
                .ok_or_else(|| AppError::Internal("数据库连接不可用".into()))?;
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                .map_err(|error| AppError::Storage(format!("复制前 checkpoint 失败: {error}")))?;
        }

        // Still holding the lock: no save can append new WAL frames mid-copy.
        for entry in fs::read_dir(&source)
            .map_err(|error| AppError::Storage(format!("读取原数据目录失败: {error}")))?
        {
            let entry =
                entry.map_err(|error| AppError::Storage(format!("读取原数据目录失败: {error}")))?;
            let path = entry.path();
            let name = entry.file_name();
            if !path.is_file() {
                continue;
            }
            // WAL was just truncated; copying its sidecars could reintroduce
            // frames that do not match the main file.
            let is_data_file = path.extension().and_then(|ext| ext.to_str()) == Some("json")
                || name == DB_FILE;
            if !is_data_file {
                continue;
            }
            fs::copy(&path, target.join(&name))
                .map_err(|error| AppError::Storage(format!("复制现有数据到新目录失败: {error}")))?;
        }
        // Remove stale sidecars from an earlier interrupted copy.
        let _ = fs::remove_file(target.join("workspace.db-wal"));
        let _ = fs::remove_file(target.join("workspace.db-shm"));

        let copied = Connection::open(target.join(DB_FILE))
            .map_err(|error| AppError::Storage(format!("打开复制后的数据库失败: {error}")))?;
        let integrity: String = copied
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(|error| AppError::Storage(format!("校验复制后的数据库失败: {error}")))?;
        if integrity != "ok" {
            return Err(AppError::Storage(format!(
                "复制后的数据库校验失败：{integrity}"
            )));
        }
        Ok(())
    }

    /// Archive the damaged database (and any legacy JSON) instead of destroying it.
    pub fn reset(&self) -> Result<Value, AppError> {        let dir = self.dir();
        if dir.exists() {
            let archive = dir.join(format!("corrupt-{}", crate::logging::now_millis()));
            fs::create_dir_all(&archive)
                .map_err(|error| AppError::Storage(format!("创建归档目录失败: {error}")))?;
            let entries: Vec<_> = fs::read_dir(&dir)
                .map_err(|error| AppError::Storage(format!("读取项目目录失败: {error}")))?
                .filter_map(|entry| entry.ok())
                .collect();
            for entry in entries {
                let path = entry.path();
                if path.is_file()
                    && (path.extension().and_then(|ext| ext.to_str()) == Some("db")
                        || path.extension().and_then(|ext| ext.to_str()) == Some("json")
                        || path.extension().and_then(|ext| ext.to_str()) == Some("db-wal")
                        || path.extension().and_then(|ext| ext.to_str()) == Some("db-shm"))
                {
                    fs::rename(&path, archive.join(entry.file_name()))
                        .map_err(|error| AppError::Storage(error.to_string()))?;
                }
            }
        }
        let mut inner = self.lock_inner()?;
        inner.conn = None; // re-open a fresh, empty database
        drop(inner);
        let snapshot = Self::default_snapshot();
        self.save(&snapshot)?;
        Ok(snapshot)
    }
}

#[allow(clippy::too_many_arguments)]
fn insert_entity(
    conn: &Connection,
    kind: &str,
    id: &str,
    name: &str,
    updated_at: i64,
    parent_id: Option<&str>,
    folder_path: &str,
    method: Option<&str>,
    url: Option<&str>,
    protocol: Option<&str>,
    auth: Option<&str>,
    position: i64,
    enabled: bool,
    case_group: Option<&str>,
    sub_kind: Option<&str>,
    data: &str,
    deleted: bool,
) -> Result<(), AppError> {
    // Rows are staged first; `apply_staged_changes` later diffs them against
    // the live tables so an unchanged row never produces a write.
    conn.execute(
        r#"INSERT INTO stage_entity
           (id, kind, parent_id, folder_path, name, method, url, protocol, auth,
            position, enabled, case_group, sub_kind, updated_at, deleted, data)
           VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"#,
        rusqlite::params![
            id,
            kind,
            parent_id,
            folder_path,
            name,
            method,
            url,
            protocol,
            auth,
            position,
            enabled as i64,
            case_group,
            sub_kind,
            updated_at,
            deleted as i64,
            data,
        ],
    )
    .map_err(|error| AppError::Storage(format!("写入行失败 ({kind}:{id}): {error}")))?;
    Ok(())
}

pub(crate) fn store_snapshot(
    conn: &mut Connection,
    object: &Map<String, Value>,
    expected_rev: Option<i64>,
    force: bool,
) -> Result<StoreOutcome, AppError> {
    let tx = conn
        .transaction()
        .map_err(|error| AppError::Storage(format!("开启事务失败: {error}")))?;

    // CAS happens INSIDE the write transaction, after the SQLite write lock is
    // held: an MCP writer that committed between the WebView's initial read
    // and this save is therefore always visible here.
    let current = read_workspace_rev(&tx)?;
    if !force
        && let Some(expected) = expected_rev
            && expected != current.rev {
                // Returning Ok (not Err) keeps the transaction clean: no staged
                // table, no row write, no revision bump.
                return Ok(StoreOutcome::Conflict(current));
            }

    create_stage_tables(&tx)?;

    // 项目 → 文件夹(集合) → 接口：真正的层级行。
    if let Some(collections) = object.get("collections").and_then(Value::as_array) {
        for (collection_index, collection) in collections.iter().enumerate() {
            let collection_id = collection.get("id").and_then(Value::as_str).unwrap_or("");
            let collection_name = collection.get("name").and_then(Value::as_str).unwrap_or("");
            let auth_json = data_json(collection.get("auth"))?;
            // 集合行 data payload：空文件夹列表、集合变量、文件夹配置（变量/
            // 鉴权/脚本）与集合级脚本都随集合行持久化，缺一不可。
            let mut collection_data = serde_json::Map::new();
            if let Some(list) = collection.get("folders").and_then(Value::as_array)
                && !list.is_empty()
            {
                collection_data.insert("folders".into(), Value::Array(list.clone()));
            }
            if let Some(variables) = collection.get("variables").and_then(Value::as_array)
                && !variables.is_empty()
            {
                collection_data.insert("variables".into(), Value::Array(variables.clone()));
            }
            if let Some(configs) = collection.get("folderConfigs").and_then(Value::as_object)
                && !configs.is_empty()
            {
                collection_data.insert("folderConfigs".into(), Value::Object(configs.clone()));
            }
            for key in ["preScript", "postScript"] {
                if let Some(script) = collection.get(key).and_then(Value::as_str)
                    && !script.is_empty()
                {
                    collection_data.insert(key.into(), json!(script));
                }
            }
            let folders_data = serde_json::to_string(&Value::Object(collection_data))
                .map_err(|error| AppError::Storage(format!("序列化集合失败: {error}")))?;
            insert_entity(
                &tx,
                KIND_FOLDER,
                collection_id,
                collection_name,
                row_updated_at(collection.get("updatedAt")),
                None,
                "",
                None,
                None,
                None,
                if collection.get("auth").is_some() { Some(auth_json.as_str()) } else { None },
                collection_index as i64,
                true,
                None,
                None,
                folders_data.as_str(),
                false,
            )?;
            if let Some(items) = collection.get("items").and_then(Value::as_array) {
                for (item_index, item) in items.iter().enumerate() {
                    let item_id = item.get("id").and_then(Value::as_str).unwrap_or("");
                    let rest = omit_keys(
                        item,
                        &["id", "folder", "name", "method", "url", "protocol", "updatedAt"],
                    );
                    insert_entity(
                        &tx,
                        KIND_REQUEST,
                        item_id,
                        item.get("name").and_then(Value::as_str).unwrap_or(""),
                        row_updated_at(item.get("updatedAt")),
                        Some(collection_id),
                        item.get("folder").and_then(Value::as_str).unwrap_or(""),
                        Some(item.get("method").and_then(Value::as_str).unwrap_or("GET")),
                        Some(item.get("url").and_then(Value::as_str).unwrap_or("")),
                        Some(item.get("protocol").and_then(Value::as_str).unwrap_or("http")),
                        None,
                        item_index as i64,
                        true,
                        None,
                        None,
                        &serde_json::to_string(&rest)
                            .map_err(|error| AppError::Storage(format!("序列化接口失败: {error}")))?,
                        false,
                    )?;
                }
            }
        }
    }

    let insert_domain =
        |kind: &str,
         key: &str,
         name_key: &str,
         sub_kind: Option<&str>,
         tx: &rusqlite::Transaction| -> Result<(), AppError> {
            if let Some(items) = object.get(key).and_then(Value::as_array) {
                for (index, item) in items.iter().enumerate() {
                    let id = item.get("id").and_then(Value::as_str).unwrap_or("");
                    let name = item.get(name_key).and_then(Value::as_str).unwrap_or("");
                    let rest = omit_keys(item, &["id", name_key]);
                    insert_entity(
                        tx,
                        kind,
                        id,
                        name,
                        row_updated_at(item.get("updatedAt")),
                        None,
                        "",
                        None,
                        None,
                        None,
                        None,
                        index as i64,
                        true,
                        None,
                        sub_kind,
                        &serde_json::to_string(&rest)
                            .map_err(|error| AppError::Storage(format!("序列化 {kind} 失败: {error}")))?,
                        false,
                    )?;
                }
            }
            Ok(())
        };
    insert_domain(KIND_ENVIRONMENT, "environments", "name", None, &tx)?;
    insert_domain(KIND_SCENARIO, "scenarios", "name", None, &tx)?;
    insert_domain(KIND_SUITE, "suites", "name", None, &tx)?;
    insert_domain(KIND_DB_CONNECTION, "dbConnections", "name", None, &tx)?;
    insert_domain(KIND_MCP_SERVER, "mcpServers", "name", None, &tx)?;
    insert_domain(KIND_ARTIFACT, "docPages", "title", Some("docPage"), &tx)?;
    insert_domain(KIND_ARTIFACT, "dataModels", "name", Some("dataModel"), &tx)?;
    insert_domain(KIND_ARTIFACT, "scriptLibrary", "name", Some("scriptSnippet"), &tx)?;
    insert_domain(KIND_ARTIFACT, "codeTemplates", "name", Some("codeTemplate"), &tx)?;

    // 用例带 requestId / group / enabled 列。
    if let Some(cases) = object.get("cases").and_then(Value::as_array) {
        for case in cases {
            let rest = omit_keys(case, &["id", "requestId", "group", "name", "enabled", "updatedAt"]);
            insert_entity(
                &tx,
                KIND_CASE,
                case.get("id").and_then(Value::as_str).unwrap_or(""),
                case.get("name").and_then(Value::as_str).unwrap_or(""),
                row_updated_at(case.get("updatedAt")),
                Some(case.get("requestId").and_then(Value::as_str).unwrap_or("")),
                "",
                None,
                None,
                None,
                None,
                0,
                case.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                Some(case.get("group").and_then(Value::as_str).unwrap_or("其他")),
                None,
                &serde_json::to_string(&rest)
                    .map_err(|error| AppError::Storage(format!("序列化用例失败: {error}")))?,
                false,
            )?;
        }
    }

    // 删除墓碑：写成 deleted=1 的行，下一次 rebuild 时读回 tombstones。
    // 同一 id 若仍有活行（不一致的旧快照），活行优先，跳过墓碑。
    if let Some(tombstones) = object.get("tombstones").and_then(Value::as_array) {
        for tombstone in tombstones {
            let id = tombstone.get("id").and_then(Value::as_str).unwrap_or("");
            if id.is_empty() {
                continue;
            }
            let kind = tombstone.get("kind").and_then(Value::as_str).unwrap_or("");
            let (entity_kind, sub_kind) = match kind {
                "folder" => (KIND_FOLDER, None),
                "request" => (KIND_REQUEST, None),
                "environment" => (KIND_ENVIRONMENT, None),
                "case" => (KIND_CASE, None),
                "scenario" => (KIND_SCENARIO, None),
                "suite" => (KIND_SUITE, None),
                "docPage" => (KIND_ARTIFACT, Some("docPage")),
                "dataModel" => (KIND_ARTIFACT, Some("dataModel")),
                "scriptSnippet" => (KIND_ARTIFACT, Some("scriptSnippet")),
                "codeTemplate" => (KIND_ARTIFACT, Some("codeTemplate")),
                _ => continue,
            };
            let already: bool = tx
                .query_row(
                    "SELECT 1 FROM stage_entity WHERE id = ?1",
                    rusqlite::params![id],
                    |_| Ok(true),
                )
                .optional()
                .map_err(|error| AppError::Storage(format!("检查墓碑冲突失败: {error}")))?
                .unwrap_or(false);
            if already {
                continue;
            }
            insert_entity(
                &tx,
                entity_kind,
                id,
                "",
                tombstone.get("updatedAt").and_then(Value::as_i64).unwrap_or(0),
                None,
                "",
                None,
                None,
                None,
                None,
                0,
                false,
                None,
                sub_kind,
                "{}",
                true,
            )?;
        }
    }

    // 本机域：历史 / 回收站 / 接口修订历史。
    if let Some(entries) = object.get("history").and_then(Value::as_array) {
        for entry in entries {
            tx.execute(
                "INSERT INTO stage_history (id, at, data) VALUES (?1, ?2, ?3)",
                rusqlite::params![
                    entry.get("id").and_then(Value::as_str).unwrap_or(""),
                    entry.get("at").and_then(Value::as_i64).unwrap_or(0),
                    serde_json::to_string(entry)
                        .map_err(|error| AppError::Storage(format!("序列化历史失败: {error}")))?,
                ],
            )
            .map_err(|error| AppError::Storage(format!("写入历史失败: {error}")))?;
        }
    }
    if let Some(entries) = object.get("trash").and_then(Value::as_array) {
        for entry in entries {
            tx.execute(
                "INSERT INTO stage_trash (id, deleted_at, data) VALUES (?1, ?2, ?3)",
                rusqlite::params![
                    entry.get("id").and_then(Value::as_str).unwrap_or(""),
                    entry.get("deletedAt").and_then(Value::as_i64).unwrap_or(0),
                    serde_json::to_string(entry)
                        .map_err(|error| AppError::Storage(format!("序列化回收站失败: {error}")))?,
                ],
            )
            .map_err(|error| AppError::Storage(format!("写入回收站失败: {error}")))?;
        }
    }
    if let Some(by_request) = object.get("revisions").and_then(Value::as_object) {
        for (request_id, revisions) in by_request {
            if let Some(revisions) = revisions.as_array() {
                for revision in revisions {
                    tx.execute(
                        "INSERT INTO stage_request_revision (request_id, id, at, data) VALUES (?1, ?2, ?3, ?4)",
                        rusqlite::params![
                            request_id,
                            revision.get("id").and_then(Value::as_str).unwrap_or(""),
                            revision.get("at").and_then(Value::as_i64).unwrap_or(0),
                            serde_json::to_string(revision)
                                .map_err(|error| AppError::Storage(format!("序列化修订失败: {error}")))?,
                        ],
                    )
                    .map_err(|error| AppError::Storage(format!("写入修订失败: {error}")))?;
                }
            }
        }
    }

    // meta：seeded / activeEnvironmentId / theme / settings。导入标记不在
    // 快照里，由 apply_staged_changes 的清理条件显式保留。
    let mut meta: Vec<(&str, String)> = Vec::new();
    for (key, value) in [
        ("seeded", object.get("seeded").cloned().unwrap_or(json!(false))),
        ("activeEnvironmentId", object.get("activeEnvironmentId").cloned().unwrap_or(Value::Null)),
        ("theme", object.get("theme").cloned().unwrap_or(Value::Null)),
        ("globals", object.get("globals").cloned().unwrap_or(json!([]))),
        (
            "localVariables",
            object.get("localVariables").cloned().unwrap_or(json!([])),
        ),
    ] {
        meta.push((key, serde_json::to_string(&value)
            .map_err(|error| AppError::Storage(format!("序列化 meta 失败: {error}")))?));
    }
    if let Some(spec) = object.get("openapiSpec") {
        meta.push(("openapiSpec", serde_json::to_string(spec)
            .map_err(|error| AppError::Storage(format!("序列化 openapiSpec 失败: {error}")))?));
    }
    if let Some(settings) = object.get("settings") {
        meta.push(("settings", serde_json::to_string(settings)
            .map_err(|error| AppError::Storage(format!("序列化 settings 失败: {error}")))?));
    }
    for (key, value) in meta {
        tx.execute(
            "INSERT INTO stage_meta (key, value) VALUES (?1, ?2)",
            rusqlite::params![key, value],
        )
        .map_err(|error| AppError::Storage(format!("写入 meta 失败: {error}")))?;
    }

    // 行级水位：本次整份保存触碰的行（新增/变化）都标成新版本号，外部增量
    // 刷新据此可见。未变化的行不会命中 IS NOT diff，保留旧水位。
    tx.execute(
        "UPDATE temp.stage_entity SET rev = ?1",
        rusqlite::params![current.rev + 1],
    )
    .map_err(|error| AppError::Storage(format!("标记行版本失败: {error}")))?;

    let covered = covered_entity_domains(object);
    // `collections` 是整份快照的必备域（validate_snapshot 强制要求），出现它
    // 就说明这次是"整份保存"：辅助表与墓碑按旧语义整体对齐；否则是局部载荷，
    // 只重写它显式提供的域。
    let whole_snapshot = object.contains_key("collections");
    let before_diff = tx.total_changes();
    apply_staged_changes(
        &tx,
        &covered,
        whole_snapshot || object.contains_key("history"),
        whole_snapshot || object.contains_key("trash"),
        whole_snapshot || object.contains_key("revisions"),
        whole_snapshot,
    )?;
    // Count only live row changes; the aux watermark and the revision bump below
    // must not inflate the incremental-write metric asserted by the storage tests.
    let live_writes = tx.total_changes() - before_diff;
    // 辅助表水位：整份保存会重写载荷提供的辅助域（meta 总是重写），
    // 增量读取据此让前端整份重载，而不是只合并实体行。
    let mut aux_changed: Vec<&str> = Vec::new();
    if object.contains_key("history") {
        aux_changed.push("history");
    }
    if object.contains_key("trash") {
        aux_changed.push("trash");
    }
    if object.contains_key("revisions") {
        aux_changed.push("revisions");
    }
    aux_changed.push("meta");
    mark_aux_changed(&tx, &aux_changed, current.rev + 1)?;
    tx.execute(
        "UPDATE workspace_rev SET rev = rev + 1, writer = 'desktop', updated_at = ?1 WHERE id = 1",
        rusqlite::params![crate::logging::now_millis() as i64],
    )
    .map_err(|error| AppError::Storage(format!("更新工作区版本号失败: {error}")))?;
    let rev = read_workspace_rev(&tx)?;
    tx.commit()
        .map_err(|error| AppError::Storage(format!("提交事务失败: {error}")))?;
    Ok(StoreOutcome::Saved { writes: live_writes, rev })
}

fn covered_entity_domains(
    object: &Map<String, Value>,
) -> Vec<(&'static str, Option<&'static str>)> {
    let mut covered = Vec::new();
    if object.contains_key("collections") {
        covered.push((KIND_FOLDER, None));
        covered.push((KIND_REQUEST, None));
    }
    if object.contains_key("environments") {
        covered.push((KIND_ENVIRONMENT, None));
    }
    if object.contains_key("cases") {
        covered.push((KIND_CASE, None));
    }
    if object.contains_key("scenarios") {
        covered.push((KIND_SCENARIO, None));
    }
    if object.contains_key("suites") {
        covered.push((KIND_SUITE, None));
    }
    if object.contains_key("dbConnections") {
        covered.push((KIND_DB_CONNECTION, None));
    }
    if object.contains_key("mcpServers") {
        covered.push((KIND_MCP_SERVER, None));
    }
    for (key, sub_kind) in [
        ("docPages", "docPage"),
        ("dataModels", "dataModel"),
        ("scriptLibrary", "scriptSnippet"),
        ("codeTemplates", "codeTemplate"),
    ] {
        if object.contains_key(key) {
            covered.push((KIND_ARTIFACT, Some(sub_kind)));
        }
    }
    covered
}

pub(crate) fn apply_staged_changes(
    tx: &Connection,
    covered: &[(&'static str, Option<&'static str>)],
    cover_history: bool,
    cover_trash: bool,
    cover_revisions: bool,
    purge_tombstones: bool,
) -> Result<(), AppError> {
    let mut entity_deletes = String::new();
    for (kind, sub_kind) in covered {
        match sub_kind {
            Some(sub_kind) => entity_deletes.push_str(&format!(
                "DELETE FROM entity WHERE kind = '{kind}' AND sub_kind = '{sub_kind}'
                  AND id NOT IN (SELECT id FROM temp.stage_entity);\n"
            )),
            None => entity_deletes.push_str(&format!(
                "DELETE FROM entity WHERE kind = '{kind}'
                  AND id NOT IN (SELECT id FROM temp.stage_entity);\n"
            )),
        }
    }
    // 墓碑行（deleted=1）不参与"缺域保留"：整份快照没有列出它们，就说明前端
    // 已经清理过墓碑，旧实现的行为必须保持，否则墓碑会永久留在库里。
    let tombstone_delete = if purge_tombstones {
        "DELETE FROM entity WHERE deleted = 1
           AND id NOT IN (SELECT id FROM temp.stage_entity);\n"
    } else {
        ""
    };
    let history_delete = if cover_history {
        "DELETE FROM history WHERE id NOT IN (SELECT id FROM temp.stage_history);"
    } else {
        ""
    };
    let trash_delete = if cover_trash {
        "DELETE FROM trash WHERE id NOT IN (SELECT id FROM temp.stage_trash);"
    } else {
        ""
    };
    let revision_delete = if cover_revisions {
        "DELETE FROM request_revision
         WHERE (request_id || char(0) || id) NOT IN
               (SELECT request_id || char(0) || id FROM temp.stage_request_revision);"
    } else {
        ""
    };
    tx.execute_batch(
        format!(
            r#"
        INSERT INTO entity SELECT * FROM temp.stage_entity WHERE true
        ON CONFLICT(id) DO UPDATE SET
            kind = excluded.kind,
            parent_id = excluded.parent_id,
            folder_path = excluded.folder_path,
            name = excluded.name,
            method = excluded.method,
            url = excluded.url,
            protocol = excluded.protocol,
            auth = excluded.auth,
            position = excluded.position,
            enabled = excluded.enabled,
            case_group = excluded.case_group,
            sub_kind = excluded.sub_kind,
            updated_at = excluded.updated_at,
            deleted = excluded.deleted,
            data = excluded.data,
            rev = excluded.rev
        WHERE entity.kind IS NOT excluded.kind
           OR entity.parent_id IS NOT excluded.parent_id
           OR entity.folder_path IS NOT excluded.folder_path
           OR entity.name IS NOT excluded.name
           OR entity.method IS NOT excluded.method
           OR entity.url IS NOT excluded.url
           OR entity.protocol IS NOT excluded.protocol
           OR entity.auth IS NOT excluded.auth
           OR entity.position IS NOT excluded.position
           OR entity.enabled IS NOT excluded.enabled
           OR entity.case_group IS NOT excluded.case_group
           OR entity.sub_kind IS NOT excluded.sub_kind
           OR entity.updated_at IS NOT excluded.updated_at
           OR entity.deleted IS NOT excluded.deleted
           OR entity.data IS NOT excluded.data;
        {entity_deletes}
        {tombstone_delete}

        INSERT INTO history SELECT * FROM temp.stage_history WHERE true
        ON CONFLICT(id) DO UPDATE SET at = excluded.at, data = excluded.data
        WHERE history.at IS NOT excluded.at OR history.data IS NOT excluded.data;
        {history_delete}

        INSERT INTO trash SELECT * FROM temp.stage_trash WHERE true
        ON CONFLICT(id) DO UPDATE SET deleted_at = excluded.deleted_at, data = excluded.data
        WHERE trash.deleted_at IS NOT excluded.deleted_at OR trash.data IS NOT excluded.data;
        {trash_delete}

        INSERT INTO request_revision SELECT * FROM temp.stage_request_revision WHERE true
        ON CONFLICT(request_id, id) DO UPDATE SET at = excluded.at, data = excluded.data
        WHERE request_revision.at IS NOT excluded.at
           OR request_revision.data IS NOT excluded.data;
        {revision_delete}

        INSERT INTO meta SELECT * FROM temp.stage_meta WHERE true
        ON CONFLICT(key) DO UPDATE SET value = excluded.value
        WHERE meta.value IS NOT excluded.value;
        DELETE FROM meta
        WHERE key NOT IN (SELECT key FROM temp.stage_meta)
          AND key != '{LEGACY_IMPORTED_KEY}';
        "#
        )
        .as_str(),
    )
    .map_err(|error| AppError::Storage(format!("应用增量变更失败: {error}")))
}

/// Map a stored row back to the tombstone kind used by the sync protocol.
pub(crate) fn tombstone_kind<'a>(kind: &str, sub_kind: Option<&'a str>) -> Option<&'a str> {
    match kind {
        KIND_FOLDER => Some("folder"),
        KIND_REQUEST => Some("request"),
        KIND_ENVIRONMENT => Some("environment"),
        KIND_CASE => Some("case"),
        KIND_SCENARIO => Some("scenario"),
        KIND_SUITE => Some("suite"),
        KIND_ARTIFACT => sub_kind,
        _ => None,
    }
}

pub(crate) fn rebuild_snapshot(conn: &Connection) -> Result<Value, AppError> {
    let mut statement = conn
        .prepare("SELECT id, kind, parent_id, folder_path, name, method, url, protocol, auth, enabled, case_group, sub_kind, updated_at, deleted, data FROM entity ORDER BY kind, position, id")
        .map_err(|error| AppError::Storage(format!("读取行失败: {error}")))?;
    let rows = statement
        .query_map([], |row| {
            Ok(RowRecord {
                id: row.get(0)?,
                kind: row.get(1)?,
                parent_id: row.get(2)?,
                folder_path: row.get(3)?,
                name: row.get(4)?,
                method: row.get(5)?,
                url: row.get(6)?,
                protocol: row.get(7)?,
                auth: row.get(8)?,
                enabled: row.get(9)?,
                case_group: row.get(10)?,
                sub_kind: row.get(11)?,
                updated_at: row.get(12)?,
                deleted: row.get::<_, i64>(13)? != 0,
                data: row.get(14)?,
            })
        })
        .map_err(|error| AppError::Storage(format!("读取行失败: {error}")))?;

    let mut folders: Vec<(String, Value)> = Vec::new();
    let mut items_by_folder: std::collections::HashMap<String, Vec<Value>> =
        std::collections::HashMap::new();
    let mut environments: Vec<Value> = Vec::new();
    let mut cases: Vec<Value> = Vec::new();
    let mut scenarios: Vec<Value> = Vec::new();
    let mut suites: Vec<Value> = Vec::new();
    let mut doc_pages: Vec<Value> = Vec::new();
    let mut data_models: Vec<Value> = Vec::new();
    let mut script_library: Vec<Value> = Vec::new();
    let mut code_templates: Vec<Value> = Vec::new();
    let mut db_connections: Vec<Value> = Vec::new();
    let mut mcp_servers: Vec<Value> = Vec::new();
    let mut tombstones: Vec<Value> = Vec::new();

    for record in rows {
        let record = record.map_err(|error| AppError::Storage(format!("读取行失败: {error}")))?;
        if record.deleted {
            if let Some(kind) = tombstone_kind(&record.kind, record.sub_kind.as_deref()) {
                tombstones.push(json!({
                    "kind": kind,
                    "id": record.id,
                    "updatedAt": record.updated_at,
                }));
            }
            continue; // tombstones never reach the live snapshot objects
        }
        let data = parse_data(&record.data)?;
        let mut item = match data {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        item.insert("id".into(), json!(record.id));
        item.insert("name".into(), json!(record.name));
        item.insert("updatedAt".into(), json!(record.updated_at));
        match record.kind.as_str() {
            KIND_FOLDER => {
                let mut folder = Map::new();
                folder.insert("id".into(), json!(record.id));
                folder.insert("name".into(), json!(record.name));
                folder.insert("updatedAt".into(), json!(record.updated_at));
                if let Some(auth) = record.auth {
                    folder.insert("auth".into(), serde_json::from_str(&auth).unwrap_or(Value::Null));
                }
                // 集合行 data payload 里的扩展字段（空文件夹列表、集合变量、
                // 文件夹配置、集合级脚本）原样读回。
                for key in ["folders", "variables", "folderConfigs", "preScript", "postScript"] {
                    if let Some(value) = item.get(key).cloned()
                        && !value.is_null()
                    {
                        folder.insert(key.into(), value);
                    }
                }
                folder.insert("items".into(), json!([]));
                folders.push((record.id.clone(), Value::Object(folder)));
            }
            KIND_REQUEST => {
                item.insert("folder".into(), json!(record.folder_path));
                item.insert("method".into(), json!(record.method.clone().unwrap_or_else(|| "GET".into())));
                item.insert("url".into(), json!(record.url.clone().unwrap_or_default()));
                item.insert(
                    "protocol".into(),
                    json!(record.protocol.clone().unwrap_or_else(|| "http".into())),
                );
                if let Some(parent) = record.parent_id.clone() {
                    items_by_folder.entry(parent).or_default().push(Value::Object(item));
                }
            }
            KIND_ENVIRONMENT => environments.push(Value::Object(item)),
            KIND_CASE => {
                strip_request_runtime_cache(&mut item);
                item.insert("requestId".into(), json!(record.parent_id.clone().unwrap_or_default()));
                item.insert("group".into(), json!(record.case_group.clone().unwrap_or_else(|| "其他".into())));
                item.insert("enabled".into(), json!(record.enabled));
                cases.push(Value::Object(item));
            }
            KIND_SCENARIO => scenarios.push(Value::Object(item)),
            KIND_SUITE => suites.push(Value::Object(item)),
            KIND_DB_CONNECTION => db_connections.push(Value::Object(item)),
            KIND_MCP_SERVER => mcp_servers.push(Value::Object(item)),
            KIND_ARTIFACT => match record.sub_kind.as_deref() {
                Some("docPage") => {
                    let title = record.name.clone();
                    item.insert("title".into(), json!(title));
                    doc_pages.push(Value::Object(item));
                }
                Some("dataModel") => data_models.push(Value::Object(item)),
                Some("scriptSnippet") => script_library.push(Value::Object(item)),
                Some("codeTemplate") => code_templates.push(Value::Object(item)),
                _ => {}
            },
            _ => {}
        }
    }

    // 把接口行挂回所属集合（保持保存时的顺序）。
    let collections: Vec<Value> = folders
        .into_iter()
        .map(|(folder_id, mut folder)| {
            if let Some(items) = items_by_folder.remove(&folder_id) {
                folder["items"] = Value::Array(items);
            }
            folder
        })
        .collect();

    let mut snapshot = Map::new();
    snapshot.insert("version".into(), json!(1));
    snapshot.insert(
        "seeded".into(),
        meta_value(conn, "seeded")?.unwrap_or(json!(false)),
    );
    snapshot.insert("collections".into(), Value::Array(collections));
    snapshot.insert("environments".into(), Value::Array(environments));
    snapshot.insert(
        "globals".into(),
        meta_value(conn, "globals")?.unwrap_or(json!([])),
    );
    snapshot.insert(
        "localVariables".into(),
        meta_value(conn, "localVariables")?.unwrap_or(json!([])),
    );
    snapshot.insert(
        "activeEnvironmentId".into(),
        meta_value(conn, "activeEnvironmentId")?.unwrap_or(Value::Null),
    );
    snapshot.insert("history".into(), read_simple_rows(conn, "history", "at")?);
    snapshot.insert("cases".into(), Value::Array(cases));
    snapshot.insert("scenarios".into(), Value::Array(scenarios));
    snapshot.insert("trash".into(), read_simple_rows(conn, "trash", "deleted_at")?);
    snapshot.insert(
        "settings".into(),
        meta_value(conn, "settings")?.unwrap_or(json!({
            "timeoutSecs": 30,
            "followRedirects": true,
            "verifyTls": true
        })),
    );
    if let Some(spec) = meta_value(conn, "openapiSpec")? {
        snapshot.insert("openapiSpec".into(), spec);
    }
    if let Some(theme) = meta_value(conn, "theme")?
        && !theme.is_null() {
            snapshot.insert("theme".into(), theme);
        }
    if !suites.is_empty() {
        snapshot.insert("suites".into(), Value::Array(suites));
    }
    if !doc_pages.is_empty() {
        snapshot.insert("docPages".into(), Value::Array(doc_pages));
    }
    if !data_models.is_empty() {
        snapshot.insert("dataModels".into(), Value::Array(data_models));
    }
    if !script_library.is_empty() {
        snapshot.insert("scriptLibrary".into(), Value::Array(script_library));
    }
    if !code_templates.is_empty() {
        snapshot.insert("codeTemplates".into(), Value::Array(code_templates));
    }
    if !db_connections.is_empty() {
        snapshot.insert("dbConnections".into(), Value::Array(db_connections));
    }
    if !mcp_servers.is_empty() {
        snapshot.insert("mcpServers".into(), Value::Array(mcp_servers));
    }
    if !tombstones.is_empty() {
        snapshot.insert("tombstones".into(), Value::Array(tombstones));
    }
    let revisions = read_revisions(conn)?;
    if !revisions.is_null() {
        snapshot.insert("revisions".into(), revisions);
    }
    Ok(Value::Object(snapshot))
}
