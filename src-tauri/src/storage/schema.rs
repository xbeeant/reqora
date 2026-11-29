//! 表结构 DDL、建表与迁移，以及共享版本号/辅助表水位维护。

use super::*;
use reqora_core::error::AppError;

/// Same row model as the backend's `ws_entity` schema, minus the
/// project dimension (one database per project), plus local-only tables.
/// The three-way-merge ancestor is a separate table, never `meta`: saving a
/// workspace snapshot replaces every `meta` row that the staged set does not
/// contain (`apply_staged_changes`), which would silently wipe a baseline.
pub(crate) const SYNC_BASELINE_DDL: &str = r#"
        CREATE TABLE IF NOT EXISTS sync_baseline (
            project_key TEXT PRIMARY KEY,
            payload     TEXT NOT NULL,
            updated_at  INTEGER NOT NULL
        );
        "#;

/// Optimistic-lock counter for the whole project database.
///
/// The desktop keeps the entire snapshot in WebView memory and rewrites rows
/// on auto-save, while the MCP server / CLI write individual rows into the
/// same SQLite file. Without a shared revision, a desktop save silently
/// overwrites out-of-process writes. Both writers bump this single counter in
/// the same transaction as their row changes; the desktop passes the revision
/// it loaded (`expectedRev`) and refuses to write when it is stale.
///
/// Deliberately NOT a `meta` row: `apply_staged_changes` deletes every meta
/// key that is not part of the staged snapshot.
const WORKSPACE_REV_DDL: &str = r#"
        CREATE TABLE IF NOT EXISTS workspace_rev (
            id          INTEGER PRIMARY KEY CHECK (id = 1),
            rev         INTEGER NOT NULL DEFAULT 0,
            writer      TEXT NOT NULL DEFAULT 'init',
            updated_at  INTEGER NOT NULL DEFAULT 0
        );
        INSERT OR IGNORE INTO workspace_rev (id, rev, writer, updated_at)
            VALUES (1, 0, 'init', 0);
        "#;

/// `reqora.run.v1` run archive (P0 evidence chain, T1.5).
///
/// This is a *derived index*, not a second source of truth: the full evidence
/// documents stay as JSON files on disk and are referenced by `evidence_path`.
/// `CREATE TABLE IF NOT EXISTS` is the whole migration — an older workspace
/// gets the table on its next open, with no rewrite and no data loss.
const RUN_HISTORY_DDL: &str = r#"
        CREATE TABLE IF NOT EXISTS run_history (
            run_id       TEXT PRIMARY KEY,
            subject_kind TEXT NOT NULL,
            subject_id   TEXT NOT NULL,
            subject_name TEXT NOT NULL,
            started_at   INTEGER NOT NULL,
            ok           INTEGER NOT NULL,
            total        INTEGER NOT NULL,
            passed       INTEGER NOT NULL,
            failed       INTEGER NOT NULL,
            skipped      INTEGER NOT NULL,
            evidence_path TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_run_history_subject
            ON run_history (subject_id, started_at DESC);
        "#;

pub(crate) fn ensure_schema(conn: &Connection) -> Result<(), AppError> {
    // Kept as a separate literal: the entity table contains `DEFAULT '{}'`,
    // which would be parsed as a format placeholder if inlined in format!.
    const BASE_SCHEMA: &str = r#"
        CREATE TABLE IF NOT EXISTS meta (
            key   TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS entity (
            id         TEXT PRIMARY KEY,
            kind       TEXT NOT NULL,
            parent_id  TEXT,
            folder_path TEXT NOT NULL DEFAULT '',
            name       TEXT NOT NULL,
            method     TEXT,
            url        TEXT,
            protocol   TEXT,
            auth       TEXT,
            position   INTEGER NOT NULL DEFAULT 0,
            enabled    INTEGER NOT NULL DEFAULT 1,
            case_group TEXT,
            sub_kind   TEXT,
            updated_at INTEGER NOT NULL DEFAULT 0,
            deleted    INTEGER NOT NULL DEFAULT 0,
            data       TEXT NOT NULL DEFAULT '{}',
            rev        INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_entity_kind ON entity (kind, deleted, position);
        CREATE INDEX IF NOT EXISTS idx_entity_parent ON entity (kind, parent_id);
        CREATE TABLE IF NOT EXISTS history (
            id   TEXT PRIMARY KEY,
            at   INTEGER NOT NULL,
            data TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS trash (
            id         TEXT PRIMARY KEY,
            deleted_at INTEGER NOT NULL,
            data       TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS request_revision (
            request_id TEXT NOT NULL,
            id         TEXT NOT NULL,
            at         INTEGER NOT NULL,
            data       TEXT NOT NULL,
            PRIMARY KEY (request_id, id)
        );
        -- 辅助表（history / trash / request_revision / meta）没有行级 rev，
        -- 这里按表记录"最后一次写它的工作区版本号"。增量读取据此告诉前端：
        -- 本次变化包含无法按实体行合并的辅助数据，需要整份重载。
        CREATE TABLE IF NOT EXISTS aux_rev (
            name TEXT PRIMARY KEY,
            rev  INTEGER NOT NULL DEFAULT 0
        );
        "#;
    let ddl = format!(
        "{BASE_SCHEMA}\n{SYNC_BASELINE_DDL}\n{RUN_HISTORY_DDL}\n{WORKSPACE_REV_DDL}"
    );
    conn.execute_batch(&ddl)
        .map_err(|error| AppError::Storage(format!("初始化工作区数据库失败: {error}")))?;
    ensure_entity_rev_column(conn)
}

fn ensure_entity_rev_column(conn: &Connection) -> Result<(), AppError> {
    let has_rev: bool = {
        let mut statement = conn
            .prepare("PRAGMA table_info(entity)")
            .map_err(|error| AppError::Storage(format!("检查 entity 表结构失败: {error}")))?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|error| AppError::Storage(format!("检查 entity 表结构失败: {error}")))?;
        let mut found = false;
        for name in rows {
            let name = name
                .map_err(|error| AppError::Storage(format!("检查 entity 表结构失败: {error}")))?;
            if name == "rev" {
                found = true;
            }
        }
        found
    };
    if !has_rev {
        conn.execute_batch(
            "ALTER TABLE entity ADD COLUMN rev INTEGER NOT NULL DEFAULT 0;
             UPDATE entity SET rev = COALESCE((SELECT rev FROM workspace_rev WHERE id = 1), 0);",
        )
        .map_err(|error| AppError::Storage(format!("迁移 entity.rev 列失败: {error}")))?;
    }
    // 索引必须在补列之后创建：旧库的 CREATE TABLE IF NOT EXISTS 不会加列。
    conn.execute_batch("CREATE INDEX IF NOT EXISTS idx_entity_rev ON entity (rev);")
        .map_err(|error| AppError::Storage(format!("创建行版本索引失败: {error}")))?;
    Ok(())
}

pub(crate) fn read_workspace_rev(conn: &Connection) -> Result<WorkspaceRev, AppError> {
    let row = conn.query_row(
        "SELECT rev, writer, updated_at FROM workspace_rev WHERE id = 1",
        [],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        },
    );
    match row {
        Ok((rev, writer, updated_at)) => Ok(WorkspaceRev { rev, writer, updated_at }),
        Err(error) => {
            // `optional()` cannot absorb "no such table": that is a prepare
            // error, not an empty result set. Recreate just this table so old
            // project databases and test fixtures keep working.
            conn.execute_batch(WORKSPACE_REV_DDL)
                .map_err(|e| AppError::Storage(format!("初始化工作区版本号失败: {e}")))?;
            if !error.to_string().contains("no such table") {
                return Err(AppError::Storage(format!("读取工作区版本号失败: {error}")));
            }
            Ok(WorkspaceRev { rev: 0, writer: "init".into(), updated_at: 0 })
        }
    }
}

pub(crate) fn create_stage_tables(tx: &Connection) -> Result<(), AppError> {
    tx.execute_batch(
        r#"
        DROP TABLE IF EXISTS temp.stage_entity;
        DROP TABLE IF EXISTS temp.stage_history;
        DROP TABLE IF EXISTS temp.stage_trash;
        DROP TABLE IF EXISTS temp.stage_request_revision;
        DROP TABLE IF EXISTS temp.stage_meta;
        CREATE TEMP TABLE stage_entity (
            id          TEXT PRIMARY KEY,
            kind        TEXT NOT NULL,
            parent_id   TEXT,
            folder_path TEXT NOT NULL,
            name        TEXT NOT NULL,
            method      TEXT,
            url         TEXT,
            protocol    TEXT,
            auth        TEXT,
            position    INTEGER NOT NULL,
            enabled     INTEGER NOT NULL,
            case_group  TEXT,
            sub_kind    TEXT,
            updated_at  INTEGER NOT NULL,
            deleted     INTEGER NOT NULL,
            data        TEXT NOT NULL,
            rev         INTEGER NOT NULL DEFAULT 0
        );
        CREATE TEMP TABLE stage_history (
            id   TEXT PRIMARY KEY,
            at   INTEGER NOT NULL,
            data TEXT NOT NULL
        );
        CREATE TEMP TABLE stage_trash (
            id         TEXT PRIMARY KEY,
            deleted_at INTEGER NOT NULL,
            data       TEXT NOT NULL
        );
        CREATE TEMP TABLE stage_request_revision (
            request_id TEXT NOT NULL,
            id         TEXT NOT NULL,
            at         INTEGER NOT NULL,
            data       TEXT NOT NULL,
            PRIMARY KEY (request_id, id)
        );
        CREATE TEMP TABLE stage_meta (
            key   TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        "#,
    )
    .map_err(|error| AppError::Storage(format!("创建暂存表失败: {error}")))
}

pub(crate) fn mark_aux_changed(tx: &Connection, names: &[&str], rev: i64) -> Result<(), AppError> {
    for name in names {
        tx.execute(
            "INSERT INTO aux_rev (name, rev) VALUES (?1, ?2)
             ON CONFLICT(name) DO UPDATE SET rev = excluded.rev",
            rusqlite::params![name, rev],
        )
        .map_err(|error| AppError::Storage(format!("记录辅助表版本失败 ({name}): {error}")))?;
    }
    Ok(())
}
