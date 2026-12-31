/**
 * Unified, machine-local application configuration.
 *
 * Consolidates the "config layer" that used to be a handful of unrelated
 * `localStorage` keys (collaboration server address, doc-site base, MCP-expose
 * options, side-view / layout prefs) into a single document at
 * `~/.reqora/config.json` on desktop, with a `localStorage` mirror as the
 * browser / test fallback.
 *
 * Why a file instead of WebView storage:
 *  - It survives clearing the WebView cache / rebuilding the data directory
 *    (the exact failure that used to silently drop the collaboration server
 *    address — see the `example.com` incident).
 *  - It can be backed up / migrated together with the rest of `~/.reqora`.
 *
 * Secrets (token pairs, local-vault values) are deliberately NOT stored here.
 * They stay encrypted at rest in the WebView's storage, exactly as before.
 *
 * Persistence model (mirrors `syncStateStore`):
 *  - Desktop: primary store is the on-disk config file, read/written through
 *    the `load_app_config` / `save_app_config` IPC commands. If IPC is
 *    unavailable (headless tests) it degrades to a `localStorage` mirror.
 *  - Browser / Node: the `localStorage` mirror is the only store.
 *
 * A single serial queue guards every write so concurrent updates from
 * different modules (cloud connection vs. MCP-expose) cannot clobber each
 * other. All access goes through this module — no other file should read or
 * write the raw config document.
 */

import type { CloudUser } from "./cloud.ts";
import type { CloudProjectRef, CloudImportRecord } from "./cloudConnection.ts";
import { api } from "./api.ts";

const VERSION = 1;

/** Only ever holds non-secret fields; the token pair stays in WebView storage. */
export interface CollabConfig {
  baseUrl: string;
  user: CloudUser | null;
  projects: Record<string, CloudProjectRef>;
  lastImport: CloudImportRecord | null;
  lastImportError: string | null;
}

export interface McpExposeConfig {
  command?: string;
  args?: string;
  allowWrite?: boolean;
  revealSecrets?: boolean;
  environment?: string;
  client?: string;
}

/** 数据同步通道：本地（不同步）/ 自托管服务端协作 / Git-native 双向文件。 */
export type SyncMode = "local" | "server" | "git";

/** 按本地项目 id 记忆的同步通道配置（不含任何凭据）。 */
export interface SyncModeConfig {
  mode: SyncMode;
  /** Git-native 的工作目录（用户用目录选择器挑选，非任意路径输入）。 */
  gitDir?: string;
  /** 自动同步心跳是否允许 git pull；commit/push 永远由用户显式触发。 */
  gitAutoPull?: boolean;
  /** 上次带数据转换的目标通道，供设置页展示。 */
  convertedFrom?: SyncMode;
}

export interface AppConfig {
  version: number;
  collab?: CollabConfig;
  docSiteBase?: string;
  mcpExpose?: McpExposeConfig;
  /** 每个本地项目选择的同步通道；缺省 = server（兼容既有协作行为）。 */
  syncModes?: Record<string, SyncModeConfig>;
  /** Side rail selection in the main window. */
  sideView?: string;
  /** Request detail editor/response arrangement. */
  layout?: string;
}

/** Single on-disk / mirror document, plus a couple of legacy key names. */
const STORAGE_KEY = "reqora.appConfig.v1";
const LEGACY_COLLAB_KEY = "reqora.cloudConnection.v1";
const LEGACY_DOCSITE_KEY = "reqora.docSiteBase";
const LEGACY_SIDEVIEW_KEY = "reqora.sideView";
const LEGACY_LAYOUT_KEY = "reqora.layout";
const LEGACY_MCP_KEYS = [
  "reqora.mcp.expose.command",
  "reqora.mcp.expose.args",
  "reqora.mcp.expose.write",
  "reqora.mcp.expose.secrets",
  "reqora.mcp.expose.env",
  "reqora.mcp.expose.client",
];

function defaultCollab(): CollabConfig {
  return {
    baseUrl: "",
    user: null,
    projects: {},
    lastImport: null,
    lastImportError: null,
  };
}

function isDesktop(): boolean {
  return typeof globalThis !== "undefined" && "__TAURI_INTERNALS__" in globalThis;
}

function storage(): Storage | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

function safeParse(raw: string | null): AppConfig | null {
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw) as unknown;
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      return parsed as AppConfig;
    }
  } catch {
    /* corrupt payload: treat as absent */
  }
  return null;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function setOwn<T>(record: Record<string, T>, key: string, value: T): void {
  Object.defineProperty(record, key, {
    value,
    enumerable: true,
    configurable: true,
    writable: true,
  });
}

function sanitizeUser(value: unknown): CloudUser | null {
  if (!isRecord(value)) return null;
  if (
    typeof value.id !== "number" ||
    !Number.isFinite(value.id) ||
    typeof value.username !== "string" ||
    typeof value.email !== "string" ||
    typeof value.displayName !== "string" ||
    typeof value.status !== "number" ||
    typeof value.superAdmin !== "boolean" ||
    !Array.isArray(value.roles) ||
    !value.roles.every((role) => typeof role === "string") ||
    !Array.isArray(value.permissions) ||
    !value.permissions.every((permission) => typeof permission === "string")
  ) {
    return null;
  }
  return {
    id: value.id,
    username: value.username,
    email: value.email,
    displayName: value.displayName,
    status: value.status,
    superAdmin: value.superAdmin,
    roles: [...value.roles],
    permissions: [...value.permissions],
  };
}

function sanitizeImportRecord(value: unknown): CloudImportRecord | null {
  if (
    !isRecord(value) ||
    typeof value.at !== "number" ||
    !Number.isFinite(value.at) ||
    typeof value.version !== "number" ||
    !Number.isFinite(value.version) ||
    typeof value.projectId !== "number" ||
    !Number.isFinite(value.projectId) ||
    typeof value.projectName !== "string" ||
    typeof value.localProjectId !== "string"
  ) {
    return null;
  }
  return {
    at: value.at,
    version: value.version,
    projectId: value.projectId,
    projectName: value.projectName,
    localProjectId: value.localProjectId,
  };
}

function sanitizeCollab(value: unknown): CollabConfig | null {
  if (!isRecord(value)) return null;
  const projects: Record<string, CloudProjectRef> = {};
  if (isRecord(value.projects)) {
    for (const [key, entry] of Object.entries(value.projects)) {
      if (
        isRecord(entry) &&
        typeof entry.id === "number" &&
        Number.isFinite(entry.id) &&
        entry.id > 0
      ) {
        setOwn(projects, key, {
          id: entry.id,
          name: typeof entry.name === "string" ? entry.name : "",
          slug: typeof entry.slug === "string" ? entry.slug : "",
        });
      }
    }
  }
  return {
    baseUrl: typeof value.baseUrl === "string" ? value.baseUrl : "",
    user: sanitizeUser(value.user),
    projects,
    lastImport: sanitizeImportRecord(value.lastImport),
    lastImportError:
      typeof value.lastImportError === "string" ? value.lastImportError : null,
  };
}

function sanitizeConfig(value: unknown): AppConfig {
  if (!isRecord(value)) return { version: VERSION };
  const config: AppConfig = { version: VERSION };
  const collab = sanitizeCollab(value.collab);
  if (collab) config.collab = collab;
  if (typeof value.docSiteBase === "string") config.docSiteBase = value.docSiteBase;
  if (isRecord(value.mcpExpose)) {
    const expose: McpExposeConfig = {};
    if (typeof value.mcpExpose.command === "string") expose.command = value.mcpExpose.command;
    if (typeof value.mcpExpose.args === "string") expose.args = value.mcpExpose.args;
    if (typeof value.mcpExpose.allowWrite === "boolean") {
      expose.allowWrite = value.mcpExpose.allowWrite;
    }
    if (typeof value.mcpExpose.revealSecrets === "boolean") {
      expose.revealSecrets = value.mcpExpose.revealSecrets;
    }
    if (typeof value.mcpExpose.environment === "string") {
      expose.environment = value.mcpExpose.environment;
    }
    if (typeof value.mcpExpose.client === "string") expose.client = value.mcpExpose.client;
    config.mcpExpose = expose;
  }
  if (isRecord(value.syncModes)) {
    const modes: Record<string, SyncModeConfig> = {};
    for (const [projectId, raw] of Object.entries(value.syncModes)) {
      if (!isRecord(raw)) continue;
      const mode =
        raw.mode === "local" || raw.mode === "server" || raw.mode === "git"
          ? raw.mode
          : "server";
      const entry: SyncModeConfig = { mode };
      if (typeof raw.gitDir === "string") entry.gitDir = raw.gitDir;
      if (typeof raw.gitAutoPull === "boolean") entry.gitAutoPull = raw.gitAutoPull;
      if (
        raw.convertedFrom === "local" ||
        raw.convertedFrom === "server" ||
        raw.convertedFrom === "git"
      ) {
        entry.convertedFrom = raw.convertedFrom;
      }
      setOwn(modes, projectId, entry);
    }
    config.syncModes = modes;
  }
  if (typeof value.sideView === "string") config.sideView = value.sideView;
  if (typeof value.layout === "string") config.layout = value.layout;
  return config;
}

// ---------------------------------------------------------------------------
// In-memory cache + single-flight load
// ---------------------------------------------------------------------------

let cache: AppConfig = { version: VERSION };
let loaded = false;
let loadPromise: Promise<void> | null = null;

/** Serialised write queue — all mutations go through `update`. */
let tail: Promise<unknown> = Promise.resolve();
function enqueue<T>(work: () => Promise<T>): Promise<T> {
  const result = tail.then(work, work);
  tail = result.catch(() => undefined);
  return result;
}

async function readRaw(): Promise<AppConfig> {
  if (isDesktop()) {
    try {
      const raw = await api.loadAppConfig();
      if (typeof raw === "string" && raw) {
        const parsed = safeParse(raw);
        if (parsed) return sanitizeConfig(parsed);
      }
    } catch {
      // Fall through to the localStorage mirror below.
    }
  }
  return readLocalMirror();
}

function readLocalMirror(): AppConfig {
  const parsed = safeParse(storage()?.getItem(STORAGE_KEY) ?? "");
  return parsed ? sanitizeConfig(parsed) : { version: VERSION };
}

/** Returns true when at least one persistence layer accepted the write. */
async function writeRaw(config: AppConfig): Promise<boolean> {
  if (isDesktop()) {
    try {
      await api.saveAppConfig(JSON.stringify(config));
      return true;
    } catch {
      // IPC unavailable (headless): keep the localStorage mirror in sync.
    }
  }
  const store = storage();
  if (store) {
    try {
      store.setItem(STORAGE_KEY, JSON.stringify(config));
      return true;
    } catch {
      // Quota / privacy mode: persistence is best effort.
    }
  }
  return false;
}

/**
 * Fold the old per-feature `localStorage` keys into the unified document, then
 * delete them so each value lives in exactly one place. Runs once at load;
 * idempotent across restarts because the legacy keys are removed on first run.
 */
function migrateLegacy(base: AppConfig): { changed: boolean; legacyKeys: string[] } {
  const store = storage();
  if (!store) return { changed: false, legacyKeys: [] };
  let changed = false;
  const legacyKeys: string[] = [];
  const noteLegacy = (key: string) => {
    if (store.getItem(key) !== null && !legacyKeys.includes(key)) legacyKeys.push(key);
  };

  // 旧键存在即视为「尚未迁移完成」，无论统一配置里是否已有 collab（重置 /
  // 默认值也会写入一个空 collab）。合并语义：统一配置里已有的真实数据优先，
  // 旧键只补空位——迁移幂等，且绝不会把用户已在新版改过的值回退成旧值。
  const legacyCollab = safeParse(store.getItem(LEGACY_COLLAB_KEY));
  if (legacyCollab && typeof legacyCollab === "object") {
    const l = legacyCollab as unknown as Record<string, unknown>;
    const legacyProjects: Record<string, CloudProjectRef> = {};
    const rawProjects = l.projects as Record<string, CloudProjectRef> | undefined;
    if (rawProjects && typeof rawProjects === "object") {
      for (const [key, value] of Object.entries(rawProjects)) {
        if (value && typeof value.id === "number" && Number.isFinite(value.id) && value.id > 0) {
          setOwn(legacyProjects, key, {
            id: value.id,
            name: typeof value.name === "string" ? value.name : "",
            slug: typeof value.slug === "string" ? value.slug : "",
          });
        }
      }
    }
    const current = base.collab ?? defaultCollab();
    base.collab = {
      baseUrl: current.baseUrl || (typeof l.baseUrl === "string" ? l.baseUrl : ""),
      user: current.user ?? sanitizeUser(l.user),
      projects:
        Object.keys(current.projects).length > 0 ? current.projects : legacyProjects,
      lastImport: current.lastImport ?? sanitizeImportRecord(l.lastImport),
      lastImportError:
        current.lastImportError ??
        (typeof l.lastImportError === "string" ? l.lastImportError : null),
    };
    changed = true;
  }

  if (base.docSiteBase === undefined) {
    const v = store.getItem(LEGACY_DOCSITE_KEY);
    if (v !== null) {
      base.docSiteBase = v;
      changed = true;
    }
  }

  const legacyMcp = {
    command: store.getItem(LEGACY_MCP_KEYS[0]),
    args: store.getItem(LEGACY_MCP_KEYS[1]),
    write: store.getItem(LEGACY_MCP_KEYS[2]),
    secrets: store.getItem(LEGACY_MCP_KEYS[3]),
    env: store.getItem(LEGACY_MCP_KEYS[4]),
    client: store.getItem(LEGACY_MCP_KEYS[5]),
  };
  if (Object.values(legacyMcp).some((value) => value !== null)) {
    if (!base.mcpExpose) {
      base.mcpExpose = {
        command: legacyMcp.command ?? undefined,
        args: legacyMcp.args ?? undefined,
        allowWrite: legacyMcp.write === "1",
        revealSecrets: legacyMcp.secrets === "1",
        environment: legacyMcp.env ?? undefined,
        client: legacyMcp.client ?? undefined,
      };
    } else {
      // 统一配置里已有的字段优先；旧键只补它还没写过的空位。
      const expose = base.mcpExpose;
      if (expose.command === undefined && legacyMcp.command !== null) expose.command = legacyMcp.command;
      if (expose.args === undefined && legacyMcp.args !== null) expose.args = legacyMcp.args;
      if (expose.allowWrite === undefined && legacyMcp.write !== null) {
        expose.allowWrite = legacyMcp.write === "1";
      }
      if (expose.revealSecrets === undefined && legacyMcp.secrets !== null) {
        expose.revealSecrets = legacyMcp.secrets === "1";
      }
      if (expose.environment === undefined && legacyMcp.env !== null) expose.environment = legacyMcp.env;
      if (expose.client === undefined && legacyMcp.client !== null) expose.client = legacyMcp.client;
    }
    changed = true;
  }

  if (base.sideView === undefined) {
    const v = store.getItem(LEGACY_SIDEVIEW_KEY);
    if (v !== null) {
      base.sideView = v;
      changed = true;
    }
  }

  if (base.layout === undefined) {
    const v = store.getItem(LEGACY_LAYOUT_KEY);
    if (v !== null) {
      base.layout = v;
      changed = true;
    }
  }

  // Legacy keys are removed (by the caller, after the unified document has
  // been persisted) even when the unified document already holds a value for
  // that field. Otherwise superseded keys linger forever and can resurrect
  // stale values if the unified field is later cleared/corrupted. Removing
  // before persistence succeeds would lose the migrated values on a quota /
  // IPC failure — the next startup would find neither copy.
  for (const key of [
    LEGACY_COLLAB_KEY,
    LEGACY_DOCSITE_KEY,
    LEGACY_SIDEVIEW_KEY,
    LEGACY_LAYOUT_KEY,
    ...LEGACY_MCP_KEYS,
  ]) {
    noteLegacy(key);
  }
  if (legacyKeys.length > 0) changed = true;
  return { changed, legacyKeys };
}

function removeLegacyKeys(store: Storage, keys: string[]): void {
  for (const key of keys) {
    try {
      store.removeItem(key);
    } catch {
      // A storage that accepts nothing can only retry cleanup next load.
    }
  }
}

/**
 * Load (and migrate) the document exactly once. Safe to call repeatedly; the
 * first call wins and every later call waits on the same promise.
 */
export function ensureLoaded(): Promise<void> {
  if (loaded) return Promise.resolve();
  if (!loadPromise) {
    loadPromise = (async () => {
      let current: AppConfig = { version: VERSION };
      try {
        current = await readRaw();
      } catch {
        // A blocked WebView storage must not brick boot or lose access to the app.
      }
      let migration: { changed: boolean; legacyKeys: string[] } = {
        changed: false,
        legacyKeys: [],
      };
      try {
        migration = migrateLegacy(current);
      } catch {
        // Some embedded WebViews expose localStorage but throw on every method.
      }
      cache = current;
      if (migration.changed) {
        const persisted = await writeRaw(cache).catch(() => false);
        // Only drop the legacy copy once the unified document is durable.
        // If persistence failed, keep the legacy keys so the next startup can
        // retry the migration instead of resurrecting nothing.
        const store = storage();
        if (persisted && store) removeLegacyKeys(store, migration.legacyKeys);
      }
      loaded = true;
    })();
  }
  return loadPromise;
}

/** Mutate the document atomically and persist it. */
function update(mutator: (config: AppConfig) => void): Promise<void> {
  return enqueue(async () => {
    await ensureLoaded();
    mutator(cache);
    await writeRaw(cache).catch(() => undefined);
  });
}

// ---------------------------------------------------------------------------
// Typed section accessors
// ---------------------------------------------------------------------------

export async function getCollab(): Promise<CollabConfig | null> {
  await ensureLoaded();
  return cache.collab ?? null;
}

/** Synchronous view for callers rendered only after `ensureLoaded()`. */
export function peekCollab(): CollabConfig | null {
  return cache.collab ?? null;
}

export function setCollab(patch: Partial<CollabConfig>): Promise<void> {
  return update((config) => {
    config.collab = { ...defaultCollab(), ...(config.collab ?? {}), ...patch };
  });
}

export async function getDocSiteBase(): Promise<string> {
  await ensureLoaded();
  return cache.docSiteBase ?? "";
}

export function peekDocSiteBase(): string {
  return cache.docSiteBase ?? "";
}

export function setDocSiteBase(value: string): Promise<void> {
  return update((config) => {
    config.docSiteBase = value;
  });
}

export async function getMcpExpose(): Promise<McpExposeConfig> {
  await ensureLoaded();
  return cache.mcpExpose ?? {};
}

export function peekMcpExpose(): McpExposeConfig {
  return cache.mcpExpose ?? {};
}

export function setMcpExpose(patch: Partial<McpExposeConfig>): Promise<void> {
  return update((config) => {
    config.mcpExpose = { ...(config.mcpExpose ?? {}), ...patch };
  });
}

/** 默认沿用既有的服务端协作行为，升级用户不会被静默切换到新通道。 */
export const DEFAULT_SYNC_MODE: SyncModeConfig = { mode: "server" };

export async function getSyncModes(): Promise<Record<string, SyncModeConfig>> {
  await ensureLoaded();
  return cache.syncModes ?? {};
}

/** 同步读取已加载的缓存，供 store 初始化投影；未加载时返回缺省值。 */
export function peekSyncMode(projectId: string): SyncModeConfig {
  const entry = cache.syncModes?.[projectId];
  return entry && (entry.mode === "local" || entry.mode === "server" || entry.mode === "git")
    ? entry
    : DEFAULT_SYNC_MODE;
}

export function setSyncModeFor(
  projectId: string,
  patch: Partial<SyncModeConfig>,
): Promise<void> {
  return update((config) => {
    const current = config.syncModes?.[projectId] ?? { ...DEFAULT_SYNC_MODE };
    config.syncModes = {
      ...(config.syncModes ?? {}),
      [projectId]: { ...current, ...patch },
    };
  });
}

export async function getSideView(): Promise<string | null> {
  await ensureLoaded();
  return cache.sideView ?? null;
}

export function peekSideView(): string | null {
  return cache.sideView ?? null;
}

export function setSideView(value: string): Promise<void> {
  return update((config) => {
    config.sideView = value;
  });
}

export async function getLayout(): Promise<string | null> {
  await ensureLoaded();
  return cache.layout ?? null;
}

export function peekLayout(): string | null {
  return cache.layout ?? null;
}

export function setLayout(value: string): Promise<void> {
  return update((config) => {
    config.layout = value;
  });
}

/**
 * Test-only: drop the in-memory cache so the next access re-reads storage and
 * re-runs the legacy migration. Mirrors `replaceCloudConnection` — a test
 * helper, never called by the app.
 */
export function __testResetAppConfig(): void {
  cache = { version: VERSION };
  loaded = false;
  loadPromise = null;
}
