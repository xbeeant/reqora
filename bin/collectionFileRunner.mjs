/**
 * Newman-style one-shot runner for imported collection files.
 *
 * The runner does not write a workspace. It reuses the production importers
 * (including folder auth / scripts / variables) and injects a real network
 * transport through `requester.mjs`, so reports match the normal CLI runner.
 */
import { createRequester } from "./requester.mjs";
import { detectFormat } from "../src/lib/transfer/detect.ts";
import { importOpenApi } from "../src/lib/transfer/openapi.ts";
import { importPostman } from "../src/lib/transfer/postman.ts";
import { runCollection } from "../src/lib/collectionRunner.ts";
import { uid } from "../src/lib/id.ts";

export async function runCollectionFile(filePath, args = {}) {
  if (typeof filePath !== "string" || filePath.trim() === "") {
    throw new Error("缺少 collection 文件路径");
  }
  const content = await (await import("node:fs/promises")).readFile(filePath, "utf8");
  const format = detectFormat(content);
  const imported = format === "openapi" ? importOpenApi(content) : importPostman(content);
  if ((imported.collections ?? []).length === 0) throw new Error("导入文件没有生成集合");
  if ((imported.warnings ?? []).includes("集合中没有找到可导入的请求")) {
    throw new Error("导入文件里没有可执行的 HTTP 请求");
  }

  const result = imported.collections[0];
  const environments = (imported.environments ?? []).map((environment) => ({
    ...environment,
    id: uid(),
  }));

  const collection = {
    ...result,
    id: uid(),
    items: result.items.filter((item) => {
      if (args.folder) {
        const folder = String(item.folder ?? "");
        return folder === args.folder || folder.startsWith(`${args.folder}/`);
      }
      return true;
    }),
  };
  if (collection.items.length === 0) {
    throw new Error(`文件夹「${args.folder}」下没有可执行请求`);
  }
  const requester = createRequester({
    collections: [collection],
    environments,
    activeEnvironmentId: environments[0]?.id ?? null,
    settings: {},
  });
  return {
    collectionName: collection.name,
    requestCount: collection.items.length,
    requester,
    requests: collection.items.map((item) => ({ request: item, collectionId: collection.id, folder: item.folder ?? "" })),
    warnings: imported.warnings ?? [],
  };
}

export async function executeCollectionFile(filePath, args = {}) {
  const loaded = await runCollectionFile(filePath, args);
  const run = await runCollection({
    requests: loaded.requests,
    delayMs: Number(args.delayMs ?? 0),
    stopOnFailure: Boolean(args.stopOnFailure),
    variables: args.variables ?? {},
    transport: async (request, variables) => {
      const outcome = await loaded.requester.send(request, variables);
      return {
        ok: !outcome.error && (outcome.response?.status ?? 0) < 400,
        status: outcome.response?.status ?? null,
        timeMs: outcome.timeMs,
        error: outcome.error ?? undefined,
      };
    },
  });
  return { loaded, run };
}
