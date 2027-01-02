//! 行级增量保存与外部增量读取（WebView 自动保存路径）。

use super::*;
use reqora_core::error::AppError;
use rusqlite::OptionalExtension;
use serde_json::{Map, json};

impl WorkspaceStore {
    /// Same as `save`, but reports how many **live** rows were actually
    /// inserted/updated/deleted. Staging-table writes are excluded, so this
    /// number is a direct measure of how incremental the save was.
    /// Used by the delta tests to assert saves are incremental.
    #[cfg(test)]
    pub(crate) fn save_with_write_count(&self, snapshot: &Value) -> Result<u64, AppError> {
        match self.save_impl(snapshot, None, false)? {
            StoreOutcome::Saved { writes, .. } => Ok(writes),
            // No expected revision was supplied, so a conflict is impossible.
            StoreOutcome::Conflict(_) => Ok(0),
        }
    }

    // ------------------------------------------------- row-level delta ----
    //
    // The WebView auto-save used to carry the entire snapshot (~25 MiB for a
    // real project) across the IPC boundary on every debounced edit, then seal
    // and re-serialize all of it in Rust even though `apply_staged_changes`
    // only wrote a handful of rows. The row-level delta path keeps the same
    // transactional semantics (CAS inside the write transaction, identical
    // `IS NOT` column-diff upserts, single shared revision counter) while
    // making the payload proportional to the edit instead of the workspace.

    /// Optimistic-lock row-level save used by the WebView auto-save loop.
    /// `delta` is the `WorkspaceDeltaPayload` produced by the frontend's
    /// pending-row queue: changed/deleted entity rows plus history / trash /
    /// revision rows and optional meta keys.
    pub fn save_rows_checked(
        &self,
        delta: &Value,
        expected_rev: Option<i64>,
    ) -> Result<SaveResult, AppError> {
        Ok(match self.save_rows_impl(delta, expected_rev)? {
            StoreOutcome::Saved { rev, .. } => SaveResult::Saved(rev),
            StoreOutcome::Conflict(current) => SaveResult::Conflict(current),
        })
    }

    fn save_rows_impl(
        &self,
        delta: &Value,
        expected_rev: Option<i64>,
    ) -> Result<StoreOutcome, AppError> {
        let object = delta
            .as_object()
            .ok_or_else(|| AppError::Storage("行级保存载荷必须是 JSON 对象".into()))?;
        let empty_map = Map::new();
        let rows = object.get("rows").and_then(Value::as_object).unwrap_or(&empty_map);

        // Seal every row BEFORE opening the write transaction: field-level
        // AES-GCM is CPU work we do not need to hold the write lock for. The
        // row objects carry the same key names as the corresponding snapshot
        // entities, so `vault.seal` encrypts exactly the paths the full-save
        // path encrypts and `vault.open` decrypts them unchanged.
        let mut staged: Vec<StagedEntityRow> = Vec::new();
        for (domain, items) in rows {
            let (kind, domain_sub_kind) = delta_domain_kind(domain)
                .ok_or_else(|| AppError::Storage(format!("未知的行域: {domain}")))?;
            let items = items
                .as_array()
                .ok_or_else(|| AppError::Storage(format!("行域 {domain} 必须是数组")))?;
            for (position, row) in items.iter().enumerate() {
                let row = row
                    .as_object()
                    .ok_or_else(|| AppError::Storage(format!("行域 {domain} 的行必须是对象")))?;
                let id = str_field(row, "id");
                if id.is_empty() {
                    return Err(AppError::Storage(format!("行域 {domain} 存在缺少 id 的行")));
                }
                // artifacts 是行模型统一后的共享域：四种构件共用一张表，子类型
                // 由每行的 `kind` 字段决定（前端 artifactToRow 输出），不能再像
                // 旧版那样按域名固定 sub_kind。其余域仍用域级映射。
                let sub_kind: Option<&'static str> = if domain == "artifacts" {
                    let row_kind = str_field(row, "kind");
                    Some(artifact_sub_kind(&row_kind).ok_or_else(|| {
                        AppError::Storage(format!(
                            "行域 artifacts 存在未知 kind: {row_kind}"
                        ))
                    })?)
                } else {
                    domain_sub_kind
                };
                let sealed = self.vault.seal(&Value::Object(row.clone()))?;
                let sealed_row = sealed
                    .as_object()
                    .ok_or_else(|| AppError::Storage(format!("行 {domain}:{id} 密封后不是对象")))?;
                let data_value = sealed_row.get("data").cloned().unwrap_or_else(|| json!({}));
                let data = serde_json::to_string(&data_value)
                    .map_err(|error| AppError::Storage(format!("序列化行数据失败 ({id}): {error}")))?;
                if data.len() > MAX_ROW_DATA_BYTES {
                    return Err(AppError::Storage(format!(
                        "行 {domain}:{id} 的数据 {} MiB 超过单行上限 {} MiB",
                        data.len() / (1024 * 1024),
                        MAX_ROW_DATA_BYTES / (1024 * 1024),
                    )));
                }
                let auth = match sealed_row.get("auth") {
                    Some(Value::Null) | None => None,
                    Some(value) => Some(
                        serde_json::to_string(value)
                            .map_err(|error| AppError::Storage(format!("序列化鉴权失败 ({id}): {error}")))?,
                    ),
                };
                staged.push(StagedEntityRow {
                    id,
                    kind,
                    sub_kind: sub_kind.map(str::to_string),
                    parent_id: parent_id_of(domain, row),
                    folder_path: str_field(row, "folderPath"),
                    name: str_field(row, "name"),
                    method: opt_str_field(row, "method"),
                    url: opt_str_field(row, "url"),
                    protocol: opt_str_field(row, "protocol"),
                    auth,
                    // 行自带的 position 是权威顺序（前端按集合内下标 / 域内下标
                    // 生成）；数组下标只作为旧载荷缺字段时的兜底。忽略它会把这
                    // 一行写成 0，导致重开项目后接口/集合顺序错乱。
                    position: row
                        .get("position")
                        .and_then(Value::as_i64)
                        .unwrap_or(position as i64),
                    enabled: bool_field_or(row, "enabled", true),
                    case_group: opt_str_field(row, "caseGroup"),
                    updated_at: row_updated_at(row.get("updatedAt")),
                    deleted: row.get("deleted").and_then(Value::as_bool).unwrap_or(false),
                    data,
                });
            }
        }

        // 位置专用紧凑行：`[id, position]` 元组 + 统一时间戳。没有实体内容
        // 需要密封，事务里只更新 position / updated_at / rev 三列。
        let mut staged_positions: Vec<PositionPatch> = Vec::new();
        if let Some(positions) = object.get("positions").and_then(Value::as_object) {
            let at = positions
                .get("at")
                .and_then(Value::as_i64)
                .unwrap_or_else(|| crate::logging::now_millis() as i64);
            let domains = positions
                .get("rows")
                .and_then(Value::as_object)
                .unwrap_or(&empty_map);
            for (domain, items) in domains {
                let (kind, domain_sub_kind) = delta_domain_kind(domain)
                    .ok_or_else(|| AppError::Storage(format!("未知的位置行域: {domain}")))?;
                let items = items
                    .as_array()
                    .ok_or_else(|| AppError::Storage(format!("位置行域 {domain} 必须是数组")))?;
                for item in items {
                    let pair = item.as_array().ok_or_else(|| {
                        AppError::Storage("位置行必须是 [id, position] 元组".into())
                    })?;
                    let id = pair.first().and_then(Value::as_str).unwrap_or("");
                    if id.is_empty() {
                        return Err(AppError::Storage(format!(
                            "位置行域 {domain} 存在缺少 id 的行"
                        )));
                    }
                    let position = pair.get(1).and_then(Value::as_i64).unwrap_or(0);
                    staged_positions.push(PositionPatch {
                        id: id.to_string(),
                        kind,
                        sub_kind: domain_sub_kind,
                        position,
                        updated_at: at,
                    });
                }
            }
        }

        // 辅助行（history / trash / revisions）与 meta：同样先密封。
        let mut staged_history: Vec<(String, i64, String)> = Vec::new();
        for entry in delta_array(object, "history") {
            let entry = entry
                .as_object()
                .ok_or_else(|| AppError::Storage("history 行必须是对象".into()))?;
            let id = str_field(entry, "id");
            let sealed = self.vault.seal(&Value::Object(entry.clone()))?;
            staged_history.push((
                id,
                entry.get("at").and_then(Value::as_i64).unwrap_or(0),
                serde_json::to_string(&sealed)
                    .map_err(|error| AppError::Storage(format!("序列化历史失败: {error}")))?,
            ));
        }
        let mut staged_trash: Vec<(String, i64, String)> = Vec::new();
        for entry in delta_array(object, "trash") {
            let entry = entry
                .as_object()
                .ok_or_else(|| AppError::Storage("trash 行必须是对象".into()))?;
            let id = str_field(entry, "id");
            let sealed = self.vault.seal(&Value::Object(entry.clone()))?;
            staged_trash.push((
                id,
                entry.get("deletedAt").and_then(Value::as_i64).unwrap_or(0),
                serde_json::to_string(&sealed)
                    .map_err(|error| AppError::Storage(format!("序列化回收站失败: {error}")))?,
            ));
        }
        let mut staged_revisions: Vec<(String, String, i64, String)> = Vec::new();
        for entry in delta_array(object, "revisions") {
            let entry = entry
                .as_object()
                .ok_or_else(|| AppError::Storage("revision 行必须是对象".into()))?;
            let id = str_field(entry, "id");
            let request_id = str_field(entry, "requestId");
            let sealed = self.vault.seal(&Value::Object(entry.clone()))?;
            staged_revisions.push((
                request_id,
                id,
                entry.get("at").and_then(Value::as_i64).unwrap_or(0),
                serde_json::to_string(&sealed)
                    .map_err(|error| AppError::Storage(format!("序列化修订失败: {error}")))?,
            ));
        }
        let mut staged_meta: Vec<(String, String)> = Vec::new();
        if let Some(meta) = object.get("meta").and_then(Value::as_object) {
            for (key, value) in meta {
                // 与整份保存一致：meta 值同样经过凭据密封。
                let sealed = self.vault.seal(value)?;
                staged_meta.push((
                    key.clone(),
                    serde_json::to_string(&sealed)
                        .map_err(|error| AppError::Storage(format!("序列化 meta 失败: {error}")))?,
                ));
            }
        }

        let history_deletes = string_list(object, "historyDeletes");
        let trash_deletes = string_list(object, "trashDeletes");
        let revision_deletes = object
            .get("revisionDeletes")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let request_id = item.get("requestId").and_then(Value::as_str)?;
                        let id = item.get("id").and_then(Value::as_str)?;
                        Some((request_id.to_string(), id.to_string()))
                    })
                    .collect::<Vec<(String, String)>>()
            })
            .unwrap_or_default();

        let max_bytes = self.max_bytes();
        self.with_conn(|conn| {
            save_rows_transaction(
                conn,
                &staged,
                &staged_positions,
                &staged_history,
                &staged_trash,
                &staged_revisions,
                &staged_meta,
                &history_deletes,
                &trash_deletes,
                &revision_deletes,
                expected_rev,
                max_bytes,
            )
        })
        .map(|(_, outcome)| outcome)
    }

    // ------------------------------------------------- external delta ----

    /// 外部增量刷新（WebView 变更轮询用）：返回自 `from_rev` 以来变化的全部
    /// 实体（已装配、已解密）。`reset: true` 表示调用方的版本号领先于数据库
    /// （例如项目库被整体替换），此时只能整份重载。
    pub fn workspace_delta(&self, from_rev: i64) -> Result<Value, AppError> {
        let vault = &self.vault;
        self.with_conn(|conn| {
            let current = read_workspace_rev(conn)?;
            if from_rev > current.rev {
                return Ok(json!({
                    "reset": true,
                    "rev": current.rev,
                    "writer": current.writer,
                }));
            }
            read_changed_entities(conn, vault, from_rev, &current)
        })
        .map(|(_, payload)| payload)
    }

    /// 单实体详情读取（阶段 2 的按需详情入口）：只查一行、只解密这一行，
    /// 装配规则与整份读取 / 增量读取一致。
    pub fn get_entity(&self, kind: &str, id: &str) -> Result<Value, AppError> {
        let vault = &self.vault;
        self.with_conn(|conn| {
            let mut statement = conn
                .prepare(
                    "SELECT id, kind, parent_id, folder_path, name, method, url, protocol, auth,
                            enabled, case_group, sub_kind, updated_at, deleted, data
                     FROM entity WHERE id = ?1",
                )
                .map_err(|error| AppError::Storage(format!("读取实体失败: {error}")))?;
            let record = statement
                .query_row([id], |row| {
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
                .optional()
                .map_err(|error| AppError::Storage(format!("读取实体失败: {error}")))?
                .ok_or_else(|| AppError::Storage(format!("实体不存在: {kind}/{id}")))?;

            if record.deleted {
                return Ok(json!({
                    "kind": tombstone_kind(&record.kind, record.sub_kind.as_deref()),
                    "id": record.id,
                    "updatedAt": record.updated_at,
                    "deleted": true,
                }));
            }
            if domain_of_row(&record.kind, record.sub_kind.as_deref()).is_none() {
                return Err(AppError::Storage(format!("实体类型不受支持: {}", record.kind)));
            }

            let mut item = match parse_data(&record.data)? {
                Value::Object(map) => map,
                _ => Map::new(),
            };
            item.insert("id".into(), json!(record.id));
            item.insert("name".into(), json!(record.name));
            item.insert("updatedAt".into(), json!(record.updated_at));
            match record.kind.as_str() {
                KIND_FOLDER => {
                    if let Some(auth) = record.auth {
                        item.insert("auth".into(), serde_json::from_str(&auth).unwrap_or(Value::Null));
                    }
                    item.entry("items".to_string()).or_insert_with(|| json!([]));
                }
                KIND_REQUEST => {
                    item.insert("folder".into(), json!(record.folder_path));
                    item.insert("method".into(), json!(record.method.unwrap_or_else(|| "GET".into())));
                    item.insert("url".into(), json!(record.url.unwrap_or_default()));
                    item.insert("protocol".into(), json!(record.protocol.unwrap_or_else(|| "http".into())));
                }
                KIND_CASE => {
                    strip_request_runtime_cache(&mut item);
                    item.insert("requestId".into(), json!(record.parent_id.unwrap_or_default()));
                    item.insert("group".into(), json!(record.case_group.unwrap_or_else(|| "其他".into())));
                    item.insert("enabled".into(), json!(record.enabled));
                }
                KIND_ARTIFACT if record.sub_kind.as_deref() == Some("docPage") => {
                    item.insert("title".into(), json!(record.name));
                }
                _ => {}
            }
            vault.open(&Value::Object(item))
        })
        .map(|(_, value)| value)
    }
}

/// 行级载荷的域 → `entity.kind` / `sub_kind`（与 store_snapshot 的落库映射一致）。
pub(crate) fn delta_domain_kind(domain: &str) -> Option<(&'static str, Option<&'static str>)> {
    match domain {
        "folders" => Some((KIND_FOLDER, None)),
        "requests" => Some((KIND_REQUEST, None)),
        "environments" => Some((KIND_ENVIRONMENT, None)),
        "cases" => Some((KIND_CASE, None)),
        "scenarios" => Some((KIND_SCENARIO, None)),
        "suites" => Some((KIND_SUITE, None)),
        // 行模型统一域：四种共享构件合并为一个 artifacts 数组，sub_kind 由
        // 每行自带的 `kind` 决定（见 artifact_sub_kind）。旧的四个独立域名
        // 仍保留，兼容尚未迁移的调用方。
        "artifacts" => Some((KIND_ARTIFACT, None)),
        "docPages" => Some((KIND_ARTIFACT, Some("docPage"))),
        "dataModels" => Some((KIND_ARTIFACT, Some("dataModel"))),
        "scriptLibrary" => Some((KIND_ARTIFACT, Some("scriptSnippet"))),
        "codeTemplates" => Some((KIND_ARTIFACT, Some("codeTemplate"))),
        "dbConnections" => Some((KIND_DB_CONNECTION, None)),
        "mcpServers" => Some((KIND_MCP_SERVER, None)),
        _ => None,
    }
}

/// artifacts 行内 `kind` → `entity.sub_kind`，与前端 ArtifactRow["kind"] 及
/// store_snapshot / domain_of_row 的子类型字面量保持一致。
pub(crate) fn artifact_sub_kind(kind: &str) -> Option<&'static str> {
    match kind {
        "docPage" => Some("docPage"),
        "dataModel" => Some("dataModel"),
        "scriptSnippet" => Some("scriptSnippet"),
        "codeTemplate" => Some("codeTemplate"),
        _ => None,
    }
}

fn delta_array<'a>(object: &'a Map<String, Value>, key: &str) -> Vec<&'a Value> {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().collect())
        .unwrap_or_default()
}

pub(crate) fn string_list(object: &Map<String, Value>, key: &str) -> Vec<String> {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// request 行的父集合列；其他域一律 None（用例的 parent_id 是 requestId，
/// 由 `caseToRow` 的 requestId 字段承担，domain 判断在此统一处理）。
pub(crate) fn parent_id_of(domain: &str, row: &Map<String, Value>) -> Option<String> {
    match domain {
        "requests" => Some(str_field(row, "folderId")),
        "cases" => Some(str_field(row, "requestId")),
        _ => None,
    }
}

fn upsert_entity_row(tx: &Connection, row: &StagedEntityRow, rev: i64) -> Result<(), AppError> {
    tx.execute(
        r#"INSERT INTO entity
           (id, kind, parent_id, folder_path, name, method, url, protocol, auth,
            position, enabled, case_group, sub_kind, updated_at, deleted, data, rev)
           VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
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
           OR entity.data IS NOT excluded.data"#,
        rusqlite::params![
            row.id,
            row.kind,
            row.parent_id,
            row.folder_path,
            row.name,
            row.method,
            row.url,
            row.protocol,
            row.auth,
            row.position,
            row.enabled as i64,
            row.case_group,
            row.sub_kind,
            row.updated_at,
            row.deleted as i64,
            row.data,
            rev,
        ],
    )
    .map_err(|error| AppError::Storage(format!("写入行失败 ({}:{}): {error}", row.kind, row.id)))?;
    Ok(())
}

/// 紧凑位置行：只更新排序相关的三列，其它列（尤其加密后的 data）保持原样。
/// 找不到行或 id 属于别的域时报错，避免拖拽重排静默丢位置。
fn update_position_row(tx: &Connection, patch: &PositionPatch, rev: i64) -> Result<(), AppError> {
    let changed = tx
        .execute(
            r#"UPDATE entity
                  SET position = ?2, updated_at = ?3, rev = ?4
                WHERE id = ?1
                  AND kind = ?5
                  AND (?6 IS NULL OR sub_kind = ?6)
                  AND deleted = 0"#,
            rusqlite::params![
                patch.id,
                patch.position,
                patch.updated_at,
                rev,
                patch.kind,
                patch.sub_kind,
            ],
        )
        .map_err(|error| {
            AppError::Storage(format!("更新位置行失败 ({}:{}): {error}", patch.kind, patch.id))
        })?;
    if changed == 0 {
        return Err(AppError::Storage(format!(
            "位置行不存在或已删除 ({}:{})",
            patch.kind, patch.id
        )));
    }
    Ok(())
}

/// 单域数量上限（与 validate_snapshot 保持一致；墓碑行不计入）。
pub(crate) fn delta_kind_cap(kind: &str) -> Option<usize> {
    match kind {
        KIND_FOLDER => Some(MAX_COLLECTIONS),
        KIND_ENVIRONMENT => Some(MAX_ENVIRONMENTS),
        KIND_CASE => Some(MAX_CASES),
        KIND_SCENARIO => Some(MAX_SCENARIOS),
        KIND_MCP_SERVER => Some(MAX_MCP_SERVERS),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn save_rows_transaction(
    conn: &mut Connection,
    staged: &[StagedEntityRow],
    staged_positions: &[PositionPatch],
    staged_history: &[(String, i64, String)],
    staged_trash: &[(String, i64, String)],
    staged_revisions: &[(String, String, i64, String)],
    staged_meta: &[(String, String)],
    history_deletes: &[String],
    trash_deletes: &[String],
    revision_deletes: &[(String, String)],
    expected_rev: Option<i64>,
    // 行级保存沿用整份保存的"工作区上限"，避免绕过设置里的存储上限无限增长。
    max_bytes: usize,
) -> Result<StoreOutcome, AppError> {
    let tx = conn
        .transaction()
        .map_err(|error| AppError::Storage(format!("开启事务失败: {error}")))?;

    // CAS 与整份保存一致：在写事务内、持有 SQLite 写锁后校验，任何在读取
    // 基线之后提交的外部写入都会被识别为 Conflict 且一行不写。
    let current = read_workspace_rev(&tx)?;
    if let Some(expected) = expected_rev
        && expected != current.rev {
            return Ok(StoreOutcome::Conflict(current));
        }

    // 数量上限：只在插入新行时校验（墓碑行不计入活行数）。
    for row in staged {
        if let Some(cap) = delta_kind_cap(row.kind) {
            if row.deleted {
                continue;
            }
            let exists: bool = tx
                .query_row(
                    "SELECT 1 FROM entity WHERE id = ?1 AND deleted = 0",
                    rusqlite::params![row.id],
                    |_| Ok(true),
                )
                .optional()
                .map_err(|error| AppError::Storage(format!("检查行存在性失败: {error}")))?
                .unwrap_or(false);
            if exists {
                continue;
            }
            let count: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM entity WHERE kind = ?1 AND deleted = 0",
                    rusqlite::params![row.kind],
                    |row| row.get(0),
                )
                .map_err(|error| AppError::Storage(format!("统计行数失败: {error}")))?;
            if count as usize >= cap {
                return Err(AppError::Storage(format!(
                    "{} 类型的实体数已达上限 {cap}，本次保存已跳过；请先清理数据",
                    row.kind
                )));
            }
        }
    }

    // 行级水位：本次 delta 触碰的行都标成新版本号（CAS 通过后的 current+1）。
    let new_rev = current.rev + 1;
    // 记下写入前的物理占用：容量门禁只拦"继续变大"，已超限的库仍能删除数据。
    let size_before = live_storage_bytes(&tx)?;
    let before = tx.total_changes();
    for row in staged {
        upsert_entity_row(&tx, row, new_rev)?;
    }
    for patch in staged_positions {
        update_position_row(&tx, patch, new_rev)?;
    }

    for (id, at, data) in staged_history {
        tx.execute(
            "INSERT INTO history (id, at, data) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET at = excluded.at, data = excluded.data
             WHERE history.at IS NOT excluded.at OR history.data IS NOT excluded.data",
            rusqlite::params![id, at, data],
        )
        .map_err(|error| AppError::Storage(format!("写入历史失败 ({id}): {error}")))?;
    }
    for id in history_deletes {
        tx.execute("DELETE FROM history WHERE id = ?1", rusqlite::params![id])
            .map_err(|error| AppError::Storage(format!("删除历史失败 ({id}): {error}")))?;
    }

    for (id, deleted_at, data) in staged_trash {
        tx.execute(
            "INSERT INTO trash (id, deleted_at, data) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET deleted_at = excluded.deleted_at, data = excluded.data
             WHERE trash.deleted_at IS NOT excluded.deleted_at OR trash.data IS NOT excluded.data",
            rusqlite::params![id, deleted_at, data],
        )
        .map_err(|error| AppError::Storage(format!("写入回收站失败 ({id}): {error}")))?;
    }
    for id in trash_deletes {
        tx.execute("DELETE FROM trash WHERE id = ?1", rusqlite::params![id])
            .map_err(|error| AppError::Storage(format!("删除回收站行失败 ({id}): {error}")))?;
    }

    for (request_id, id, at, data) in staged_revisions {
        tx.execute(
            "INSERT INTO request_revision (request_id, id, at, data) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(request_id, id) DO UPDATE SET at = excluded.at, data = excluded.data
             WHERE request_revision.at IS NOT excluded.at
                OR request_revision.data IS NOT excluded.data",
            rusqlite::params![request_id, id, at, data],
        )
        .map_err(|error| AppError::Storage(format!("写入修订失败 ({request_id}/{id}): {error}")))?;
    }
    for (request_id, id) in revision_deletes {
        tx.execute(
            "DELETE FROM request_revision WHERE request_id = ?1 AND id = ?2",
            rusqlite::params![request_id, id],
        )
        .map_err(|error| AppError::Storage(format!("删除修订失败 ({request_id}/{id}): {error}")))?;
    }

    // meta：只 upsert 载荷显式提供的键，绝不删除其他键（delta 不负责 meta 生命周期）。
    for (key, value) in staged_meta {
        tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value
             WHERE meta.value IS NOT excluded.value",
            rusqlite::params![key, value],
        )
        .map_err(|error| AppError::Storage(format!("写入 meta 失败 ({key}): {error}")))?;
    }

    // 辅助表的水位：增量读取只回实体行，命中这些表时前端必须整份重载，
    // 否则 MCP / CLI 对历史、回收站、修订、meta 的写入会被静默漏掉。
    // 先统计有效写入，水位记录属于事务内部簿记，不算一次数据写入。
    let live_writes = tx.total_changes() - before;
    let mut aux_changed: Vec<&str> = Vec::new();
    if !staged_history.is_empty() || !history_deletes.is_empty() {
        aux_changed.push("history");
    }
    if !staged_trash.is_empty() || !trash_deletes.is_empty() {
        aux_changed.push("trash");
    }
    if !staged_revisions.is_empty() || !revision_deletes.is_empty() {
        aux_changed.push("revisions");
    }
    if !staged_meta.is_empty() {
        aux_changed.push("meta");
    }
    mark_aux_changed(&tx, &aux_changed, new_rev)?;

    // 行级保存也要执行总容量门禁（整份保存检查的是序列化后的快照大小）。
    // 用页数估算物理占用：O(1)，不扫描行内容；事务回滚即等于本次保存未发生。
    ensure_within_workspace_limit(&tx, max_bytes, size_before)?;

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

/// 存储行 → 前端快照域。与 snapshot → rows 转换互为镜像，增量载荷因此可以
/// 直接合并进内存快照。
pub(crate) fn domain_of_row(kind: &str, sub_kind: Option<&str>) -> Option<&'static str> {
    match kind {
        KIND_FOLDER => Some("collections"),
        KIND_REQUEST => Some("requests"),
        KIND_ENVIRONMENT => Some("environments"),
        KIND_CASE => Some("cases"),
        KIND_SCENARIO => Some("scenarios"),
        KIND_SUITE => Some("suites"),
        KIND_ARTIFACT => match sub_kind {
            Some("docPage") => Some("docPages"),
            Some("dataModel") => Some("dataModels"),
            Some("scriptSnippet") => Some("scriptLibrary"),
            Some("codeTemplate") => Some("codeTemplates"),
            _ => None,
        },
        KIND_DB_CONNECTION => Some("dbConnections"),
        KIND_MCP_SERVER => Some("mcpServers"),
        _ => None,
    }
}

/// 自 `from_rev` 以来被写过的辅助表（history / trash / revisions / meta）。
/// 这些表没有实体行可以增量合并，前端拿到非空列表时直接整份重载。
pub(crate) fn read_changed_aux(conn: &Connection, from_rev: i64) -> Result<Vec<String>, AppError> {
    let mut statement = conn
        .prepare("SELECT name FROM aux_rev WHERE rev > ?1 ORDER BY name")
        .map_err(|error| AppError::Storage(format!("读取辅助表增量失败: {error}")))?;
    let rows = statement
        .query_map(rusqlite::params![from_rev], |row| row.get::<_, String>(0))
        .map_err(|error| AppError::Storage(format!("读取辅助表增量失败: {error}")))?;
    let mut names = Vec::new();
    for row in rows {
        names.push(row.map_err(|error| AppError::Storage(format!("读取辅助表增量失败: {error}")))?);
    }
    Ok(names)
}

/// 读取 `rev > from_rev` 的全部实体行，按 rebuild_snapshot 的逐 kind 分支
/// 装配成前端可直接使用的实体，凭据信封经 vault 解密后返回。
/// 结果 = `{ rev, writer, entries: [...] }`；条目分两类：
///  - `{ domain, position, parentId, item }` —— 变化/新增的活实体；
///  - `{ domain, deleted: true, tombstone }` —— 新出现的墓碑行。
///
/// `auxChanged` 为真表示 history / trash / revisions / meta 也有变化，调用方
/// 不能只合并条目，必须整份重载才能看到这些辅助数据。
pub(crate) fn read_changed_entities(
    conn: &Connection,
    vault: &Vault,
    from_rev: i64,
    current: &WorkspaceRev,
) -> Result<Value, AppError> {
    let mut statement = conn
        .prepare(
            "SELECT id, kind, parent_id, folder_path, name, method, url, protocol, auth,
                    enabled, case_group, sub_kind, updated_at, deleted, data, position
             FROM entity WHERE rev > ?1 ORDER BY kind, position, id",
        )
        .map_err(|error| AppError::Storage(format!("读取增量行失败: {error}")))?;
    let rows = statement
        .query_map(rusqlite::params![from_rev], |row| {
            Ok((
                RowRecord {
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
                },
                row.get::<_, i64>(15)?,
            ))
        })
        .map_err(|error| AppError::Storage(format!("读取增量行失败: {error}")))?;

    let mut entities: Vec<DeltaEntity> = Vec::new();
    let mut tombstones: Vec<DeltaTombstone> = Vec::new();
    for row in rows {
        let (record, position) =
            row.map_err(|error| AppError::Storage(format!("读取增量行失败: {error}")))?;
        let domain = match domain_of_row(&record.kind, record.sub_kind.as_deref()) {
            Some(domain) => domain,
            // rebuild_snapshot 同样跳过无法路由的行（未知 sub_kind / 类型），
            // 增量路径保持一致：这类行本来就不进快照。
            None => continue,
        };
        if record.deleted {
            if let Some(kind) = tombstone_kind(&record.kind, record.sub_kind.as_deref()) {
                tombstones.push(DeltaTombstone {
                    domain,
                    tombstone: json!({
                        "kind": kind,
                        "id": record.id,
                        "updatedAt": record.updated_at,
                    }),
                });
            }
            continue;
        }
        let data = parse_data(&record.data)?;
        let mut item = match data {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        item.insert("id".into(), json!(record.id));
        item.insert("name".into(), json!(record.name));
        item.insert("updatedAt".into(), json!(record.updated_at));
        let parent_id = match record.kind.as_str() {
            KIND_FOLDER => {
                let mut folder = Map::new();
                folder.insert("id".into(), json!(record.id));
                folder.insert("name".into(), json!(record.name));
                folder.insert("updatedAt".into(), json!(record.updated_at));
                if let Some(auth) = record.auth {
                    folder.insert(
                        "auth".into(),
                        serde_json::from_str(&auth).unwrap_or(Value::Null),
                    );
                }
                // 集合行 data payload 的扩展字段（空文件夹、集合变量、文件夹
                // 配置、集合脚本）原样读回，与整份快照读取保持一致。
                for key in ["folders", "variables", "folderConfigs", "preScript", "postScript"] {
                    if let Some(value) = item.get(key).cloned()
                        && !value.is_null()
                    {
                        folder.insert(key.into(), value);
                    }
                }
                folder.insert("items".into(), json!([]));
                entities.push(DeltaEntity {
                    domain,
                    position,
                    parent_id: None,
                    item: Value::Object(folder),
                });
                continue;
            }
            KIND_REQUEST => {
                item.insert("folder".into(), json!(record.folder_path));
                item.insert(
                    "method".into(),
                    json!(record.method.clone().unwrap_or_else(|| "GET".into())),
                );
                item.insert("url".into(), json!(record.url.clone().unwrap_or_default()));
                item.insert(
                    "protocol".into(),
                    json!(record.protocol.clone().unwrap_or_else(|| "http".into())),
                );
                record.parent_id.clone()
            }
            KIND_CASE => {
                strip_request_runtime_cache(&mut item);
                item.insert(
                    "requestId".into(),
                    json!(record.parent_id.clone().unwrap_or_default()),
                );
                item.insert(
                    "group".into(),
                    json!(record.case_group.clone().unwrap_or_else(|| "其他".into())),
                );
                item.insert("enabled".into(), json!(record.enabled));
                record.parent_id.clone()
            }
            KIND_ARTIFACT if record.sub_kind.as_deref() == Some("docPage") => {
                let title = record.name.clone();
                item.insert("title".into(), json!(title));
                None
            }
            _ => None,
        };
        entities.push(DeltaEntity { domain, position, parent_id, item: Value::Object(item) });
    }

    let mut entries = Vec::with_capacity(entities.len() + tombstones.len());
    for entity in entities {
        let opened = vault.open(&entity.item)?;
        entries.push(json!({
            "domain": entity.domain,
            "position": entity.position,
            "parentId": entity.parent_id,
            "item": opened,
        }));
    }
    for tombstone in tombstones {
        entries.push(json!({
            "domain": tombstone.domain,
            "deleted": true,
            "tombstone": tombstone.tombstone,
        }));
    }
    let aux_tables = read_changed_aux(conn, from_rev)?;
    Ok(json!({
        "rev": current.rev,
        "writer": current.writer,
        "entries": entries,
        "auxChanged": !aux_tables.is_empty(),
        "auxTables": aux_tables,
    }))
}
