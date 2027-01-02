/**
 * Markdown 接口文档导出：先 buildDocSitePayload 得到唯一投影，再按文件夹层级渲染。
 */
import type { AuthSpec, Collection, RequestDraft, WorkspaceSnapshot } from "../../types.ts";
import { requestBodyFieldTreeRows, responseParamTreeRows, TREE_INDENT } from "../responseParamTree.ts";
import { resolveRequestAuth } from "../auth.ts";
import {
  buildDocSitePayload,
  folderGroups,
  folderOutline,
  type DocSiteParamRow,
  type DocSiteRequest,
} from "../docSitePayload.ts";

function mdEscape(s: string): string {
  return s.replace(/\|/g, "\\|").replace(/\n/g, " ");
}

/** 参数表格式化器：直接消费 DocSitePayload 的 DocSiteParamRow[]。 */
function mdParamTable(rows: DocSiteParamRow[]): string[] {
  const out: string[] = [];
  out.push("| 参数 | 位置 | 类型 | 必填 | 说明 | 示例 |");
  out.push("| --- | --- | --- | --- | --- | --- |");
  for (const r of rows) {
    out.push(
      `| ${mdEscape(r.name)} | ${mdEscape(r.location ?? "")} | ${mdEscape(r.type || "string")} | ${r.required ? "是" : "否"} | ${mdEscape(r.description ?? "")} | ${mdEscape(r.example)} |`,
    );
  }
  out.push("");
  return out;
}

/**
 * JSON 请求体字段表：与响应字段表一致，按对象层级缩进（specValueList → array
 * → bid），下标折叠进父级。Query / Header 仍走平铺的 mdParamTable。
 */
function mdBodyParamTable(rows: DocSiteParamRow[]): string[] {
  const out: string[] = [];
  out.push("| 参数 | 位置 | 类型 | 必填 | 说明 | 示例 |");
  out.push("| --- | --- | --- | --- | --- | --- |");
  for (const node of requestBodyFieldTreeRows(rows)) {
    const name = `${"　".repeat(node.depth)}${node.leafName}`;
    if (node.isGroup) {
      const item = node.item;
      out.push(
        `| **${mdEscape(name)}** | body | ${mdEscape(node.containerType)} | ${item && item.required ? "是" : "否"} | ${mdEscape(item ? item.description : "")} | ${mdEscape(item ? item.example : "")} |`,
      );
      continue;
    }
    const item = node.item;
    out.push(
      `| ${mdEscape(name)} | body | ${mdEscape(item ? item.type || "string" : "string")} | ${item && item.required ? "是" : "否"} | ${mdEscape(item ? item.description : "")} | ${mdEscape(item ? item.example : "")} |`,
    );
  }
  out.push("");
  return out;
}

/** 与既有 Markdown 标题保持一致（payload 里该表叫 "Header 参数"）。 */
function mdTableLabel(label: string): string {
  return label === "Header 参数" ? "请求头" : label;
}

/**
 * Markdown exports are shareable artifacts: never write live tokens or
 * passwords into the file. Only the scheme and non-secret key names appear;
 * every credential value is a placeholder the reader must fill in.
 */
function mdAuthLine(auth: AuthSpec): string {
  switch (auth.type) {
    case "oauth2":
      return `- 鉴权：OAuth 2.0（${auth.grant}），tokenUrl \`${auth.tokenUrl || "<tokenUrl>"}\`，访问令牌 \`{{token}}\`（值请自行填写）`;
    case "awsSigV4":
      return `- 鉴权：AWS SigV4，region \`${auth.region}\`、service \`${auth.service}\`，密钥 \`<redacted>\`（值请自行填写）`;
    case "mtls":
      return "- 鉴权：mTLS，客户端证书与私钥 `<redacted>`（值请自行填写）";
    case "bearer":
      return "- 鉴权：Bearer，Header `Authorization: Bearer {{token}}`（值请自行填写）";
    case "basic":
      return `- 鉴权：Basic，用户名 \`${auth.username || "{{username}}"}\`、密码 \`{{password}}\`（值请自行填写）`;
    case "digest":
      return `- 鉴权：Digest，用户名 \`${auth.username || "{{username}}"}\`、密码 \`{{password}}\`（发送时自动响应 401 挑战）`;
    case "apiKey":
      return auth.location === "header"
        ? `- 鉴权：API Key，Header \`${auth.key}: {{apiKey}}\`（值请自行填写）`
        : `- 鉴权：API Key，Query 参数 \`${auth.key}={{apiKey}}\`（值请自行填写）`;
    default:
      return "";
  }
}

/**
 * 单个接口的 Markdown 格式化器。heading / resHeading 由文件夹层级决定：
 * 集合根级接口用 `##`（响应示例 `###`），文件夹内降一级（`###` / `####`）。
 *
 * 结构、分组、Query/Header 参数表、响应示例与响应字段表都来自
 * buildDocSitePayload 的 DocSiteRequest，避免与网页版 / HTML 导出重复投影。
 * 仍从原始 RequestDraft 取的三项属于 Markdown 特有格式、不在共享 payload 里：
 * - 标题里的 URL 模板字面量（{{baseUrl}}，导出是可分享模板而非解析后的地址）；
 * - 请求体的富布局（表单表 / GraphQL 分块 / 文件占位）与 paramMeta 注解的 Body 字段表；
 * - 鉴权说明（auth 由集合继承解析而来，DocSitePayload 刻意不含）。
 */
function pushRequestMarkdown(
  out: string[],
  req: DocSiteRequest,
  raw: RequestDraft | undefined,
  collections: Collection[],
  heading: string,
  resHeading: string,
): void {
  const url = (raw?.url || req.url) || "（未填写 URL）";
  out.push(`${heading} ${req.method} ${url} ${req.name}`, "");
  if (req.summary) out.push(`**${req.summary}**`, "");
  if (req.description) out.push(req.description, "");

  if (raw) {
    const authLine = mdAuthLine(resolveRequestAuth(raw, collections).auth);
    if (authLine) out.push(authLine, "");
  }

  // Query / Header 参数表直接消费 payload 的 request.tables（Body 字段表由请求体段产出）。
  for (const table of req.tables) {
    if (table.rows.length === 0 || table.label === "Body 字段") continue;
    out.push(`**${mdTableLabel(table.label)}**`, "");
    out.push(...mdParamTable(table.rows));
  }

  // 请求体富布局：按原始行还原 Markdown 特有的表格 / 代码块 / 文件占位。
  const body = raw?.body;
  const doc = raw?.doc;
  if (body && body.type === "json") {
    const bodyMetaRows: DocSiteParamRow[] = Object.entries(doc?.paramMeta ?? {})
      .filter(([k]) => k.startsWith("b:"))
      .map(([k, meta]) => ({
        name: k.slice(2),
        type: meta.type || "string",
        required: !!meta.required,
        example: meta.example ?? "",
        description: meta.description ?? "",
        location: "body",
      }));
    if (bodyMetaRows.length > 0) {
      out.push("**Body 字段**", "");
      out.push(...mdBodyParamTable(bodyMetaRows));
    }
    out.push("**请求体**（JSON）", "", "```json", body.content, "```", "");
  } else if (body && body.type === "raw") {
    out.push(`**请求体**（${body.contentType || "text/plain"}）`, "", "```", body.content, "```", "");
  } else if (body && body.type === "formUrlEncoded") {
    const rows: DocSiteParamRow[] = body.items
      .filter((kv) => kv.key.trim() !== "")
      .map((kv) => ({ name: kv.key, type: "string", required: false, example: kv.value, description: "", location: "body" }));
    out.push("**请求体**（form-urlencoded）", "");
    out.push(...mdParamTable(rows));
  } else if (body && body.type === "formData") {
    const rows: DocSiteParamRow[] = body.items
      .filter((p) => p.key.trim() !== "")
      .map((p) => ({
        name: p.key,
        type: "string",
        required: false,
        example: p.file ? `（文件 ${p.fileName || "?"}）` : p.value,
        description: "",
        location: "body",
      }));
    out.push("**请求体**（multipart/form-data）", "");
    out.push(...mdParamTable(rows));
  } else if (body && body.type === "binary") {
    out.push(`**请求体**（二进制文件：${body.fileName || "未命名"}，${body.contentType || "application/octet-stream"}）`, "");
  } else if (body && body.type === "graphql") {
    out.push("**请求体**（GraphQL）", "", "```graphql", body.query, "```", "");
    if (body.variables.trim() !== "") out.push("变量：", "```json", body.variables, "```", "");
  }

  // 响应示例：消费 payload 的 request.responses 与各自的 Body / Header 字段表。
  if (req.responses.length > 0) {
    out.push("**响应示例**", "");
    for (const res of req.responses) {
      const desc = res.description ? `：${res.description}` : "";
      out.push(`${resHeading} ${res.name}（${res.status}）${desc}`, "");
      for (const table of res.tables) {
        out.push(`**${table.label}**`, "");
        out.push("| 参数 | 类型 | 必填 | 说明 | 示例 |");
        out.push("| --- | --- | --- | --- | --- |");
        // 字段按对象层级缩进；父级判定 / 缩进层级 / 显示名统一取树行契约字段。
        for (const node of responseParamTreeRows(table.rows)) {
          const name = `${"　".repeat(node.indent / TREE_INDENT)}${node.leafName}`;
          if (node.isGroup) {
            out.push(`| **${mdEscape(name)}** | ${mdEscape(node.containerType)} | 否 |  |  |`);
            continue;
          }
          const item = node.item;
          out.push(
            `| ${mdEscape(name)} | ${mdEscape(item ? item.type || "string" : "string")} | ${item && item.required ? "是" : "否"} | ${mdEscape(item ? item.description : "")} | ${mdEscape(item ? item.example : "")} |`,
          );
        }
        out.push("");
      }
      if (res.text.trim() !== "") {
        out.push("```" + res.lang, res.text, "```", "");
      }
    }
  }
}

/**
 * 把工作区全部接口导出为 Markdown 接口文档。
 * 先 buildDocSitePayload(snapshot) 拿到唯一一份投影，再按文件夹分组
 * （与侧边栏一致：根级接口在前、文件夹按路径字母序）交给 Markdown 格式化器。
 * 公共章节由调用方 docPagesToMarkdown 前置拼接，这里只渲染集合内容。
 */
export function exportMarkdown(snapshot: WorkspaceSnapshot): string {
  const payload = buildDocSitePayload(snapshot, { variables: {} });
  const collections = snapshot.collections ?? [];
  const rawById = new Map<string, RequestDraft>();
  for (const collection of collections) {
    for (const item of collection.items ?? []) rawById.set(item.id, item);
  }
  const out: string[] = [];
  if (payload.collections.length === 0) {
    out.push("# API 文档", "", "（空工作区：没有可导出的接口）", "");
  }
  for (const collection of payload.collections) {
    out.push(`# ${collection.name}`, "");
    // 多级文件夹按层级展开标题：一级文件夹 ##，其下接口 ###；
    // 二级文件夹 ###，其下接口 ####，依此类推（响应示例再降一级）。
    for (const node of folderOutline(folderGroups(collection.requests))) {
      if (node.path === "") {
        for (const req of node.requests) {
          pushRequestMarkdown(out, req, rawById.get(req.id), collections, "##", "###");
        }
      } else if (node.requests.length === 0) {
        out.push(`${"#".repeat(node.depth + 1)} ${node.name}`, "");
      } else {
        const heading = "#".repeat(node.depth + 2);
        for (const req of node.requests) {
          pushRequestMarkdown(out, req, rawById.get(req.id), collections, heading, "#".repeat(node.depth + 3));
        }
      }
    }
  }
  return out.join("\n");
}
