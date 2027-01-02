/**
 * Postman 导入：Collection v2.x 与单独导出的环境文件。
 *
 * - item 树中的嵌套 folder 转成 “父/子” 形式的 folder 路径字符串；
 * - 支持 raw / urlencoded / formdata / graphql / file 请求体（file 只记文件名并给 warning）；
 * - 请求级 auth 优先，集合级 auth 作为兜底；
 * - 集合级 `variable` 映射到 `Collection.variables`，分组级 `variable` 映射到
 *   `Collection.folderConfigs[path].variables`；分组级 auth / event 也写成
 *   folderConfigs 覆盖项，请求的 `inherit` 在发送时按优先级解析；
 * - 变量写法归一化为 `{{name}}`。
 */
import type {
  AuthSpec,
  BodySpec,
  Collection,
  FolderConfig,
  FormPart,
  HttpMethod,
  KeyValue,
  RequestDraft,
} from "../../types.ts";
import { HTTP_METHODS } from "../../types.ts";
import type { ImportResult } from "./shared.ts";
import {
  asArray,
  asRecord,
  asString,
  baseDoc,
  escapeRegExp,
  isBlank,
  newDraft,
  normalizeImportedStrings,
  normalizePostmanVar,
  parseUrlEncodedPairs,
  postmanDescription,
  row,
  warnUnknownDynamicTokens,
} from "./shared.ts";

/**
 * 解析 Postman Collection v2.1（尽量兼容 v2.0）。
 *
 * - item 树中的嵌套 folder 转成 “父/子” 形式的 folder 路径字符串；
 * - 支持 raw / urlencoded / formdata / graphql / file 请求体（file 只记文件名并给 warning）；
 * - 请求级 auth 优先，集合级 auth 作为兜底；
 * - 集合 / 分组级 `variable` 分别映射到集合与文件夹作用域；变量写法归一化为 `{{name}}`
 *   （含 ::name、已声明默认值的 :name 路径变量与 {{$动态变量}} 映射）。
 *
 * @throws 内容不是合法 JSON 时抛出中文 Error。
 */
export function importPostman(json: string): ImportResult {
  const warnings: string[] = [];
  let data: unknown;
  try {
    data = JSON.parse(json);
  } catch {
    throw new Error("无法解析 Postman 集合：内容不是合法 JSON");
  }
  const root = asRecord(data);
  if (!root) throw new Error("无法解析 Postman 集合：根节点不是对象");
  const info = asRecord(root.info);
  const schema = asString(info?.schema);
  if (!schema) warnings.push("缺少 info.schema 字段，已按 Postman v2.x 兼容方式解析");
  else if (!schema.includes("postman"))
    warnings.push(`info.schema 不是 Postman 格式（${schema}），仍尝试按 Postman 解析`);

  const name = asString(info?.name) || "导入的 Postman 集合";
  const rootAuth = parsePostmanAuth(asRecord(root.auth));
  const items: RequestDraft[] = [];
  const collectionVariables: KeyValue[] = [];
  const folderConfigs: Record<string, FolderConfig> = {};
  // Postman 集合的 `variable` 是集合作用域变量；分组的 `variable` 写到
  // folderConfigs，发送时按 global < folder < collection < environment 解析。
  collectPostmanVariables(root.variable, collectionVariables);
  walkPostmanItems(
    asArray(root.item),
    "",
    rootAuth !== null,
    items,
    warnings,
    collectionVariables,
    folderConfigs,
  );
  if (items.length === 0) warnings.push("集合中没有找到可导入的请求");

  const collection: Omit<Collection, "id"> = { name, items };
  if (rootAuth !== null) collection.auth = rootAuth;
  if (collectionVariables.length > 0) collection.variables = collectionVariables;
  if (Object.keys(folderConfigs).length > 0) collection.folderConfigs = folderConfigs;
  const preScript = postmanScript(root.event, "prerequest");
  const postScript = postmanScript(root.event, "test");
  if (preScript) collection.preScript = preScript;
  if (postScript) collection.postScript = postScript;

  if (
    collectionVariables.length === 0 &&
    Object.keys(folderConfigs).length === 0 &&
    items.some((item) => JSON.stringify(item).includes("{{"))
  ) {
    warnings.push(
      "集合中的 {{变量}} 没有对应的变量声明；导入后请在集合变量 / 全局变量里补充取值，或单独导入 Postman 环境文件",
    );
  }
  warnUnknownDynamicTokens(JSON.stringify(items), warnings);
  return { collections: [collection], environments: [], warnings };
}

/** Postman `event[].script.exec` 可能是字符串数组或单个字符串。 */
function postmanScript(events: unknown, listen: string): string {
  const parts: string[] = [];
  for (const entry of asArray(events)) {
    const rec = asRecord(entry);
    if (!rec || asString(rec.listen) !== listen) continue;
    const script = asRecord(rec.script);
    const exec = script?.exec;
    const text = Array.isArray(exec)
      ? exec.map(asString).join("\n")
      : typeof exec === "string"
        ? exec
        : "";
    if (text.trim() !== "") parts.push(text);
  }
  return parts.join("\n\n");
}

/** Postman 的 `noauth` 表示显式关闭父级鉴权，其它类型走通用解析。 */
function postmanOverrideAuth(auth: Record<string, unknown> | null): AuthSpec | undefined {
  if (!auth) return undefined;
  if (asString(auth.type) === "noauth") return { type: "none" };
  return parsePostmanAuth(auth) ?? undefined;
}

function walkPostmanItems(
  items: unknown[],
  folderPath: string,
  inheritedAuth: boolean,
  out: RequestDraft[],
  warnings: string[],
  variables: KeyValue[],
  folderConfigs: Record<string, FolderConfig>,
): void {
  for (const entry of items) {
    const item = asRecord(entry);
    if (!item) {
      warnings.push("Postman item 树中存在无法识别的条目，已跳过");
      continue;
    }
    if (Array.isArray(item.item)) {
      // folder：继续下钻，拼接 folder 路径；分组也可声明变量
      const folderName = asString(item.name) || "未命名分组";
      const childPath = folderPath ? `${folderPath}/${folderName}` : folderName;
      const folderVariables: KeyValue[] = [];
      collectPostmanVariables(item.variable, folderVariables);
      const folderAuth = postmanOverrideAuth(asRecord(item.auth));
      const folderPre = postmanScript(item.event, "prerequest");
      const folderPost = postmanScript(item.event, "test");
      if (folderVariables.length > 0 || folderAuth || folderPre || folderPost) {
        folderConfigs[childPath] = {
          ...(folderVariables.length > 0 ? { variables: folderVariables } : {}),
          ...(folderAuth ? { auth: folderAuth } : {}),
          ...(folderPre ? { preScript: folderPre } : {}),
          ...(folderPost ? { postScript: folderPost } : {}),
        };
      }
      walkPostmanItems(
        item.item,
        childPath,
        inheritedAuth || folderAuth !== undefined,
        out,
        warnings,
        variables,
        folderConfigs,
      );
      continue;
    }
    if (item.request !== undefined) {
      out.push(parsePostmanRequest(item, folderPath, inheritedAuth, warnings, variables));
    }
  }
}

/**
 * 收集 Postman 集合的 `variable` 或环境文件的 `values`：
 * [{ key, value, disabled?, type? }]。同名变量后出现的（更内层作用域）覆盖。
 */
function collectPostmanVariables(entries: unknown, out: KeyValue[]): void {
  for (const entry of asArray(entries)) {
    const rec = asRecord(entry);
    if (!rec) continue;
    const key = asString(rec.key);
    if (isBlank(key)) continue;
    const next = row(key, normalizePostmanVar(asString(rec.value)), rec.disabled !== true);
    const existing = out.findIndex((item) => item.key === key);
    if (existing >= 0) out[existing] = next;
    else out.push(next);
  }
}

function parsePostmanRequest(
  item: Record<string, unknown>,
  folderPath: string,
  inheritedAuth: boolean,
  warnings: string[],
  variables: KeyValue[],
): RequestDraft {
  const requestRec = asRecord(item.request);
  const requestUrl =
    requestRec !== null ? requestRec.url : typeof item.request === "string" ? item.request : "";
  const method = requestRec ? asString(requestRec.method) : "GET";
  let resolvedMethod = method.trim().toUpperCase();
  if (resolvedMethod === "") resolvedMethod = "GET";
  if (!(HTTP_METHODS as readonly string[]).includes(resolvedMethod)) {
    warnings.push(`不支持的 HTTP 方法 “${method}”，已按 GET 导入（请求：${asString(item.name)}）`);
    resolvedMethod = "GET";
  }

  const { url, query, pathVars } = parsePostmanUrl(requestUrl);
  const headers: KeyValue[] = asArray(requestRec?.header)
    .map((h) => asRecord(h))
    .filter((h): h is Record<string, unknown> => h !== null && !isBlank(h.key))
    .map((h) => row(asString(h.key), asString(h.value), h.disabled !== true));

  const body = requestRec ? parsePostmanBody(requestRec, headers, warnings) : { type: "none" as const };
  const ownAuth = requestRec
    ? parsePostmanAuth(asRecord(requestRec.auth), warnings)
    : null;
  // 请求未声明 auth 时保留 inherit，让集合 / 文件夹的 auth 修改继续生效；
  // 整条继承链都没有 auth 时才写成显式 none。
  const auth: AuthSpec =
    ownAuth ??
    (inheritedAuth ? { type: "inherit" } : { type: "none" });
  const description = requestRec ? postmanDescription(requestRec.description) : "";
  const preScript = postmanScript(item.event, "prerequest");
  const postScript = postmanScript(item.event, "test");

  const doc = baseDoc();
  doc.description = description;
  // 统一把 URL / 头 / 参数 / 请求体 / 鉴权里可能出现的 “::name” 与 Postman
  // 动态变量转成 Reqora 写法；再把已声明且有默认值的 “:name” 路径变量转成
  // “{{name}}”（默认值登记进环境变量）。
  const draft = normalizeImportedStrings(
    newDraft({
      name: asString(item.name) || `${resolvedMethod} ${url}`,
      description,
      folder: folderPath,
      method: resolvedMethod as HttpMethod,
      url,
      headers,
      query,
      body,
      auth,
      doc,
    }),
  );
  if (preScript) draft.preScript = preScript;
  if (postScript) draft.postScript = postScript;
  // 集合 / 分组变量里声明过的名字也算「已声明」（部分集合把 baseUrl 写成
  // “:baseUrl”），因此 declared = url.variable ∪ 已收集的变量（含当前值）。
  const declared = new Map(pathVars.map((entry) => [entry.key, entry.value]));
  for (const entry of variables) {
    if (!declared.has(entry.key)) declared.set(entry.key, entry.value);
  }
  const convertedUrl = convertPostmanPathParams(draft.url, declared, variables);
  return convertedUrl === draft.url ? draft : { ...draft, url: convertedUrl };
}

/** Postman 的 url 可能是字符串，也可能是 { raw, query, host, path, variable } 对象。 */
function parsePostmanUrl(v: unknown): {
  url: string;
  query: KeyValue[];
  /** url.variable 里声明的路径变量 [{ key, value }]（:name 写法的默认值）。 */
  pathVars: { key: string; value: string }[];
} {
  const hashIdxOf = (s: string) => {
    const i = s.indexOf("#");
    return i === -1 ? s : s.slice(0, i);
  };
  const rec = asRecord(v);
  if (!rec) {
    // 字符串 URL：把 query 部分拆出来
    const raw = asString(v);
    const qIdx = raw.indexOf("?");
    if (qIdx === -1) return { url: hashIdxOf(raw), query: [], pathVars: [] };
    return {
      url: hashIdxOf(raw.slice(0, qIdx)),
      query: parseUrlEncodedPairs(raw.slice(qIdx + 1)),
      pathVars: [],
    };
  }
  // Postman 把 ":id" 形式的路径变量与默认值放在 url.variable 里。
  const pathVars = asArray(rec.variable)
    .map((entry) => asRecord(entry))
    .filter((entry): entry is Record<string, unknown> => entry !== null && !isBlank(entry.key))
    .map((entry) => ({ key: asString(entry.key).trim(), value: asString(entry.value) }));
  const raw = asString(rec.raw);
  if (raw) {
    const qIdx = raw.indexOf("?");
    if (qIdx === -1) return { url: hashIdxOf(raw), query: [], pathVars };
    // raw 已含 query：以 raw 为准，避免与 query 数组重复
    return {
      url: hashIdxOf(raw.slice(0, qIdx)),
      query: parseUrlEncodedPairs(raw.slice(qIdx + 1)),
      pathVars,
    };
  }
  const host = asArray(rec.host).map(asString).join(".");
  const path = asArray(rec.path).map(asString).join("/");
  const url = host && path ? `${host}/${path}` : host || `/${path}`;
  const query = asArray(rec.query)
    .map((q) => asRecord(q))
    .filter((q): q is Record<string, unknown> => q !== null && !isBlank(q.key))
    .map((q) => row(asString(q.key), asString(q.value), q.disabled !== true));
  return { url: hashIdxOf(url), query, pathVars };
}

const PATH_PARAM_BOUNDARY = "(^|[^A-Za-z0-9_$-])";

/**
 * 把 URL 里声明的 Postman 路径变量 “:name” 转成 Reqora 的 “{{name}}”：
 * 只转换「名称已声明且有默认值」的变量（默认值同时登记进环境变量，否则
 * 导入后是未定义变量）；无默认值的 “:name” 保留原样，继续作为 Reqora 的
 * 路径参数（在 Params → 路径参数 里填写）。集合 / 分组变量里已声明的名字
 * （如把 baseUrl 写成 “:baseUrl”）同样转换。
 */
function convertPostmanPathParams(
  url: string,
  declared: Map<string, string>,
  variables: KeyValue[],
): string {
  let out = url;
  for (const [key, value] of declared) {
    if (!value.trim()) continue;
    const pattern = new RegExp(
      `${PATH_PARAM_BOUNDARY}:${escapeRegExp(key)}(?=$|[^A-Za-z0-9_$-])`,
      "g",
    );
    const replaced = out.replace(pattern, (_whole, lead: string) => `${lead}{{${key}}}`);
    if (replaced === out) continue;
    out = replaced;
    if (!variables.some((item) => item.key === key)) {
      variables.push(row(key, normalizePostmanVar(value)));
    }
  }
  return out;
}

function parsePostmanBody(
  request: Record<string, unknown>,
  headers: KeyValue[],
  warnings: string[],
): BodySpec {
  const body = asRecord(request.body);
  if (!body) return { type: "none" };
  const contentTypeHeader = headers
    .find((h) => h.key.toLowerCase() === "content-type")
    ?.value.toLowerCase();
  const mode = asString(body.mode);

  if (mode === "raw") {
    const content = asString(body.raw);
    const language = asString(asRecord(asRecord(body.options)?.raw)?.language);
    if (language === "json") return { type: "json", content };
    try {
      JSON.parse(content);
      return { type: "json", content };
    } catch {
      return { type: "raw", content, contentType: contentTypeHeader || "text/plain" };
    }
  }
  if (mode === "urlencoded") {
    const items = asArray(body.urlencoded)
      .map((kv) => asRecord(kv))
      .filter((kv): kv is Record<string, unknown> => kv !== null && !isBlank(kv.key))
      .map((kv) => row(asString(kv.key), asString(kv.value), kv.disabled !== true));
    return { type: "formUrlEncoded", items };
  }
  if (mode === "formdata") {
    const items: FormPart[] = [];
    for (const entry of asArray(body.formdata)) {
      const kv = asRecord(entry);
      if (!kv || isBlank(kv.key)) continue;
      if (asString(kv.type) === "file") {
        const src = asArray(kv.src).map(asString).find((s) => s !== "") ?? asString(kv.src);
        items.push({
          ...row(asString(kv.key), ""),
          file: true,
          fileName: src ? src.split(/[\\/]/).pop() : "",
        });
        warnings.push(`multipart 文件 “${asString(kv.key)}” 的内容无法内嵌，仅保留文件名（${src || "未知"}）`);
      } else {
        items.push(row(asString(kv.key), asString(kv.value), kv.disabled !== true));
      }
    }
    return { type: "formData", items };
  }
  if (mode === "graphql") {
    const g = asRecord(body.graphql);
    const vars = g?.variables;
    return {
      type: "graphql",
      query: asString(g?.query),
      variables:
        vars === undefined || vars === null
          ? ""
          : typeof vars === "string"
            ? vars
            : JSON.stringify(vars, null, 2),
    };
  }
  if (mode === "file") {
    warnings.push("Postman 二进制（file）请求体无法导入文件内容，已置为空请求体");
    return { type: "none" };
  }
  warnings.push(`未识别的 Postman body mode “${mode}”，已置为空请求体`);
  return { type: "none" };
}

function parsePostmanAuth(auth: Record<string, unknown> | null, warnings?: string[]): AuthSpec | null {
  if (!auth) return null;
  const type = asString(auth.type);
  const pick = (list: unknown, key: string): string => {
    for (const entry of asArray(list)) {
      const rec = asRecord(entry);
      if (rec && asString(rec.key) === key) return asString(rec.value);
    }
    return "";
  };
  if (type === "bearer") return { type: "bearer", token: pick(auth.bearer, "token") };
  if (type === "basic")
    return { type: "basic", username: pick(auth.basic, "username"), password: pick(auth.basic, "password") };
  if (type === "digest")
    return { type: "digest", username: pick(auth.digest, "username"), password: pick(auth.digest, "password") };
  if (type === "ntlm")
    return {
      type: "ntlm",
      username: pick(auth.ntlm, "username"),
      password: pick(auth.ntlm, "password"),
      domain: pick(auth.ntlm, "domain") || undefined,
      workstation: pick(auth.ntlm, "workstation") || undefined,
    };
  if (type === "apikey") {
    const loc = pick(auth.apikey, "in");
    return {
      type: "apiKey",
      key: pick(auth.apikey, "key"),
      value: pick(auth.apikey, "value"),
      location: loc === "query" ? "query" : "header",
    };
  }
  if (type === "noauth" || type === "") return null;
  warnings?.push("未识别的鉴权方案：已降级为 none，密钥不会写入工作区");
  return null; // 未知类型宽容处理：视为未配置
}

/**
 * 解析单独导出的 Postman 环境文件（*.postman_environment.json）。
 *
 * 结构：{ name, values: [{ key, value, enabled, type }], _postman_variable_scope }。
 * Postman 的集合与环境变量是分两个文件导出的，因此这里只生成 Environment、
 * 不生成集合；导入后按变量名与集合里的 {{baseUrl}} 等占位符对应。
 *
 * @throws 非合法 JSON / 没有可用变量时抛出中文 Error。
 */
export function importPostmanEnvironment(json: string): ImportResult {
  const warnings: string[] = [];
  let data: unknown;
  try {
    data = JSON.parse(json);
  } catch {
    throw new Error("无法解析 Postman 环境文件：内容不是合法 JSON");
  }
  const root = asRecord(data);
  if (!root) throw new Error("无法解析 Postman 环境文件：根节点不是对象");
  const values = asArray(root.values);
  if (values.length === 0) throw new Error("Postman 环境文件中没有 values 变量");

  const variables: KeyValue[] = [];
  collectPostmanVariables(values, variables);
  if (variables.length === 0) throw new Error("Postman 环境文件中没有可用的变量");

  const hiddenSecrets = values.filter((entry) => {
    const rec = asRecord(entry);
    return rec !== null && asString(rec.type) === "secret" && isBlank(rec.value);
  }).length;
  if (hiddenSecrets > 0) {
    warnings.push(`${hiddenSecrets} 个 secret 变量的值未随环境文件导出，导入后请手动填写`);
  }
  return {
    collections: [],
    environments: [{ name: asString(root.name) || "Postman 环境", variables }],
    warnings,
  };
}
