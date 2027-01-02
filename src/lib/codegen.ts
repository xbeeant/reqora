import type { RequestDraft } from "../types";
import { substitute } from "./template.ts";

/** 支持的代码生成目标语言。 */
export type CodeLanguage =
  | "curl" | "fetch" | "python" | "go"
  | "axios" | "node" | "php" | "ruby" | "csharp" | "java"
  | "curl-unix" | "curl-windows" | "ts-fetch" | "js-jquery" | "js-xhr"
  | "python-httpx" | "go-resty" | "java-httpclient" | "kotlin-okhttp"
  | "swift-urlsession" | "rust-reqwest" | "php-guzzle";

export const CODE_LANGUAGES: { id: CodeLanguage; label: string }[] = [
  { id: "curl", label: "cURL" },
  { id: "curl-unix", label: "cURL (Unix)" },
  { id: "curl-windows", label: "cURL (Windows)" },
  { id: "fetch", label: "JavaScript fetch" },
  { id: "ts-fetch", label: "TypeScript fetch" },
  { id: "axios", label: "JavaScript axios" },
  { id: "js-jquery", label: "JavaScript jQuery" },
  { id: "js-xhr", label: "JavaScript XMLHttpRequest" },
  { id: "node", label: "Node.js https" },
  { id: "python", label: "Python requests" },
  { id: "python-httpx", label: "Python httpx" },
  { id: "go", label: "Go net/http" },
  { id: "go-resty", label: "Go Resty" },
  { id: "php", label: "PHP cURL" },
  { id: "php-guzzle", label: "PHP Guzzle" },
  { id: "ruby", label: "Ruby Net::HTTP" },
  { id: "csharp", label: "C# HttpClient" },
  { id: "java", label: "Java OkHttp" },
  { id: "java-httpclient", label: "Java HttpClient" },
  { id: "kotlin-okhttp", label: "Kotlin OkHttp" },
  { id: "swift-urlsession", label: "Swift URLSession" },
  { id: "rust-reqwest", label: "Rust reqwest" },
];

export function shellQuote(value: string): string {
  return `'${value.replace(/'/g, "'\\''")}'`;
}

/** JSON.stringify 的输出既是合法 JS 字面量，也几乎总是合法 Python 字面量。 */
function pyQuote(value: string): string {
  return JSON.stringify(value);
}

/** Go raw string（body 用）：内容里出现反引号时拆串转义。 */
function goRaw(value: string): string {
  return `\`${value.replace(/`/g, "` + \"`\" + `")}\``;
}

/** Go 普通字符串（JSON.stringify 的双引号形式就是合法 Go 字面量）。 */
const goQuote = JSON.stringify;

function jsQuote(value: string): string {
  return `'${value.replace(/\\/g, "\\\\").replace(/'/g, "\\'").replace(/\n/g, "\\n")}'`;
}

/** PHP / Java / C# string literal: JSON.stringify is a valid double-quoted form. */
const phpQuote = JSON.stringify;
const javaQuote = JSON.stringify;
const csQuote = JSON.stringify;

function swiftQuote(value: string): string {
  return JSON.stringify(value).replace(/\\u2028/g, "\\u{2028}").replace(/\\u2029/g, "\\u{2029}");
}

function cmdQuote(value: string): string {
  return `"${value.replace(/"/g, '\\\"').replace(/%/g, "%%")}"`;
}

/** Ruby double-quoted string: escape backslash, quote and interpolation marker. */
function rbQuote(value: string): string {
  return `"${value.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/#/g, "\\#").replace(/\n/g, "\\n")}"`;
}

export interface EffectiveRequest {
  method: string;
  url: string;
  headers: [string, string][];
  /** 已序列化好的请求体文本；null 表示无请求体。 */
  body: string | null;
  /** 请求体说明（用于不支持形态的注释）。 */
  bodyNote: string | null;
}

/** 把 draft 归一成「方法 + URL + 头列表 + 体文本」，query 行拼回 URL。 */
export function effectiveRequest(
  request: RequestDraft,
  variables: Record<string, string>,
  resolvedUrl?: string,
): EffectiveRequest {
  const sub = (value: string) => substitute(value, variables);
  const method = request.method.toUpperCase();

  // URL：环境变量替换后拼上启用的 query 行（与 Rust 发送行为一致）。
  let url = resolvedUrl || sub(request.url);
  const queryPairs = request.query
    .filter((item) => item.enabled && item.key.trim() !== "")
    .map((item) => [sub(item.key), sub(item.value)] as [string, string]);
  const search = new URLSearchParams();
  for (const [key, value] of queryPairs) search.append(key, value);
  const encoded = search.toString();
  if (encoded !== "") {
    url += (url.includes("?") ? "&" : "?") + encoded;
  }

  const headers: [string, string][] = [];
  const seen = new Set<string>();
  const pushHeader = (key: string, value: string) => {
    const lower = key.toLowerCase();
    // 用户显式头优先：已存在的同名头不再叠加默认值。
    if (seen.has(lower)) return;
    seen.add(lower);
    headers.push([key, value]);
  };
  for (const header of request.headers) {
    if (!header.enabled || header.key.trim() === "") continue;
    if (!seen.has(header.key.toLowerCase())) {
      seen.add(header.key.toLowerCase());
      headers.push([header.key, sub(header.value)]);
    }
  }

  if (request.auth.type === "bearer") {
    pushHeader("Authorization", `Bearer ${sub(request.auth.token)}`);
  } else if (request.auth.type === "basic") {
    const raw = `${sub(request.auth.username)}:${sub(request.auth.password)}`;
    // btoa 只收 Latin-1：先经 TextEncoder 走一遍 UTF-8 → 二进制串。
    const bytes = new TextEncoder().encode(raw);
    let binary = "";
    for (const byte of bytes) binary += String.fromCharCode(byte);
    const encodedAuth = btoa(binary);
    pushHeader("Authorization", `Basic ${encodedAuth}`);
  } else if (request.auth.type === "apiKey" && request.auth.location === "header") {
    pushHeader(request.auth.key, sub(request.auth.value));
  } else if (request.auth.type === "apiKey" && request.auth.location === "query") {
    if (request.auth.key.trim() !== "") {
      url += (url.includes("?") ? "&" : "?") + `${encodeURIComponent(request.auth.key)}=${encodeURIComponent(sub(request.auth.value))}`;
    }
  }

  let body: string | null = null;
  let bodyNote: string | null = null;
  const bodySpec = request.body;
  if (bodySpec.type === "json") {
    pushHeader("Content-Type", "application/json");
    body = sub(bodySpec.content);
  } else if (bodySpec.type === "raw") {
    pushHeader("Content-Type", bodySpec.contentType || "text/plain");
    body = sub(bodySpec.content);
  } else if (bodySpec.type === "formUrlEncoded") {
    pushHeader("Content-Type", "application/x-www-form-urlencoded");
    body = bodySpec.items
      .filter((item) => item.enabled && item.key.trim() !== "")
      .map((item) => `${encodeURIComponent(item.key)}=${encodeURIComponent(sub(item.value))}`)
      .join("&");
  } else if (bodySpec.type === "formData") {
    pushHeader("Content-Type", "multipart/form-data");
    const fields = bodySpec.items
      .filter((item) => item.enabled && item.key.trim() !== "" && !item.file)
      .map((item) => `${item.key}=${sub(item.value)}`);
    const files = bodySpec.items.filter((item) => item.enabled && item.file);
    body = fields.join("&") || null;
    if (files.length > 0) {
      bodyNote = `multipart 含文件字段（${files.map((f) => f.fileName || f.key).join("、")}），请用各语言的 multipart/form-data API 补充`;
    }
  } else if (bodySpec.type === "graphql") {
    pushHeader("Content-Type", "application/json");
    let graphqlVars: unknown = {};
    try {
      graphqlVars = bodySpec.variables.trim() === "" ? {} : JSON.parse(sub(bodySpec.variables));
    } catch {
      graphqlVars = {};
    }
    body = JSON.stringify({ query: sub(bodySpec.query), variables: graphqlVars });
  } else if (bodySpec.type === "binary") {
    bodyNote = `二进制文件体（${bodySpec.fileName || "未命名"}，${bodySpec.contentType || "application/octet-stream"}），请用各语言的文件上传 API 补充`;
  }

  const authNote = authFallbackNote(request.auth);
  if (authNote) bodyNote = [bodyNote, authNote].filter(Boolean).join("；");

  return { method, url, headers, body, bodyNote };
}

/**
 * 扩展鉴权变体的安全回退：代码生成产物绝不写入任何密钥，
 * 只输出占位符注释提示使用者自行注入令牌 / 证书。
 */
function authFallbackNote(auth: RequestDraft["auth"]): string {
  switch (auth.type) {
    case "oauth2":
      return "OAuth 2.0：请在 Authorization 头使用 ${REQORA_TOKEN} 变量，密钥已省略";
    case "awsSigV4":
      return `AWS SigV4：--aws-sigv4 "aws:amz:${auth.region}:${auth.service}"，密钥已省略`;
    case "mtls":
      return "mTLS：--cert <client.pem> --key <client.key>，证书与私钥已省略";
    case "digest":
      return "Digest：--digest --user <username>:<password>（用户名与密码已省略）";
    case "ntlm":
      return "NTLM：--ntlm --user <username>:<password>（域名、用户名与密码已省略）";
    default:
      return "";
  }
}

function comment(language: CodeLanguage, text: string): string {
  if (language === "python" || language === "python-httpx") return `# ${text}`;
  if (language === "php" || language === "php-guzzle") return `# ${text}`;
  if (language === "go") return `// ${text}`;
  return `// ${text}`;
}

/** 生成目标语言的请求代码。`resolvedUrl` 优先（发送后的最终 URL，含重定向）。 */
export function generateCode(
  request: RequestDraft,
  language: CodeLanguage,
  variables: Record<string, string> = {},
  resolvedUrl?: string,
): string {
  const request_ = effectiveRequest(request, variables, resolvedUrl);

  if (language === "curl") {
    const lines = [`curl -X ${request_.method} ${shellQuote(request_.url)}`];
    for (const [key, value] of request_.headers) {
      lines.push(`  -H ${shellQuote(`${key}: ${value}`)}`);
    }
    if (request_.body !== null) {
      lines.push(`  -d ${shellQuote(request_.body)}`);
    }
    if (request_.bodyNote) lines.push(`  # ${request_.bodyNote}`);
    return lines.join(" \\\n");
  }

  if (language === "fetch") {
    const lines: string[] = ["const response = await fetch(", `  ${jsQuote(request_.url)}`, "  {"];
    lines.push(`    method: ${jsQuote(request_.method)},`);
    if (request_.headers.length > 0) {
      lines.push("    headers: {");
      for (const [key, value] of request_.headers) {
        lines.push(`      ${jsQuote(key)}: ${jsQuote(value)},`);
      }
      lines.push("    },");
    }
    if (request_.body !== null) {
      lines.push(`    body: ${jsQuote(request_.body)},`);
    }
    lines.push("  }", ");", "", "const data = await response.text();", "console.log(data);");
    if (request_.bodyNote) lines.unshift(comment("fetch", request_.bodyNote));
    return lines.join("\n");
  }

  if (language === "python") {
    const lines: string[] = ["import requests", "", `resp = requests.${request_.method.toLowerCase()}(`];
    lines.push(`    ${pyQuote(request_.url)},`);
    if (request_.headers.length > 0) {
      lines.push("    headers={");
      for (const [key, value] of request_.headers) {
        lines.push(`        ${pyQuote(key)}: ${pyQuote(value)},`);
      }
      lines.push("    },");
    }
    if (request_.body !== null) {
      lines.push(`    data=${pyQuote(request_.body)},`);
    }
    lines.push(")", "print(resp.status_code)", "print(resp.text)");
    if (request_.bodyNote) lines.unshift(comment("python", request_.bodyNote));
    return lines.join("\n");
  }

  if (language === "axios") {
    const lines = [
      "const axios = require('axios');",
      "",
      "const response = await axios({",
      `  method: ${jsQuote(request_.method.toLowerCase())},`,
      `  url: ${jsQuote(request_.url)},`,
    ];
    if (request_.headers.length > 0) {
      lines.push("  headers: {");
      for (const [key, value] of request_.headers) lines.push(`    ${jsQuote(key)}: ${jsQuote(value)},`);
      lines.push("  },");
    }
    if (request_.body !== null) lines.push(`  data: ${jsQuote(request_.body)},`);
    lines.push("});", "", "console.log(response.status, response.data);");
    if (request_.bodyNote) lines.unshift(comment("axios", request_.bodyNote));
    return lines.join("\n");
  }

  if (language === "node") {
    const lines = [
      "const https = require('https');",
      "const http = require('http');",
      "",
      `const url = new URL(${jsQuote(request_.url)});`,
      "const client = url.protocol === 'https:' ? https : http;",
      "const req = client.request(url, {",
      `  method: ${jsQuote(request_.method)},`,
    ];
    if (request_.headers.length > 0) {
      lines.push("  headers: {");
      for (const [key, value] of request_.headers) lines.push(`    ${jsQuote(key)}: ${jsQuote(value)},`);
      lines.push("  },");
    }
    lines.push("}, (res) => {", "  let data = '';", "  res.on('data', (chunk) => data += chunk);", "  res.on('end', () => console.log(res.statusCode, data));", "});");
    if (request_.body !== null) lines.push(`req.write(${jsQuote(request_.body)});`);
    lines.push("req.on('error', console.error);", "req.end();");
    if (request_.bodyNote) lines.unshift(comment("node", request_.bodyNote));
    return lines.join("\n");
  }

  if (language === "php") {
    const lines = [
      "<?php",
      "$ch = curl_init();",
      `curl_setopt($ch, CURLOPT_URL, ${phpQuote(request_.url)});`,
      `curl_setopt($ch, CURLOPT_CUSTOMREQUEST, ${phpQuote(request_.method)});`,
      "curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);",
    ];
    if (request_.headers.length > 0) {
      const headers = request_.headers.map(([key, value]) => `${phpQuote(`${key}: ${value}`)}`).join(", ");
      lines.push(`curl_setopt($ch, CURLOPT_HTTPHEADER, [${headers}]);`);
    }
    if (request_.body !== null) lines.push(`curl_setopt($ch, CURLOPT_POSTFIELDS, ${phpQuote(request_.body)});`);
    lines.push("$response = curl_exec($ch);", "echo curl_getinfo($ch, CURLINFO_HTTP_CODE) . PHP_EOL . $response;", "curl_close($ch);");
    if (request_.bodyNote) lines.splice(1, 0, `// ${request_.bodyNote}`);
    return lines.join("\n");
  }

  if (language === "ruby") {
    const lines = ["require 'net/http'", "require 'uri'", "", `uri = URI(${rbQuote(request_.url)})`];
    const klass = { GET: "Get", POST: "Post", PUT: "Put", PATCH: "Patch", DELETE: "Delete", HEAD: "Head" }[request_.method.toUpperCase()] ?? "Get";
    lines.push(`req = Net::HTTP::${klass}.new(uri)`);
    for (const [key, value] of request_.headers) lines.push(`req[${rbQuote(key)}] = ${rbQuote(value)}`);
    if (request_.body !== null) lines.push(`req.body = ${rbQuote(request_.body)}`);
    lines.push("", "res = Net::HTTP.start(uri.hostname, uri.port, use_ssl: uri.scheme == 'https') { |http| http.request(req) }", "puts res.code, res.body");
    if (request_.bodyNote) lines.unshift(`# ${request_.bodyNote}`);
    return lines.join("\n");
  }

  if (language === "csharp") {
    const lines = [
      "using System;",
      "using System.Net.Http;",
      "using System.Text;",
      "",
      "var client = new HttpClient();",
      `var request = new HttpRequestMessage(new HttpMethod(${csQuote(request_.method)}), new Uri(${csQuote(request_.url)}));`,
    ];
    for (const [key, value] of request_.headers) lines.push(`request.Headers.TryAddWithoutValidation(${csQuote(key)}, ${csQuote(value)});`);
    if (request_.body !== null) lines.push(`request.Content = new StringContent(${csQuote(request_.body)}, Encoding.UTF8, "application/json");`);
    lines.push("", "var response = await client.SendAsync(request);", "Console.WriteLine((int)response.StatusCode);", "Console.WriteLine(await response.Content.ReadAsStringAsync());");
    if (request_.bodyNote) lines.unshift(`// ${request_.bodyNote}`);
    return lines.join("\n");
  }

  if (language === "java") {
    const lines = [
      'OkHttpClient client = new OkHttpClient();',
      "RequestBody body = " + (request_.body !== null
        ? `RequestBody.create(${javaQuote(request_.body)}, MediaType.parse("application/json"));`
        : "null;"),
      `Request request = new Request.Builder().url(${javaQuote(request_.url)}).method(${javaQuote(request_.method)}, body).build();`,
    ];
    for (const [key, value] of request_.headers) lines.push(`request = request.newBuilder().header(${javaQuote(key)}, ${javaQuote(value)}).build();`);
    lines.push("", "try (Response response = client.newCall(request).execute()) {", "  System.out.println(response.code());", "  System.out.println(response.body().string());", "}");
    if (request_.bodyNote) lines.unshift(`// ${request_.bodyNote}`);
    return lines.join("\n");
  }

  if (language === "curl-unix") {
    const out = [`curl --request ${request_.method}`];
    out.push(`  --url ${shellQuote(request_.url)}${request_.headers.length || request_.body !== null ? " \\" : ""}`);
    request_.headers.forEach(([k, v], i) => {
      const tail = i < request_.headers.length - 1 || request_.body !== null ? " \\" : "";
      out.push(`  --header ${shellQuote(`${k}: ${v}`)}${tail}`);
    });
    if (request_.body !== null) out.push(`  --data-raw ${shellQuote(request_.body)}`);
    if (request_.bodyNote) out.push(`# ${request_.bodyNote}`);
    return out.join("\n");
  }

  if (language === "curl-windows") {
    const out = [`curl -X ${request_.method} ^`, `  ${cmdQuote(request_.url)} ^`];
    request_.headers.forEach(([k, v], i) => {
      const tail = i < request_.headers.length - 1 || request_.body !== null ? " ^" : "";
      out.push(`  -H ${cmdQuote(`${k}: ${v}`)}${tail}`);
    });
    if (request_.body !== null) out.push(`  --data-raw ${cmdQuote(request_.body)}`);
    else {
      // remove trailing ^ from url line
      out[1] = out[1].replace(/ \^$/, "");
    }
    if (request_.bodyNote) out.push(`REM ${request_.bodyNote}`);
    return out.join("\r\n");
  }

  if (language === "ts-fetch") {
    const lines: string[] = ["interface ApiResponse {", "  [key: string]: unknown;", "}", "", `const response: Response = await fetch(`, `  ${jsQuote(request_.url)}`, "  {"];
    lines.push(`    method: ${jsQuote(request_.method)},`);
    if (request_.headers.length > 0) {
      lines.push("    headers: {");
      for (const [key, value] of request_.headers) lines.push(`      ${jsQuote(key)}: ${jsQuote(value)},`);
      lines.push("    },");
    }
    if (request_.body !== null) lines.push(`    body: ${jsQuote(request_.body)},`);
    lines.push("  },", ");", "const data: ApiResponse = await response.json();", "console.log(data);");
    if (request_.bodyNote) lines.unshift(comment("ts-fetch", request_.bodyNote));
    return lines.join("\n");
  }

  if (language === "js-jquery") {
    const lines = ["$.ajax({", `  url: ${jsQuote(request_.url)},`, `  method: ${jsQuote(request_.method)},`];
    if (request_.headers.length > 0) {
      lines.push("  headers: {");
      for (const [key, value] of request_.headers) lines.push(`    ${jsQuote(key)}: ${jsQuote(value)},`);
      lines.push("  },");
    }
    if (request_.body !== null) lines.push(`  data: ${jsQuote(request_.body)},`);
    lines.push("  processData: false,", "}).done(function (data, textStatus, jqXHR) {", "  console.log(jqXHR.status, data);", "});");
    if (request_.bodyNote) lines.unshift(comment("js-jquery", request_.bodyNote));
    return lines.join("\n");
  }

  if (language === "js-xhr") {
    const lines = ["const xhr = new XMLHttpRequest();", `xhr.open(${jsQuote(request_.method)}, ${jsQuote(request_.url)}, true);`];
    for (const [key, value] of request_.headers) lines.push(`xhr.setRequestHeader(${jsQuote(key)}, ${jsQuote(value)});`);
    lines.push("xhr.onload = function () { console.log(xhr.status, xhr.responseText); };");
    lines.push(`xhr.send(${request_.body !== null ? jsQuote(request_.body) : "null"});`);
    if (request_.bodyNote) lines.unshift(comment("js-xhr", request_.bodyNote));
    return lines.join("\n");
  }

  if (language === "python-httpx") {
    const lines = ["import httpx", "", "with httpx.Client() as client:", `    resp = client.request(`];
    lines.push(`        ${pyQuote(request_.method)},`, `        ${pyQuote(request_.url)},`);
    if (request_.headers.length > 0) {
      lines.push("        headers={");
      for (const [key, value] of request_.headers) lines.push(`            ${pyQuote(key)}: ${pyQuote(value)},`);
      lines.push("        },");
    }
    if (request_.body !== null) lines.push(`        content=${pyQuote(request_.body)},`);
    lines.push("    )", "print(resp.status_code)", "print(resp.text)");
    if (request_.bodyNote) lines.unshift(comment("python-httpx", request_.bodyNote));
    return lines.join("\n");
  }

  if (language === "go-resty") {
    const lines = [
      "package main", "", "import (", '\t"fmt"', '\t"github.com/go-resty/resty/v2"', ")", "",
      "func main() {", "\tclient := resty.New()", "\treq := client.R()",
    ];
    for (const [key, value] of request_.headers) lines.push(`\treq.SetHeader(${goQuote(key)}, ${goQuote(value)})`);
    if (request_.body !== null) lines.push(`\treq.SetBody(${goQuote(request_.body)})`);
    lines.push(`\tresp, err := req.Execute(${goQuote(request_.method)}, ${goQuote(request_.url)})`, "\tif err != nil {", "\t\tpanic(err)", "\t}", "\tfmt.Println(resp.Status(), resp.String())", "}");
    if (request_.bodyNote) lines.unshift(`// ${request_.bodyNote}`);
    return lines.join("\n");
  }

  if (language === "php-guzzle") {
    const lines = ["<?php", "require 'vendor/autoload.php';", "", "$client = new \\GuzzleHttp\\Client();"];
    lines.push(`$response = $client->request(${phpQuote(request_.method)}, ${phpQuote(request_.url)}, [`);
    if (request_.headers.length > 0) {
      lines.push("    'headers' => [");
      for (const [key, value] of request_.headers) lines.push(`        ${phpQuote(key)} => ${phpQuote(value)},`);
      lines.push("    ],");
    }
    if (request_.body !== null) lines.push(`    'body' => ${phpQuote(request_.body)},`);
    lines.push("]);", "echo $response->getStatusCode() . PHP_EOL . (string) $response->getBody();");
    if (request_.bodyNote) lines.splice(1, 0, `# ${request_.bodyNote}`);
    return lines.join("\n");
  }

  if (language === "java-httpclient") {
    const lines = [
      "import java.net.URI;",
      "import java.net.http.HttpClient;",
      "import java.net.http.HttpRequest;",
      "import java.net.http.HttpResponse;",
      "",
      "HttpClient client = HttpClient.newHttpClient();",
      `HttpRequest.BodyPublisher bodyPublisher = ${request_.body !== null ? `HttpRequest.BodyPublishers.ofString(${javaQuote(request_.body)})` : "HttpRequest.BodyPublishers.noBody()"};`,
      `var builder = HttpRequest.newBuilder().uri(URI.create(${javaQuote(request_.url)})).method(${javaQuote(request_.method)}, bodyPublisher);`,
    ];
    for (const [key, value] of request_.headers) lines.push(`builder.header(${javaQuote(key)}, ${javaQuote(value)});`);
    lines.push("", "HttpResponse<String> response = client.send(builder.build(), HttpResponse.BodyHandlers.ofString());", "System.out.println(response.statusCode());", "System.out.println(response.body());");
    if (request_.bodyNote) lines.unshift(`// ${request_.bodyNote}`);
    return lines.join("\n");
  }

  if (language === "kotlin-okhttp") {
    const ktQuote = (v: string) => JSON.stringify(v).replace(/\$/g, "\\$");
    const lines = [
      "import okhttp3.MediaType.Companion.toMediaType",
      "import okhttp3.OkHttpClient",
      "import okhttp3.Request",
      "import okhttp3.RequestBody.Companion.toRequestBody",
      "",
      "val client = OkHttpClient()",
      `val body = ${request_.body !== null ? `${ktQuote(request_.body)}.toRequestBody("application/json".toMediaType())` : "null"}`,
      `val request = Request.Builder().url(${ktQuote(request_.url)}).method(${ktQuote(request_.method)}, body).apply {`,
    ];
    for (const [key, value] of request_.headers) lines.push(`    addHeader(${ktQuote(key)}, ${ktQuote(value)})`);
    lines.push("}.build()", "", "client.newCall(request).execute().use { response ->", "    println(response.code)", "    println(response.body?.string())", "}");
    if (request_.bodyNote) lines.unshift(`// ${request_.bodyNote}`);
    return lines.join("\n");
  }

  if (language === "swift-urlsession") {
    const lines = ["import Foundation", "", `let url = URL(string: ${swiftQuote(request_.url)})!`, "var request = URLRequest(url: url)", `request.httpMethod = ${swiftQuote(request_.method)}`];
    for (const [key, value] of request_.headers) lines.push(`request.setValue(${swiftQuote(value)}, forHTTPHeaderField: ${swiftQuote(key)})`);
    if (request_.body !== null) lines.push(`request.httpBody = ${swiftQuote(request_.body)}.data(using: .utf8)`);
    lines.push("", "let task = URLSession.shared.dataTask(with: request) { data, response, error in", "    if let data = data, let text = String(data: data, encoding: .utf8) {", "        print(text)", "    }", "}", "task.resume()");
    if (request_.bodyNote) lines.unshift(`// ${request_.bodyNote}`);
    return lines.join("\n");
  }

  if (language === "rust-reqwest") {
    const methodIdent = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"].includes(request_.method)
      ? `reqwest::Method::${request_.method}` : `reqwest::Method::from_bytes(b${javaQuote(request_.method)}.as_bytes()).unwrap()`;
    const lines = [
      "use reqwest::header::{HeaderMap, HeaderName, HeaderValue};",
      "",
      "#[tokio::main]",
      "async fn main() -> Result<(), reqwest::Error> {",
      "    let client = reqwest::Client::new();",
      "    let mut headers = HeaderMap::new();",
    ];
    for (const [key, value] of request_.headers) lines.push(`    headers.insert(HeaderName::from_bytes(b${javaQuote(key)}.as_bytes()).unwrap(), HeaderValue::from_str(${javaQuote(value)}).unwrap());`);
    lines.push(`    let mut builder = client.request(${methodIdent}, ${javaQuote(request_.url)}).headers(headers);`);
    if (request_.body !== null) lines.push(`    builder = builder.body(${javaQuote(request_.body)}.to_string());`);
    lines.push("    let response = builder.send().await?;", "    println!(\"{}\", response.status());", "    println!(\"{}\", response.text().await?);", "    Ok(())", "}");
    if (request_.bodyNote) lines.unshift(`// ${request_.bodyNote}`);
    return lines.join("\n");
  }

  // Go net/http
  const lines: string[] = [
    "package main",
    "",
    "import (",
    '\t"fmt"',
    '\t"io"',
    '\t"net/http"',
    ...(request_.body !== null ? ['\t"strings"'] : []),
    ")",
    "",
    "func main() {",
  ];
  if (request_.body !== null) {
    lines.push(`\tbody := strings.NewReader(${goRaw(request_.body)})`);
    lines.push(`\treq, err := http.NewRequest(${goQuote(request_.method)}, ${goQuote(request_.url)}, body)`);
  } else {
    lines.push(`\treq, err := http.NewRequest(${goQuote(request_.method)}, ${goQuote(request_.url)}, nil)`);
  }
  lines.push("\tif err != nil {", "\t\tpanic(err)", "\t}");
  for (const [key, value] of request_.headers) {
    lines.push(`\treq.Header.Set(${goQuote(key)}, ${goQuote(value)})`);
  }
  lines.push(
    "\tresp, err := http.DefaultClient.Do(req)",
    "\tif err != nil {",
    "\t\tpanic(err)",
    "\t}",
    "\tdefer resp.Body.Close()",
    "\tdata, _ := io.ReadAll(resp.Body)",
    "\tfmt.Println(resp.Status, string(data))",
    "}",
  );
  if (request_.bodyNote) lines.unshift(comment("go", request_.bodyNote));
  return lines.join("\n");
}
