/**
 * Insomnia-style collection-level scripts. A collection's pre-script runs
 * before each child request's own pre-script; its post-script runs after the
 * response is available. They are folded into the settings' global script
 * slots so the execution pipeline needs no new branch — the ordering and
 * deduplication rules live here as a pure, testable function.
 */
import type { ApiCase, Collection, RequestDraft, WorkspaceSettings } from "../types.ts";
import { caseOwnerRequestId, folderOfRequest, findCollectionOfRequest } from "./auth.ts";

export interface EffectiveScripts {
  pre: string;
  post: string;
  collection: Collection | null;
  /** Folder paths that contributed scripts, root → leaf. */
  folderPaths: string[];
}

/** Join script bodies without swallowing either side's trailing newline. */
function joinScripts(...parts: Array<string | undefined>): string {
  return parts
    .map((part) => (part ?? "").trim())
    .filter(Boolean)
    .join("\n");
}

/** Resolve the collection scripts that apply to a request (incl. case copies). */
export function collectionScriptsFor(
  request: RequestDraft,
  collections: Collection[] | undefined,
  ownerRequestId?: string,
  cases?: ApiCase[],
): EffectiveScripts {
  const owner = ownerRequestId ?? caseOwnerRequestId(request, cases);
  const collection = findCollectionOfRequest(collections, request.id, owner) ?? null;
  const folder = folderOfRequest(request, collections, owner);
  const folderPaths: string[] = [];
  const folderPre: string[] = [];
  const folderPost: string[] = [];
  if (collection && folder) {
    const segments = folder.split("/").map((segment) => segment.trim()).filter(Boolean);
    const chain: Array<{ path: string; config: NonNullable<Collection["folderConfigs"]>[string] }> = [];
    let path = "";
    for (const segment of segments) {
      path = path ? `${path}/${segment}` : segment;
      const config = collection.folderConfigs?.[path];
      if (config) chain.push({ path, config });
    }
    for (const entry of chain) {
      if (entry.config.preScript?.trim()) folderPre.push(entry.config.preScript);
    }
    for (const entry of [...chain].reverse()) {
      if (entry.config.postScript?.trim()) folderPost.push(entry.config.postScript);
    }
    for (const entry of chain) {
      if (entry.config.preScript?.trim() || entry.config.postScript?.trim()) {
        folderPaths.push(entry.path);
      }
    }
  }
  // Only the collection part is exposed as `collection`; callers that need the
  // raw collection scripts can read `collection.preScript` directly.
  const pre = joinScripts(collection?.preScript, ...folderPre);
  const post = joinScripts(...folderPost, collection?.postScript);
  return {
    pre,
    post,
    collection,
    folderPaths,
  };
}

/**
 * Produce settings with collection scripts prepended/appended to the
 * workspace-level global scripts. Returns the same settings object when
 * nothing changed, so every existing caller stays allocation-free.
 */
export function withCollectionScripts(
  settings: WorkspaceSettings,
  request: RequestDraft,
  collections: Collection[] | undefined,
  ownerRequestId?: string,
  cases?: ApiCase[],
): WorkspaceSettings {
  const scripts = collectionScriptsFor(request, collections, ownerRequestId, cases);
  if (!scripts.collection || (!scripts.pre && !scripts.post)) return settings;
  const globalPre = joinScripts(scripts.pre, settings.globalPreScript);
  const globalPost = joinScripts(settings.globalPostScript, scripts.post);
  if (globalPre === (settings.globalPreScript ?? "") && globalPost === (settings.globalPostScript ?? "")) {
    return settings;
  }
  return { ...settings, globalPreScript: globalPre, globalPostScript: globalPost };
}
