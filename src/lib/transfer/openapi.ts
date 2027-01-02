/**
 * OpenAPI 3.0 导入（JSON 与常见 YAML 子集）与导出（JSON）。
 */
import type {
  AuthSpec,
  BodySpec,
  DataModel,
  Environment,
  FormPart,
  HttpMethod,
  KeyValue,
  ParamMeta,
  RequestDraft,
  ResponseExample,
  ResponseParam,
  WorkspaceSnapshot,
} from "../../types.ts";
import {
  responseParamsToHeaders,
  responseParamsToSchema,
  schemaToResponseParams,
} from "../responseParams.ts";
import { resolveRequestAuth } from "../auth.ts";
import { isPrivateVariable, maskPrivateText, privateContext } from "../privateValues.ts";
import { uid } from "../id.ts";
import { setOwn } from "../ownProperties.ts";
import type { ImportResult } from "./shared.ts";
import {
  asArray,
  asRecord,
  asString,
  baseDoc,
  newDraft,
  row,
} from "./shared.ts";
import { parseMinimalYaml } from "./yaml.ts";

// ------------------------------------------------------ importOpenApi ----

/** 解析 OpenAPI 3.0.x（JSON 或常见 YAML 子集）为请求集合。 */
export function importOpenApi(jsonOrYaml: string): ImportResult {
  const text = jsonOrYaml.trim();
  if (text === "") throw new Error("无法解析 OpenAPI：内容为空");
  let data: unknown;
  if (text.startsWith("{")) {
    try {
      data = JSON.parse(text);
    } catch {
      throw new Error("无法解析 OpenAPI：内容以 “{” 开头但不是合法 JSON");
    }
  } else {
    try {
      data = parseMinimalYaml(text);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      throw new Error(
        `无法解析 OpenAPI 文本：${msg}。当前仅支持 JSON 与常见 YAML 子集，建议先把文档转换为 JSON 再导入`,
      );
    }
  }
  const root = asRecord(data);
  if (!root) throw new Error("无法解析 OpenAPI：根节点不是对象");

  const warnings = new Set<string>();
  const openapi = asString(root.openapi);
  if (openapi && !openapi.startsWith("3.")) {
    warnings.add(`OpenAPI 版本为 ${openapi}，本工具仅针对 3.0.x 设计，可能解析不完整`);
  }
  if (!openapi && asString(root.swagger)) {
    warnings.add("检测到 Swagger 2.0 文档，仅做尽力解析，建议先用工具转换为 OpenAPI 3.0");
  }

  const info = asRecord(root.info);
  const title = asString(info?.title) || "导入的 OpenAPI 接口";

  // servers[0].url → baseUrl 环境变量
  const environments: Omit<Environment, "id">[] = [];
  const serverUrl = asString(asRecord(asArray(root.servers)[0])?.url);
  if (serverUrl) {
    environments.push({
      name: `${title} 环境`,
      variables: [row("baseUrl", serverUrl)],
    });
  }

  const schemes = asRecord(root.components ? asRecord(root.components)?.securitySchemes : null);
  const rootSecurity = Array.isArray(root.security) ? root.security : null;
  const importedModels = importDataModels(root, warnings);

  const items: RequestDraft[] = [];
  const paths = asRecord(root.paths);
  if (!paths) warnings.add("文档中没有 paths 节点，未导入任何接口");
  else {
    for (const path of Object.keys(paths)) {
      const pathItem = asRecord(paths[path]);
      if (!pathItem) continue;
      for (const methodKey of ["get", "post", "put", "patch", "delete", "head", "options", "trace", "connect"]) {
        const op = asRecord(pathItem[methodKey]);
        if (!op) continue;
        if (methodKey === "trace" || methodKey === "connect") {
          warnings.add(`路径 ${path} 的 ${methodKey.toUpperCase()} 方法不受支持，已跳过`);
          continue;
        }
        items.push(
          parseOpenApiOperation(root, path, methodKey, op, pathItem, {
            serverUrl,
            schemes,
            rootSecurity,
            warnings,
            modelIds: importedModels.ids,
          }),
        );
      }
    }
  }
  if (items.length === 0) warnings.add("没有从文档中导入任何接口");
  return {
    collections: [{ name: title, items }],
    environments,
    warnings: [...warnings],
    dataModels: importedModels.models,
  };
}

interface OpenApiOpContext {
  serverUrl: string;
  schemes: Record<string, unknown> | null;
  rootSecurity: unknown[] | null;
  warnings: Set<string>;
  modelIds: Map<string, string>;
}

function parseOpenApiOperation(
  root: Record<string, unknown>,
  path: string,
  methodKey: string,
  op: Record<string, unknown>,
  pathItem: Record<string, unknown>,
  ctx: OpenApiOpContext,
): RequestDraft {
  const { warnings } = ctx;
  const method = methodKey.toUpperCase() as HttpMethod;
  const url = (ctx.serverUrl ? "{{baseUrl}}" : "") + path; // {param} 保留原样

  // parameters：pathItem 级 + operation 级
  const query: KeyValue[] = [];
  const headers: KeyValue[] = [];
  const pathVariables = new Map<string, KeyValue>();
  const paramMeta: Record<string, ParamMeta> = {};
  for (const p of [...asArray(pathItem.parameters), ...asArray(op.parameters)]) {
    const param = asRecord(p);
    if (!param) continue;
    const loc = asString(param.in);
    const name = asString(param.name);
    if (!name) continue;
    const schema = resolveRef(root, param.schema);
    const schemaRec = asRecord(schema);
    const example = param.example !== undefined ? param.example : schemaRec?.example;
    const exampleText = example === undefined ? "" : asString(example);
    // OpenAPI 的 path 参数对应 URL 里的 {name} 占位符。Reqora 在
    // pathVariables 中保存其示例值，发送前由 resolveRequestUrl 替换。
    if (loc === "path") {
      pathVariables.set(name, row(name, exampleText));
      continue;
    }
    if (loc !== "query" && loc !== "header") {
      warnings.add(`路径 ${path} 的参数 ${name} 位于 ${loc}，Reqora 暂不支持，已跳过`);
      continue;
    }
    const kv = row(name, "");
    (loc === "query" ? query : headers).push(kv);
    const meta: ParamMeta = {
      type: asString(schemaRec?.type) || "string",
      required: param.required === true,
      description: asString(param.description),
      example: exampleText,
    };
    if (meta.description || meta.example || meta.required || meta.type !== "string") {
      paramMeta[`${loc === "query" ? "q" : "h"}:${kv.id}`] = meta;
    }
  }

  // requestBody → body
  const body = parseOpenApiRequestBody(root, op, path, warnings);

  // security → auth
  const security = Array.isArray(op.security) ? op.security : ctx.rootSecurity;
  const auth = securityToAuth(security, ctx.schemes, warnings, path);

  // 文档
  const description = asString(op.description);
  const doc = baseDoc();
  doc.summary = asString(op.summary);
  doc.description = description;
  doc.paramMeta = paramMeta;
  doc.responses = parseOpenApiResponses(root, op, warnings, ctx.modelIds);

  const tags = asArray(op.tags).map(asString).filter((t) => t !== "");
  const draft = newDraft({
    name: asString(op.summary) || asString(op.operationId) || `${method} ${path}`,
    description,
    folder: tags[0] ?? "",
    method,
    url,
    headers,
    query,
    body,
    auth,
    doc,
  });
  draft.pathVariables = [...pathVariables.values()];
  return draft;
}

/** 解析本地 $ref（#/components/schemas/...），最多 5 层。 */
function resolveRef(root: Record<string, unknown>, schema: unknown, depth = 0): unknown {
  const rec = asRecord(schema);
  if (!rec || typeof rec.$ref !== "string" || depth > 5) return schema;
  const ref = rec.$ref;
  if (!ref.startsWith("#/")) return schema;
  let cur: unknown = root;
  for (const seg of ref.slice(2).split("/")) {
    cur = asRecord(cur)?.[seg.replace(/~1/g, "/").replace(/~0/g, "~")];
    if (cur === undefined) return schema;
  }
  return resolveRef(root, cur, depth + 1);
}

const SCHEMA_REF_PREFIX = "#/components/schemas/";
const MAX_IMPORTED_MODELS = 200;

function decodePointerSegment(value: string): string {
  return value.replace(/~1/g, "/").replace(/~0/g, "~");
}

function schemaRefName(value: unknown): string | null {
  if (typeof value !== "string" || !value.startsWith(SCHEMA_REF_PREFIX)) return null;
  const tail = value.slice(SCHEMA_REF_PREFIX.length);
  if (tail === "" || tail.includes("/")) return null;
  return decodePointerSegment(tail);
}

/**
 * Rewrites `#/components/schemas/Foo` into `model://Foo` so a schema saved as
 * a workspace data model can resolve sibling refs through the model registry.
 * Only `$ref` values are touched; examples/descriptions keep their raw text.
 */
function rewriteSchemaRefs(value: unknown, depth = 0): unknown {
  if (depth > 12) return value;
  if (Array.isArray(value)) return value.map((item) => rewriteSchemaRefs(item, depth + 1));
  const rec = asRecord(value);
  if (!rec) return value;
  const out: Record<string, unknown> = {};
  for (const [key, child] of Object.entries(rec)) {
    if (key === "$ref") {
      const name = schemaRefName(child);
      setOwn(out, key, name === null ? child : `model://${name}`);
    } else {
      setOwn(out, key, rewriteSchemaRefs(child, depth + 1));
    }
  }
  return out;
}

/** Import OpenAPI component schemas as reusable, validated data models. */
function importDataModels(root: Record<string, unknown>, warnings: Set<string>) {
  const components = asRecord(root.components);
  const schemas = asRecord(components?.schemas);
  const models: DataModel[] = [];
  const ids = new Map<string, string>();
  if (!schemas) return { models, ids };
  for (const name of Object.keys(schemas)) {
    if (models.length >= MAX_IMPORTED_MODELS) {
      warnings.add(`组件 schema 超过 ${MAX_IMPORTED_MODELS} 个，其余未导入为数据模型`);
      break;
    }
    if (!name.trim()) continue;
    const rewritten = asRecord(rewriteSchemaRefs(schemas[name]));
    if (!rewritten) {
      warnings.add(`组件 schema ${name} 不是对象，未导入为数据模型`);
      continue;
    }
    const id = uid();
    ids.set(name, id);
    models.push({
      id,
      name,
      description: asString(rewritten.description),
      schemaText: JSON.stringify(rewritten, null, 2),
      updatedAt: 0,
    });
  }
  return { models, ids };
}

/** Bind a response example to the component model its schema references. */
function responseModelId(
  mediaType: Record<string, unknown>,
  modelIds: Map<string, string>,
): string | undefined {
  const raw = asRecord(mediaType.schema);
  if (!raw) return undefined;
  const candidates = [raw, ...asArray(raw.allOf).map(asRecord)].filter(
    (item): item is Record<string, unknown> => !!item,
  );
  for (const candidate of candidates) {
    const name = schemaRefName(candidate.$ref);
    if (name !== null) {
      const id = modelIds.get(name);
      if (id) return id;
    }
  }
  return undefined;
}

/** 取 media type 上的示例：example > schema.example > examples[*].value。 */
function mediaExample(root: Record<string, unknown>, mediaType: Record<string, unknown>): unknown | undefined {
  if (mediaType.example !== undefined) return mediaType.example;
  const schema = resolveRef(root, mediaType.schema);
  const schemaRec = asRecord(schema);
  if (schemaRec && schemaRec.example !== undefined) return schemaRec.example;
  const examples = asRecord(mediaType.examples);
  if (examples) {
    for (const key of Object.keys(examples)) {
      const ex = asRecord(examples[key]);
      if (ex && ex.value !== undefined) return ex.value;
    }
  }
  return undefined;
}

/** 按 required 属性合成一个空示例对象。 */
function exampleFromSchema(schema: unknown): unknown {
  const rec = asRecord(schema);
  if (!rec) return {};
  const type = asString(rec.type) || (rec.properties ? "object" : "");
  if (type === "object" || rec.properties) {
    const props = asRecord(rec.properties) ?? {};
    const required = Array.isArray(rec.required) ? rec.required.map(String) : [];
    const keys = required.length > 0 ? required : Object.keys(props);
    const out: Record<string, unknown> = {};
    for (const k of keys) {
      const prop = resolveRef(rec, props[k]);
      const propRec = asRecord(prop);
      if (propRec?.example !== undefined) setOwn(out, k, propRec.example);
      else if (propRec?.default !== undefined) setOwn(out, k, propRec.default);
      else setOwn(out, k, exampleFromSchema(prop));
    }
    return out;
  }
  if (type === "array") return [exampleFromSchema(rec.items)];
  if (type === "string") return "";
  if (type === "number" || type === "integer") return 0;
  if (type === "boolean") return false;
  return {};
}

function parseOpenApiRequestBody(
  root: Record<string, unknown>,
  op: Record<string, unknown>,
  path: string,
  warnings: Set<string>,
): BodySpec {
  const rb = asRecord(op.requestBody);
  if (!rb) return { type: "none" };
  const content = asRecord(rb.content);
  if (!content) return { type: "none" };

  const jsonKey = Object.keys(content).find((k) => k.toLowerCase().includes("json"));
  if (jsonKey) {
    const mediaType = asRecord(content[jsonKey]) ?? {};
    let example = mediaExample(root, mediaType);
    if (example === undefined) {
      const schema = resolveRef(root, mediaType.schema);
      example = exampleFromSchema(schema);
    }
    let content2: string;
    try {
      content2 = JSON.stringify(example, null, 2) ?? "";
    } catch {
      content2 = "";
    }
    return { type: "json", content: content2 };
  }

  const formKey = Object.keys(content).find((k) => /x-www-form-urlencoded/.test(k));
  if (formKey) {
    const schema = asRecord(resolveRef(root, asRecord(content[formKey])?.schema));
    const props = asRecord(schema?.properties) ?? {};
    return {
      type: "formUrlEncoded",
      items: Object.keys(props).map((k) => row(k, asString(asRecord(props[k])?.example))),
    };
  }

  const multipartKey = Object.keys(content).find((k) => /multipart\/form-data/.test(k));
  if (multipartKey) {
    const schema = asRecord(resolveRef(root, asRecord(content[multipartKey])?.schema));
    const props = asRecord(schema?.properties) ?? {};
    const items: FormPart[] = Object.keys(props).map((k) => {
      const prop = asRecord(resolveRef(root, props[k])) ?? {};
      if (asString(prop.format) === "binary") {
        return { ...row(k, ""), file: true, fileName: "", contentType: "" };
      }
      return row(k, asString(prop.example));
    });
    return { type: "formData", items };
  }

  const firstKey = Object.keys(content)[0];
  if (firstKey) {
    warnings.add(`路径 ${path} 的请求体类型 ${firstKey} 不常见，已按 raw 文本导入`);
    const mediaType = asRecord(content[firstKey]) ?? {};
    const example = mediaExample(root, mediaType);
    return {
      type: "raw",
      content: example === undefined ? "" : typeof example === "string" ? example : JSON.stringify(example, null, 2),
      contentType: firstKey,
    };
  }
  return { type: "none" };
}

function parseOpenApiResponses(
  root: Record<string, unknown>,
  op: Record<string, unknown>,
  warnings: Set<string>,
  modelIds: Map<string, string>,
): ResponseExample[] {
  const responses = asRecord(op.responses);
  if (!responses) return [];
  const out: ResponseExample[] = [];
  for (const statusKey of Object.keys(responses)) {
    const rec = asRecord(responses[statusKey]);
    if (!rec) continue;
    const status = statusKey === "default" ? 200 : parseInt(statusKey, 10);
    if (Number.isNaN(status)) {
      warnings.add(`响应状态码 “${statusKey}” 无法识别，已按 200 处理`);
    }
    const content = asRecord(rec.content);
    let contentType = "application/json";
    let body = "";
    let modelId: string | undefined;
    let params: ResponseParam[] = [];
    if (content) {
      const key = Object.keys(content)[0];
      if (key) {
        contentType = key;
        const mediaType = asRecord(content[key]) ?? {};
        modelId = responseModelId(mediaType, modelIds);
        const example = mediaExample(root, mediaType);
        if (example !== undefined) {
          body = typeof example === "string" ? example : JSON.stringify(example, null, 2);
        }
        // 把 OpenAPI response schema / headers 还原成可编辑的响应字段文档。
        params = schemaToResponseParams(resolveRef(root, mediaType.schema), rec.headers);
      }
    }
    out.push({
      id: uid(),
      name: asString(rec.summary) || (statusKey === "default" ? "默认响应" : `响应 ${statusKey}`),
      status: Number.isNaN(status) ? 200 : status,
      contentType,
      body,
      description: asString(rec.description),
      ...(modelId ? { modelId } : {}),
      params,
    });
  }
  return out;
}

function securityToAuth(
  security: unknown[] | null,
  schemes: Record<string, unknown> | null,
  warnings: Set<string>,
  path: string,
): AuthSpec {
  for (const entry of security ?? []) {
    const rec = asRecord(entry);
    if (!rec) continue;
    for (const name of Object.keys(rec)) {
      const scheme = asRecord(schemes?.[name]);
      if (!scheme) {
        warnings.add(`路径 ${path} 引用了未定义的 securityScheme “${name}”，已忽略`);
        continue;
      }
      const type = asString(scheme.type);
      if (type === "http") {
        const s = asString(scheme.scheme).toLowerCase();
        if (s === "basic") return { type: "basic", username: "", password: "" };
        if (s === "bearer") return { type: "bearer", token: "" };
        if (s === "digest") return { type: "digest", username: "", password: "" };
        if (s === "ntlm") return { type: "ntlm", username: "", password: "" };
        warnings.add(`路径 ${path} 的 HTTP 安全方案 “${s}” 不受支持，已忽略`);
      } else if (type === "apiKey") {
        const loc = asString(scheme.in);
        if (loc !== "header" && loc !== "query") {
          warnings.add(`路径 ${path} 的 apiKey 位于 ${loc}，暂不支持，已忽略`);
          continue;
        }
        return { type: "apiKey", key: asString(scheme.name), value: "", location: loc };
      } else {
        warnings.add(`路径 ${path} 的安全方案类型 “${type}” 不受支持，已忽略`);
      }
    }
  }
  return { type: "none" };
}

// ------------------------------------------------------ exportOpenApi ----

function findBaseUrl(snapshot: WorkspaceSnapshot): string {
  for (const env of snapshot.environments ?? []) {
    for (const v of env.variables ?? []) {
      if (v.key === "baseUrl" && v.enabled && v.value.trim() !== "") return v.value.trim();
    }
  }
  return "";
}

function rowParam(
  r: KeyValue,
  loc: "query" | "header" | "path",
  meta: ParamMeta | undefined,
): Record<string, unknown> {
  const param: Record<string, unknown> = {
    name: r.key,
    in: loc,
    schema: { type: meta && meta.type !== "" ? meta.type : "string" },
  };
  const description = meta?.description ?? "";
  if (description) param.description = description;
  if (loc === "path" || meta?.required) param.required = true;
  // 私密行（secret === true）连文档元数据里的 example 都不带出去，
  // 只保留参数名，让协作者自己填。
  const example = isPrivateVariable(r) ? "" : meta?.example || r.value;
  if (example) param.example = example;
  return param;
}

function authToSecurity(
  auth: AuthSpec,
  securitySchemes: Record<string, unknown>,
): Array<Record<string, string[]>> | null {
  if (auth.type === "basic") {
    if (!securitySchemes.basicAuth) securitySchemes.basicAuth = { type: "http", scheme: "basic" };
    return [{ basicAuth: [] }];
  }
  if (auth.type === "bearer") {
    if (!securitySchemes.bearerAuth) securitySchemes.bearerAuth = { type: "http", scheme: "bearer" };
    return [{ bearerAuth: [] }];
  }
  if (auth.type === "digest") {
    if (!securitySchemes.digestAuth) securitySchemes.digestAuth = { type: "http", scheme: "digest" };
    return [{ digestAuth: [] }];
  }
  if (auth.type === "ntlm") {
    if (!securitySchemes.ntlmAuth) securitySchemes.ntlmAuth = { type: "http", scheme: "ntlm" };
    return [{ ntlmAuth: [] }];
  }
  if (auth.type === "apiKey") {
    const id = `apiKey_${(auth.key || "key").replace(/[^A-Za-z0-9_.-]/g, "_")}`;
    if (!securitySchemes[id])
      securitySchemes[id] = { type: "apiKey", name: auth.key, in: auth.location };
    return [{ [id]: [] }];
  }
  if (auth.type === "oauth2") {
    if (!securitySchemes.oauth2Auth)
      securitySchemes.oauth2Auth = {
        type: "oauth2",
        description: "OAuth 2.0（凭据已省略）",
        flows: {
          authorizationCode: {
            authorizationUrl: auth.authUrl || "<authUrl>",
            tokenUrl: auth.tokenUrl || "<tokenUrl>",
            scopes: {},
          },
        },
      };
    return [{ oauth2Auth: [] }];
  }
  if (auth.type === "awsSigV4") {
    if (!securitySchemes.awsSigV4)
      securitySchemes.awsSigV4 = {
        type: "apiKey",
        name: "Authorization",
        in: "header",
        description: `AWS SigV4 region=${auth.region} service=${auth.service}（密钥已省略）`,
      };
    return [{ awsSigV4: [] }];
  }
  if (auth.type === "mtls") {
    if (!securitySchemes.mtls)
      securitySchemes.mtls = { type: "mutualTLS", description: "mTLS 客户端证书已省略" };
    return [{ mtls: [] }];
  }
  return null;
}

function jsonOrString(s: string): unknown {
  try {
    return JSON.parse(s);
  } catch {
    return s;
  }
}

function redactExportValue(
  value: unknown,
  safeText: (text: string) => string,
): unknown {
  if (typeof value === "string") return safeText(value);
  if (Array.isArray(value)) return value.map((item) => redactExportValue(item, safeText));
  if (value && typeof value === "object") {
    return Object.fromEntries(
      Object.entries(value as Record<string, unknown>).map(([key, child]) => [
        safeText(key),
        redactExportValue(child, safeText),
      ]),
    );
  }
  return value;
}

/**
 * 把工作区全部接口导出为 OpenAPI 3.0 JSON（paths 平铺、{{baseUrl}} 前缀剥离、
 * JSON 请求体尝试 JSON.parse 后作为 schema.example、doc.paramMeta 写入 parameter
 * description、doc.responses 写入 responses 示例）。
 */
export function exportOpenApi(snapshot: WorkspaceSnapshot): string {
  const paths: Record<string, Record<string, unknown>> = {};
  const securitySchemes: Record<string, unknown> = {};
  // 私密变量的值可能在请求里被硬编码（而不只是 {{模板}}），所以导出的
  // 自由文本也过一遍同样的策略。没有私密变量时原样返回，输出不变。
  const privateCtx = privateContext(snapshot);
  const safeText = (text: string) => maskPrivateText(text, privateCtx);

  for (const collection of snapshot.collections ?? []) {
    for (const item of collection.items ?? []) {
      const rawUrl = item.url.trim();
      if (rawUrl === "") continue;
      let path = safeText(rawUrl.replace(/^\{\{baseUrl\}\}/, ""));
      if (!path.startsWith("/")) path = `/${path}`;
      const pathObj = (paths[path] ??= {});
      const method = item.method.toLowerCase();
      const doc = item.doc;

      const operation: Record<string, unknown> = {};
      if (doc?.summary) operation.summary = safeText(doc.summary);
      const description = doc?.description || item.description;
      if (description) operation.description = safeText(description);
      operation.tags = [collection.name];

      const parameters: Record<string, unknown>[] = [];
      for (const q of item.query ?? []) {
        if (q.key.trim() === "") continue;
        parameters.push(rowParam(q, "query", doc?.paramMeta?.[`q:${q.id}`]));
      }
      for (const h of item.headers ?? []) {
        const lower = h.key.trim().toLowerCase();
        if (lower === "" || lower === "content-type" || lower === "accept") continue;
        parameters.push(rowParam(h, "header", doc?.paramMeta?.[`h:${h.id}`]));
      }
      for (const p of item.pathVariables ?? []) {
        if (p.key.trim() === "") continue;
        parameters.push(rowParam(p, "path", doc?.paramMeta?.[`p:${p.id}`]));
      }
      // OpenAPI 要求 path 参数显式声明；key 带 in，避免同名 query 参数误判。
      const declared = new Set(
        parameters.map((p) => `${String(p.in)}:${String(p.name)}`),
      );
      for (const match of path.matchAll(/\{([^{}]+)\}/g)) {
        if (!declared.has(`path:${match[1]}`)) {
          parameters.push({ name: match[1], in: "path", required: true, schema: { type: "string" } });
        }
      }
      if (parameters.length > 0) operation.parameters = parameters;

      // `inherit` is a frontend-only marker: resolve it against the collection
      // so the exported document describes the auth actually used at runtime.
      const security = authToSecurity(
        resolveRequestAuth(item, snapshot.collections).auth,
        securitySchemes,
      );
      if (security) operation.security = security;

      const body = item.body;
      if (body.type === "json") {
        // 同一份 body 只做一次脱敏与 JSON 解析：大请求体下这两步都是热路径，
        // 且必须保证 schema.type 与 example 来自完全相同的解析结果。
        const example = jsonOrString(safeText(body.content));
        operation.requestBody = {
          content: {
            "application/json": {
              schema: { type: Array.isArray(example) ? "array" : "object", example },
            },
          },
        };
      } else if (body.type === "raw") {
        operation.requestBody = { content: { [body.contentType || "text/plain"]: { example: body.content } } };
      } else if (body.type === "formUrlEncoded") {
        const properties: Record<string, unknown> = {};
        for (const kv of body.items) {
          if (kv.key.trim() === "") continue;
          setOwn(properties, kv.key, {
            type: "string",
            example: isPrivateVariable(kv) ? "" : safeText(kv.value),
          });
        }
        operation.requestBody = {
          content: { "application/x-www-form-urlencoded": { schema: { type: "object", properties } } },
        };
      } else if (body.type === "formData") {
        const properties: Record<string, unknown> = {};
        for (const part of body.items) {
          if (part.key.trim() === "") continue;
          setOwn(
            properties,
            part.key,
            part.file
              ? { type: "string", format: "binary" }
              : {
                  type: "string",
                  example: isPrivateVariable(part) ? "" : safeText(part.value),
                },
          );
        }
        operation.requestBody = {
          content: { "multipart/form-data": { schema: { type: "object", properties } } },
        };
      } else if (body.type === "binary") {
        operation.requestBody = { content: { [body.contentType || "application/octet-stream"]: { schema: { type: "string", format: "binary" } } } };
      } else if (body.type === "graphql") {
        operation.requestBody = {
          content: { "application/json": { example: { query: body.query, variables: jsonOrString(body.variables) } } },
        };
      }

      if ((doc?.responses ?? []).length > 0) {
        const responses: Record<string, unknown> = {};
        for (const res of doc!.responses) {
          const entry: Record<string, unknown> = {
            description: res.description ? `${res.name} — ${res.description}` : res.name,
          };
          // 响应字段定义写进 OpenAPI schema / headers，导出后仍可再导入回来。
          const schema = responseParamsToSchema(res.params);
          const headers = responseParamsToHeaders(res.params);
          if (schema) {
            // schema 描述字段结构，example 保留原始响应样例，两者并存。
            const media: Record<string, unknown> = { schema };
            if (res.body.trim() !== "") media.example = jsonOrString(res.body);
            entry.content = { [res.contentType || "application/json"]: media };
          } else if (res.body.trim() !== "") {
            entry.content = { [res.contentType || "application/json"]: { example: jsonOrString(res.body) } };
          }
          if (headers) entry.headers = headers;
          responses[String(res.status)] = entry;
        }
        operation.responses = responses;
      }

      pathObj[method] = operation;
    }
  }

  const result: Record<string, unknown> = {
    openapi: "3.0.3",
    info: { title: "Reqora Export", version: "1.0.0" },
  };
  const baseUrl = findBaseUrl(snapshot);
  if (baseUrl) result.servers = [{ url: baseUrl }];
  result.paths = paths;
  if (Object.keys(securitySchemes).length > 0) result.components = { securitySchemes };
  // Apply the privacy boundary to every string and object key in one final
  // pass. This covers raw / GraphQL / response examples as future branches are
  // added, instead of relying on each branch to remember safeText().
  return JSON.stringify(redactExportValue(result, safeText), null, 2);
}
