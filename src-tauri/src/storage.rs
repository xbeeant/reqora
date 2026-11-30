//! Repository layer: one SQLite database per project (`workspace.db` inside
//! the project data directory), stored as rows that mirror the collaboration
//! backend's Flyway row schema and the sync row model
//! (src/lib/workspaceRows.ts): 项目 → 文件夹(集合) → 接口 as first-class
//! entity rows, plus local-only tables (history / trash / request revisions).
//!
//! Why rows instead of one JSON blob? A single blob caps every edit at a full
//! opaque rewrite, hides the structure from queries, and matches neither the
//! backend nor the sync protocol. Rows keep the same shape on all three tiers
//! (desktop SQLite, backend MySQL, sync payload), make scalar fields
//! (method / url / name / position) queryable, and let future syncs diff
//! per row. Legacy split-JSON and single-file workspaces are imported once on
//! first open; the original files are kept untouched for manual inspection.

use crate::service::vault::Vault;
use rusqlite::Connection;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::Mutex;

const DB_FILE: &str = "workspace.db";
const LEGACY_FILE: &str = "workspace.json";
const MANIFEST_FILE: &str = "manifest.json";
const BACKUPS_DIR: &str = "backups";
const MAX_BACKUPS: usize = 10;
/// meta key that marks "legacy JSON files were already imported".
const LEGACY_IMPORTED_KEY: &str = "legacyImported";

const MAX_COLLECTIONS: usize = 500;
const MAX_ENVIRONMENTS: usize = 100;
const MAX_HISTORY: usize = 200;
const MAX_CASES: usize = 2_000;
const MAX_SCENARIOS: usize = 500;
const MAX_TRASH: usize = 200;
const MAX_MCP_SERVERS: usize = 20;

/// 单行 `data` 载荷上限（行级保存的防失控门禁；整份保存另有总体积门禁）。
/// 8 MiB 远大于任何合法接口定义（含文档、示例、脚本），只用来拦截失控写入。
const MAX_ROW_DATA_BYTES: usize = 8 * 1024 * 1024;

const KIND_FOLDER: &str = "folder";
const KIND_REQUEST: &str = "request";
const KIND_ENVIRONMENT: &str = "environment";
const KIND_CASE: &str = "case";
const KIND_SCENARIO: &str = "scenario";
const KIND_SUITE: &str = "suite";
const KIND_ARTIFACT: &str = "artifact";
const KIND_DB_CONNECTION: &str = "dbConnection";
const KIND_MCP_SERVER: &str = "mcpServer";

mod delta;
mod schema;
mod snapshot;
mod store;

// Re-export 所有迁移到子模块的项，保持 `crate::storage::Xxx` 路径不变，
// 也让 `storage::tests` 的 `use super::*` 继续拿到原有私有函数/常量。
pub(crate) use delta::*;
pub(crate) use schema::*;
pub(crate) use snapshot::*;
pub(crate) use store::*;

pub struct WorkspaceStore {
    inner: Mutex<StoreInner>,
    /// Runtime-adjustable snapshot ceiling: the settings page can raise it
    /// without restarting the app. An atomic avoids taking `inner` (which also
    /// guards the SQLite connection) just to read a number on every save.
    max_bytes: AtomicUsize,
    /// Machine-local key used to seal credentials at the SQLite boundary.
    vault: Vault,
}

struct StoreInner {
    /// The project data directory. Switched at runtime by the project registry.
    dir: PathBuf,
    /// Lazily opened connection; taken and re-opened when the directory changes.
    conn: Option<Connection>,
}

/// Public projection of the revision counter (camelCase for the WebView).
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRev {
    pub rev: i64,
    pub writer: String,
    pub updated_at: i64,
}

/// Result of a checked save. `Conflict` carries the revision that is actually
/// on disk, so the UI can name the last writer and offer reload / rollback.
#[derive(Debug)]
pub enum SaveResult {
    Saved(WorkspaceRev),
    Conflict(WorkspaceRev),
}

/// Internal outcome: also carries the incremental write count used by tests.
enum StoreOutcome {
    Saved {
        /// Incremental write count; asserted by delta tests via
        /// `save_with_write_count`. Written in all builds, read in tests only.
        #[allow(dead_code)]
        writes: u64,
        rev: WorkspaceRev,
    },
    Conflict(WorkspaceRev),
}

// --------------------------------------------- row-level delta (WebView) ----

/// 行级保存载荷里已密封、待写入 `entity` 表的一行。
struct StagedEntityRow {
    id: String,
    kind: &'static str,
    sub_kind: Option<String>,
    parent_id: Option<String>,
    folder_path: String,
    name: String,
    method: Option<String>,
    url: Option<String>,
    protocol: Option<String>,
    auth: Option<String>,
    position: i64,
    enabled: bool,
    case_group: Option<String>,
    updated_at: i64,
    deleted: bool,
    data: String,
}

/// 仅位置变化的紧凑行：只更新 entity 表的 position / updated_at / rev 三列，
/// 不携带也不需要完整实体内容（拖拽重排时整串行的 index 都会变）。
struct PositionPatch {
    id: String,
    /// 仅用于校验元组确实属于该域，防止错域 id 静默改动别的实体。
    kind: &'static str,
    sub_kind: Option<&'static str>,
    position: i64,
    updated_at: i64,
}

// --------------------------------------------- external delta read ----

/// 增量载荷里的一条装配好的实体（item 仍是密封值，由调用方 vault 解密）。
struct DeltaEntity {
    domain: &'static str,
    position: i64,
    parent_id: Option<String>,
    item: Value,
}

/// 增量载荷里的一条墓碑（domain 指明前端应从哪个域移除活实体）。
struct DeltaTombstone {
    domain: &'static str,
    tombstone: Value,
}

struct RowRecord {
    id: String,
    kind: String,
    parent_id: Option<String>,
    folder_path: String,
    name: String,
    method: Option<String>,
    url: Option<String>,
    protocol: Option<String>,
    auth: Option<String>,
    enabled: bool,
    case_group: Option<String>,
    sub_kind: Option<String>,
    updated_at: i64,
    deleted: bool,
    data: String,
}

#[cfg(test)]
#[path = "storage/tests.rs"]
mod tests;
