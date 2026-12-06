/**
 * Insomnia-style collection-level scripts. A collection's pre-script runs
 * before each child request's own pre-script; its post-script runs after the
 * response is available. They are folded into the settings' global script
 * slots so the execution pipeline needs no new branch — the ordering and
 * deduplication rules live here as a pure, testable function.
 */
import type { Collection, RequestDraft, WorkspaceSettings } from "../types.ts";
import { findCollectionOfRequest } from "./auth.ts";

export interface EffectiveScripts {
  pre: string;
  post: string;
  collection: Collection | null;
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
): EffectiveScripts {
  const collection = findCollectionOfRequest(collections, request.id, ownerRequestId) ?? null;
  return {
    pre: collection?.preScript ?? "",
    post: collection?.postScript ?? "",
    collection,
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
): WorkspaceSettings {
  const scripts = collectionScriptsFor(request, collections, ownerRequestId);
  if (!scripts.collection || (!scripts.pre && !scripts.post)) return settings;
  const globalPre = joinScripts(scripts.pre, settings.globalPreScript);
  const globalPost = joinScripts(settings.globalPostScript, scripts.post);
  if (globalPre === (settings.globalPreScript ?? "") && globalPost === (settings.globalPostScript ?? "")) {
    return settings;
  }
  return { ...settings, globalPreScript: globalPre, globalPostScript: globalPost };
}
