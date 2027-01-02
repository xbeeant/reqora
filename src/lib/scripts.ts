import type {
  AssertionResult,
  AssertionSpec,
  RequestDraft,
  ResponseData,
} from "../types";

/** structuredClone is missing on older WKWebView builds; keep a JSON fallback. */
function clone<T>(value: T): T {
  if (typeof structuredClone === "function") return structuredClone(value);
  return JSON.parse(JSON.stringify(value)) as T;
}

/**
 * Script execution for the desktop client.
 *
 * Why a Blob Worker instead of eval/new Function:
 *  - CSP keeps `script-src 'self'` (only `worker-src blob:` is added), so the
 *    WebView never gains `unsafe-eval`.
 *  - The user's code is spliced into the Worker source as a normal function
 *    body, so it is parsed statically — no dynamic evaluation at all.
 *  - A Worker has no `window`, no DOM and no `__TAURI_INTERNALS__`, and runs on
 *    its own thread, so `while(true){}` can be killed with terminate() instead
 *    of freezing the whole window.
 *
 * Scripts are trusted project code written by the user (same trust model as a
 * shell alias), not a sandbox for untrusted third-party input.
 */

export interface ScriptRunOptions {
  code: string;
  phase: "pre" | "post";
  request: RequestDraft;
  variables: Record<string, string>;
  response?: ResponseData | null;
  /** Post scripts of an SSE stream can read the already-merged text here. */
  sse?: { mergedText: string; reasoningText: string; frames: number } | null;
  timeoutMs?: number;
}

export interface ScriptRunResult {
  request: RequestDraft;
  variables: Record<string, string>;
  logs: string[];
  tests: { name: string; ok: boolean; message: string }[];
  mutations: string[];
  error: string | null;
  durationMs: number;
}

interface WorkerResult {
  request: RequestDraft;
  variables: Record<string, string>;
  logs: string[];
  tests: { name: string; ok: boolean; message: string }[];
  mutations: string[];
  error: string | null;
}

/**
 * Helper definitions live INSIDE the Worker. No `${}` anywhere below.
 * Exported so the CLI can execute the exact same helper source in a Node vm.
 */
export const WORKER_HELPERS_SOURCE = [
  "\"use strict\";",
  "let request = null, variables = {}, response = null;",
  "let __logs = [], __tests = [], __mutations = [], __pending = [];",
  "",
  "function __str(value) {",
  "  if (value === undefined) return 'undefined';",
  "  if (value === null) return 'null';",
  "  try { return (typeof value === 'string' || value instanceof String) ? String(value) : JSON.stringify(value); }",
  "  catch (e) { return String(value); }",
  "}",
  "// Disabled rows are never sent, so reads must not see them either.",
  "function __row(list, key, includeDisabled) {",
  "  return (list || []).find(function (r) {",
  "    return r && (includeDisabled || r.enabled !== false) && String(r.key).toLowerCase() === String(key).toLowerCase();",
  "  });",
  "}",
  "function __setRow(list, key, value) {",
  "  var found = __row(list, key);",
  "  if (found) { found.value = String(value); found.enabled = true; }",
  "  else list.push({ id: 'script-' + Math.random().toString(36).slice(2), key: String(key), value: String(value), enabled: true });",
  "}",
  "function __requireRequest() { if (!request) throw new Error('该阶段没有可用的请求对象'); }",
  "function __setOwn(object, key, value) { Object.defineProperty(object, String(key), { value: value, enumerable: true, configurable: true, writable: true }); }",
  "",
  "function getVar(name) { return Object.prototype.hasOwnProperty.call(variables, String(name)) ? variables[String(name)] : undefined; }",
  "function setVar(name, value) { __setOwn(variables, name, String(value)); __mutations.push('var:' + name); return getVar(name); }",
  "function unsetVar(name) { delete variables[String(name)]; __mutations.push('var:' + name); }",
  "function getHeader(name) { __requireRequest(); var r = __row(request.headers, name); return r ? r.value : null; }",
  "function setHeader(name, value) { __requireRequest(); request.headers = request.headers || []; __setRow(request.headers, name, value); __mutations.push('header:' + name); }",
  "function unsetHeader(name) { __requireRequest(); request.headers = (request.headers || []).filter(function (r) { return String(r.key).toLowerCase() !== String(name).toLowerCase(); }); __mutations.push('header:' + name); }",
  "function getQuery(name) { __requireRequest(); var r = __row(request.query, name); return r ? r.value : null; }",
  "function setQuery(name, value) { __requireRequest(); request.query = request.query || []; __setRow(request.query, name, value); __mutations.push('query:' + name); }",
  "function unsetQuery(name) { __requireRequest(); request.query = (request.query || []).filter(function (r) { return String(r.key).toLowerCase() !== String(name).toLowerCase(); }); __mutations.push('query:' + name); }",
  "function setUrl(url) { __requireRequest(); request.url = String(url); __mutations.push('url'); }",
  "function setBody(value) {",
  "  __requireRequest();",
  "  if (typeof value === 'string') {",
  "    var trimmed = value.trim();",
  "    request.body = /^[{[]/.test(trimmed) ? { type: 'json', content: value } : { type: 'raw', content: value, contentType: 'text/plain' };",
  "  } else { request.body = { type: 'json', content: JSON.stringify(value, null, 2) }; }",
  "  __mutations.push('body');",
  "}",
  "function log() { __logs.push(Array.prototype.map.call(arguments, __str).join(' ')); }",
  "function assert(condition, message) { if (!condition) throw new Error(message || '断言失败'); }",
  "function test(name, fn) {",
  "  var pending = (async function () {",
  "    try { await fn(); __tests.push({ name: String(name), ok: true, message: '' }); }",
  "    catch (e) { __tests.push({ name: String(name), ok: false, message: String((e && e.message) || e) }); }",
  "  })();",
  "  __pending.push(pending);",
  "  return pending;",
  "}",
  "function uuid() {",
  "  if (self.crypto && self.crypto.randomUUID) return self.crypto.randomUUID();",
  "  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, function (c) {",
  "    var r = Math.random() * 16 | 0, v = c === 'x' ? r : (r & 0x3 | 0x8); return v.toString(16);",
  "  });",
  "}",
  "function now() { return Date.now(); }",
  "function timestamp() { return new Date().toISOString(); }",
  "function randomHex(length) {",
  "  var n = Math.max(1, Math.min(256, Number(length) || 16));",
  "  var bytes = new Uint8Array(n);",
  "  if (self.crypto && self.crypto.getRandomValues) self.crypto.getRandomValues(bytes);",
  "  else for (var i = 0; i < n; i++) bytes[i] = Math.floor(Math.random() * 256);",
  "  return Array.prototype.map.call(bytes, function (b) { return b.toString(16).padStart(2, '0'); }).join('');",
  "}",
  "function base64(text) { return btoa(unescape(encodeURIComponent(String(text)))); }",
  "function base64url(text) { return base64(text).replace(/\\+/g, '-').replace(/\\//g, '_').replace(/=+$/, ''); }",
  "async function sha256(text) {",
  "  var data = new TextEncoder().encode(String(text));",
  "  var digest = await self.crypto.subtle.digest('SHA-256', data);",
  "  return Array.prototype.map.call(new Uint8Array(digest), function (b) { return b.toString(16).padStart(2, '0'); }).join('');",
  "}",
  "async function hmac(algorithm, key, text) {",
  "  var name = /^(sha-?1|sha-?256|sha-?384|sha-?512)$/i.test(String(algorithm))",
  "    ? 'SHA-' + String(algorithm).replace(/\\D/g, '') : 'SHA-256';",
  "  var cryptoKey = await self.crypto.subtle.importKey('raw', new TextEncoder().encode(String(key)), { name: 'HMAC', hash: name }, false, ['sign']);",
  "  var signature = await self.crypto.subtle.sign('HMAC', cryptoKey, new TextEncoder().encode(String(text)));",
  "  return Array.prototype.map.call(new Uint8Array(signature), function (b) { return b.toString(16).padStart(2, '0'); }).join('');",
  "}",
  "function header(name) { var key = String(name).toLowerCase(); return response && response.headers && Object.prototype.hasOwnProperty.call(response.headers, key) ? response.headers[key] : null; }",
  "function json(path) {",
  "  var value = response ? response.body : undefined;",
  "  if (typeof value === 'string') { try { value = JSON.parse(value); } catch (e) { /* keep text */ } }",
  "  if (!path || path === '$') return value;",
  "  var parts = String(path).replace(/^\\$\\.?/, '').replace(/\\[(\\d+)\\]/g, '.\\$1').split('.').filter(Boolean);",
  "  for (var i = 0; i < parts.length; i++) {",
  "    if (value === null || value === undefined) return undefined;",
  "    if (Object.getOwnPropertyDescriptor(Object(value), parts[i]) === undefined) return undefined;",
  "    value = value[parts[i]];",
  "  }",
  "  return value;",
  "}",
  "",
  "// ---- Built-in pure-function modules: hashes (MD5 / SHA-1 / SHA-256 + HMAC) ----",
  "function __utf8Bytes(str) {",
  "  var s = String(str), out = [];",
  "  for (var i = 0; i < s.length; i++) {",
  "    var c = s.charCodeAt(i);",
  "    if (c < 128) out.push(c);",
  "    else if (c < 2048) { out.push(192 | (c >> 6), 128 | (c & 63)); }",
  "    else if (c >= 0xD800 && c <= 0xDBFF && i + 1 < s.length) {",
  "      var c2 = s.charCodeAt(++i);",
  "      var cp = 0x10000 + ((c & 0x3FF) << 10) + (c2 & 0x3FF);",
  "      out.push(240 | (cp >> 18), 128 | ((cp >> 12) & 63), 128 | ((cp >> 6) & 63), 128 | (cp & 63));",
  "    } else out.push(224 | (c >> 12), 128 | ((c >> 6) & 63), 128 | (c & 63));",
  "  }",
  "  return out;",
  "}",
  "function __toHex(bytes) { return Array.prototype.map.call(bytes, function (b) { return (b & 255).toString(16).padStart(2, '0'); }).join(''); }",
  "function __rotl(x, n) { return (x << n) | (x >>> (32 - n)); }",
  "function __md5Words(bytes) {",
  "  var msg = bytes.slice(), bitLen = bytes.length * 8;",
  "  msg.push(0x80);",
  "  while (msg.length % 64 !== 56) msg.push(0);",
  "  for (var i = 0; i < 8; i++) msg.push(i < 4 ? ((bitLen >>> (8 * i)) & 255) : 0);",
  "  var s = [7,12,17,22,7,12,17,22,7,12,17,22,7,12,17,22,5,9,14,20,5,9,14,20,5,9,14,20,5,9,14,20,4,11,16,23,4,11,16,23,4,11,16,23,4,11,16,23,6,10,15,21,6,10,15,21,6,10,15,21,6,10,15,21];",
  "  var K = [], a0 = 0x67452301, b0 = 0xefcdab89, c0 = 0x98badcfe, d0 = 0x10325476;",
  "  for (var k = 0; k < 64; k++) K.push(Math.floor(Math.abs(Math.sin(k + 1)) * 4294967296));",
  "  for (var off = 0; off < msg.length; off += 64) {",
  "    var M = [];",
  "    for (var j = 0; j < 16; j++) M.push(msg[off + j*4] | (msg[off + j*4 + 1] << 8) | (msg[off + j*4 + 2] << 16) | (msg[off + j*4 + 3] << 24));",
  "    var A = a0, B = b0, C = c0, D = d0;",
  "    for (var r = 0; r < 64; r++) {",
  "      var F, g;",
  "      if (r < 16) { F = (B & C) | (~B & D); g = r; }",
  "      else if (r < 32) { F = (D & B) | (~D & C); g = (5*r + 1) % 16; }",
  "      else if (r < 48) { F = B ^ C ^ D; g = (3*r + 5) % 16; }",
  "      else { F = C ^ (B | ~D); g = (7*r) % 16; }",
  "      var tmp = D; D = C; C = B;",
  "      B = (B + __rotl((A + F + K[r] + M[g]) | 0, s[r])) | 0;",
  "      A = tmp;",
  "    }",
  "    a0 = (a0 + A) | 0; b0 = (b0 + B) | 0; c0 = (c0 + C) | 0; d0 = (d0 + D) | 0;",
  "  }",
  "  var out = [];",
  "  [a0, b0, c0, d0].forEach(function (w) { for (var q = 0; q < 4; q++) out.push((w >>> (8*q)) & 255); });",
  "  return out;",
  "}",
  "function __sha1Words(bytes) {",
  "  var msg = bytes.slice(), bitLen = bytes.length * 8;",
  "  msg.push(0x80); while (msg.length % 64 !== 56) msg.push(0);",
  "  msg.push(0, 0, 0, 0); msg.push((bitLen >>> 24) & 255, (bitLen >>> 16) & 255, (bitLen >>> 8) & 255, bitLen & 255);",
  "  var h0 = 0x67452301, h1 = 0xEFCDAB89, h2 = 0x98BADCFE, h3 = 0x10325476, h4 = 0xC3D2E1F0;",
  "  for (var off = 0; off < msg.length; off += 64) {",
  "    var w = [];",
  "    for (var t = 0; t < 16; t++) w.push((msg[off+t*4] << 24) | (msg[off+t*4+1] << 16) | (msg[off+t*4+2] << 8) | msg[off+t*4+3]);",
  "    for (var t2 = 16; t2 < 80; t2++) w.push(__rotl(w[t2-3] ^ w[t2-8] ^ w[t2-14] ^ w[t2-16], 1));",
  "    var a = h0, b = h1, c = h2, d = h3, e = h4;",
  "    for (var r = 0; r < 80; r++) {",
  "      var f, k;",
  "      if (r < 20) { f = (b & c) | (~b & d); k = 0x5A827999; }",
  "      else if (r < 40) { f = b ^ c ^ d; k = 0x6ED9EBA1; }",
  "      else if (r < 60) { f = (b & c) | (b & d) | (c & d); k = 0x8F1BBCDC; }",
  "      else { f = b ^ c ^ d; k = 0xCA62C1D6; }",
  "      var tmp = (__rotl(a, 5) + f + e + k + w[r]) | 0;",
  "      e = d; d = c; c = __rotl(b, 30); b = a; a = tmp;",
  "    }",
  "    h0 = (h0 + a) | 0; h1 = (h1 + b) | 0; h2 = (h2 + c) | 0; h3 = (h3 + d) | 0; h4 = (h4 + e) | 0;",
  "  }",
  "  var out = [];",
  "  [h0, h1, h2, h3, h4].forEach(function (x) { out.push((x >>> 24) & 255, (x >>> 16) & 255, (x >>> 8) & 255, x & 255); });",
  "  return out;",
  "}",
  "function __sha256Words(bytes) {",
  "  var K = [0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2];",
  "  var H = [0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19];",
  "  var msg = bytes.slice(), bitLen = bytes.length * 8;",
  "  msg.push(0x80); while (msg.length % 64 !== 56) msg.push(0);",
  "  var hi = Math.floor(bitLen / 4294967296), lo = bitLen >>> 0;",
  "  msg.push((hi >>> 24) & 255, (hi >>> 16) & 255, (hi >>> 8) & 255, hi & 255, (lo >>> 24) & 255, (lo >>> 16) & 255, (lo >>> 8) & 255, lo & 255);",
  "  function rotr(x, n) { return (x >>> n) | (x << (32 - n)); }",
  "  for (var off = 0; off < msg.length; off += 64) {",
  "    var w = [];",
  "    for (var t = 0; t < 16; t++) w.push((msg[off+t*4] << 24) | (msg[off+t*4+1] << 16) | (msg[off+t*4+2] << 8) | msg[off+t*4+3]);",
  "    for (var t2 = 16; t2 < 64; t2++) {",
  "      var s0 = rotr(w[t2-15], 7) ^ rotr(w[t2-15], 18) ^ (w[t2-15] >>> 3);",
  "      var s1 = rotr(w[t2-2], 17) ^ rotr(w[t2-2], 19) ^ (w[t2-2] >>> 10);",
  "      w.push((w[t2-16] + s0 + w[t2-7] + s1) | 0);",
  "    }",
  "    var a = H[0], b = H[1], c = H[2], d = H[3], e = H[4], f = H[5], g = H[6], h = H[7];",
  "    for (var r = 0; r < 64; r++) {",
  "      var S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);",
  "      var ch = (e & f) ^ (~e & g);",
  "      var t1 = (h + S1 + ch + K[r] + w[r]) | 0;",
  "      var S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);",
  "      var maj = (a & b) ^ (a & c) ^ (b & c);",
  "      var t2v = (S0 + maj) | 0;",
  "      h = g; g = f; f = e; e = (d + t1) | 0; d = c; c = b; b = a; a = (t1 + t2v) | 0;",
  "    }",
  "    H[0] = (H[0] + a) | 0; H[1] = (H[1] + b) | 0; H[2] = (H[2] + c) | 0; H[3] = (H[3] + d) | 0;",
  "    H[4] = (H[4] + e) | 0; H[5] = (H[5] + f) | 0; H[6] = (H[6] + g) | 0; H[7] = (H[7] + h) | 0;",
  "  }",
  "  var out = [];",
  "  H.forEach(function (x) { out.push((x >>> 24) & 255, (x >>> 16) & 255, (x >>> 8) & 255, x & 255); });",
  "  return out;",
  "}",
  "function __hashBytes(alg, bytes) {",
  "  var a = String(alg).toLowerCase().replace(/-/g, '');",
  "  if (a === 'md5') return __md5Words(bytes);",
  "  if (a === 'sha1') return __sha1Words(bytes);",
  "  if (a === 'sha256') return __sha256Words(bytes);",
  "  throw new Error('不支持的哈希算法：' + alg + '（内置支持 md5 / sha1 / sha256）');",
  "}",
  "function __hmacBytes(alg, keyBytes, msgBytes) {",
  "  var block = 64, key = keyBytes.slice();",
  "  if (key.length > block) key = __hashBytes(alg, key);",
  "  while (key.length < block) key.push(0);",
  "  var ipad = [], opad = [];",
  "  for (var i = 0; i < block; i++) { ipad.push(key[i] ^ 0x36); opad.push(key[i] ^ 0x5c); }",
  "  return __hashBytes(alg, opad.concat(__hashBytes(alg, ipad.concat(msgBytes))));",
  "}",
  "function __bytesToHexBytes(bytes) { return __toHex(bytes); }",
  "function __b64FromBytes(bytes) {",
  "  var bin = Array.prototype.map.call(bytes, function (b) { return String.fromCharCode(b); }).join('');",
  "  return btoa(bin);",
  "}",
  "function __wrapDigest(bytes) {",
  "  return {",
  "    toString: function (enc) {",
  "      if (String(enc || 'hex').toLowerCase() === 'base64') return __b64FromBytes(bytes);",
  "      return __bytesToHexBytes(bytes);",
  "    },",
  "    toHex: function () { return __bytesToHexBytes(bytes); },",
  "  };",
  "}",
  "",
  "// ---- Built-in pure-function modules: lodash subset ----",
  "function __isObj(v) { return v !== null && typeof v === 'object' && !Array.isArray(v); }",
  "function __deepClone(v) {",
  "  if (v === null || typeof v !== 'object') return v;",
  "  if (Array.isArray(v)) return v.map(__deepClone);",
  "  var out = {};",
  "  Object.keys(v).forEach(function (k) { __setOwn(out, k, __deepClone(v[k])); });",
  "  return out;",
  "}",
  "function __deepEqual(a, b) {",
  "  if (a === b) return true;",
  "  if (typeof a !== typeof b || a === null || b === null || typeof a !== 'object') return false;",
  "  var ka = Object.keys(a), kb = Object.keys(b);",
  "  if (ka.length !== kb.length) return false;",
  "  for (var i = 0; i < ka.length; i++) {",
  "    var k = ka[i];",
  "    if (!Object.prototype.hasOwnProperty.call(b, k) || !__deepEqual(a[k], b[k])) return false;",
  "  }",
  "  return true;",
  "}",
  "function __deepMerge(target, source) {",
  "  var out = __isObj(target) ? __deepClone(target) : {};",
  "  if (!__isObj(source)) return out;",
  "  Object.keys(source).forEach(function (k) {",
  "    if (k === '__proto__' || k === 'constructor' || k === 'prototype') return;",
  "    var val = source[k];",
  "    if (__isObj(val) && __isObj(out[k])) __setOwn(out, k, __deepMerge(out[k], val));",
  "    else __setOwn(out, k, __deepClone(val));",
  "  });",
  "  return out;",
  "}",
  "function __toPath(path) {",
  "  if (Array.isArray(path)) return path.map(String);",
  "  return String(path).replace(/\\[(\\d+)\\]/g, '.\\$1').split('.').filter(function (s) { return s.length > 0; });",
  "}",
  "function __lodashGet(obj, path, defaultValue) {",
  "  var parts = __toPath(path), cur = obj;",
  "  for (var i = 0; i < parts.length; i++) {",
  "    if (cur === null || cur === undefined || !Object.prototype.hasOwnProperty.call(Object(cur), parts[i])) return defaultValue;",
  "    cur = cur[parts[i]];",
  "  }",
  "  return cur === undefined ? defaultValue : cur;",
  "}",
  "function __lodashSet(obj, path, value) {",
  "  if (!obj || typeof obj !== 'object') return obj;",
  "  var parts = __toPath(path), cur = obj;",
  "  for (var i = 0; i < parts.length - 1; i++) {",
  "    var p = parts[i];",
  "    if (p === '__proto__' || p === 'constructor' || p === 'prototype') return obj;",
  "    if (cur[p] === null || typeof cur[p] !== 'object') {",
  "      var nextKey = parts[i + 1];",
  "      __setOwn(cur, p, /^\\d+$/.test(nextKey) ? [] : {});",
  "    }",
  "    cur = cur[p];",
  "  }",
  "  __setOwn(cur, parts[parts.length - 1], value);",
  "  return obj;",
  "}",
  "function __iteratee(fn) {",
  "  if (typeof fn === 'function') return fn;",
  "  if (fn && typeof fn === 'object') return function (item) { return Object.keys(fn).every(function (k) { return __deepEqual(item == null ? undefined : item[k], fn[k]); }); };",
  "  if (typeof fn === 'string') return function (item) { return __lodashGet(item, fn); };",
  "  return function (v) { return v; };",
  "}",
  "var _ = {",
  "  get: __lodashGet,",
  "  set: __lodashSet,",
  "  has: function (obj, path) { var parts = __toPath(path), cur = obj; for (var i = 0; i < parts.length; i++) { if (cur == null || !Object.prototype.hasOwnProperty.call(Object(cur), parts[i])) return false; cur = cur[parts[i]]; } return true; },",
  "  unset: function (obj, path) { var parts = __toPath(path), cur = obj; for (var i = 0; i < parts.length - 1; i++) { if (cur == null) return false; cur = cur[parts[i]]; } if (cur != null) delete cur[parts[parts.length - 1]]; return true; },",
  "  pick: function (obj, keys) { var out = {}; (Array.isArray(keys) ? keys : Array.prototype.slice.call(arguments, 1)).forEach(function (k) { var v = __lodashGet(obj, k); if (v !== undefined) __lodashSet(out, k, v); }); return out; },",
  "  omit: function (obj, keys) { var drop = Array.isArray(keys) ? keys : Array.prototype.slice.call(arguments, 1); var out = {}; if (obj) Object.keys(obj).forEach(function (k) { if (drop.indexOf(k) < 0) __setOwn(out, k, obj[k]); }); return out; },",
  "  groupBy: function (arr, fn) { var out = {}, f = __iteratee(fn); (arr || []).forEach(function (v, i) { var k = String(f(v, i)); if (!Object.prototype.hasOwnProperty.call(out, k)) __setOwn(out, k, []); out[k].push(v); }); return out; },",
  "  keyBy: function (arr, fn) { var out = {}, f = __iteratee(fn); (arr || []).forEach(function (v, i) { __setOwn(out, String(f(v, i)), v); }); return out; },",
  "  sortBy: function (arr, fn) { var f = __iteratee(fn); return (arr || []).slice().sort(function (a, b) { var va = f(a), vb = f(b); return va < vb ? -1 : va > vb ? 1 : 0; }); },",
  "  orderBy: function (arr, fn, order) { var f = __iteratee(fn), desc = String(order).toLowerCase() === 'desc'; return (arr || []).slice().sort(function (a, b) { var va = f(a), vb = f(b); return (va < vb ? -1 : va > vb ? 1 : 0) * (desc ? -1 : 1); }); },",
  "  uniq: function (arr) { var out = []; (arr || []).forEach(function (v) { if (out.indexOf(v) < 0) out.push(v); }); return out; },",
  "  uniqBy: function (arr, fn) { var f = __iteratee(fn), seen = [], out = []; (arr || []).forEach(function (v, i) { var k = f(v, i); if (seen.indexOf(k) < 0) { seen.push(k); out.push(v); } }); return out; },",
  "  chunk: function (arr, size) { var n = Math.max(1, Number(size) || 1), out = []; for (var i = 0; i < (arr || []).length; i += n) out.push(arr.slice(i, i + n)); return out; },",
  "  flatten: function (arr) { return (arr || []).reduce(function (a, b) { return a.concat(b); }, []); },",
  "  compact: function (arr) { return (arr || []).filter(Boolean); },",
  "  difference: function (arr, other) { var o = other || []; return (arr || []).filter(function (v) { return o.indexOf(v) < 0; }); },",
  "  intersection: function (arr, other) { var o = other || []; return _.uniq((arr || []).filter(function (v) { return o.indexOf(v) >= 0; })); },",
  "  merge: function (dst, src) { return __deepMerge(dst, src); },",
  "  cloneDeep: __deepClone,",
  "  isEqual: __deepEqual,",
  "  isEmpty: function (v) { if (v == null) return true; if (Array.isArray(v) || typeof v === 'string') return v.length === 0; return Object.keys(v).length === 0; },",
  "  map: function (arr, fn) { var f = __iteratee(fn); return Array.prototype.map.call(arr || [], function (v, i) { return f(v, i); }); },",
  "  filter: function (arr, fn) { var f = __iteratee(fn); return Array.prototype.filter.call(arr || [], function (v, i) { return f(v, i); }); },",
  "  find: function (arr, fn) { var f = __iteratee(fn); return (arr || []).find(function (v, i) { return f(v, i); }); },",
  "  findIndex: function (arr, fn) { var f = __iteratee(fn); return Array.prototype.findIndex.call(arr || [], function (v, i) { return f(v, i); }); },",
  "  includes: function (coll, val) { if (typeof coll === 'string') return coll.indexOf(String(val)) >= 0; return Array.prototype.indexOf.call(coll || [], val) >= 0; },",
  "  sumBy: function (arr, fn) { var f = __iteratee(fn); return (arr || []).reduce(function (s, v, i) { return s + (Number(f(v, i)) || 0); }, 0); },",
  "  capitalize: function (s) { s = String(s || '').toLowerCase(); return s.charAt(0).toUpperCase() + s.slice(1); },",
  "  camelCase: function (s) { return String(s || '').replace(/[^a-zA-Z0-9]+(.)/g, function (_, c) { return c.toUpperCase(); }).replace(/^[^a-zA-Z]+/, function (c) { return c.toLowerCase(); }); },",
  "  escape: function (s) { return String(s || '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/\"/g, '&quot;').replace(/\\'/g, '&#39;'); },",
  "};",
  "var lodash = _;",
  "",
  "// ---- Built-in crypto module (pure JS sync hashes + WebCrypto fallback) ----",
  "var __webcrypto = (typeof self !== 'undefined' && self.crypto) ? self.crypto : null;",
  "function __makeHashCtx(alg, keyBytes) {",
  "  var parts = [];",
  "  return {",
  "    update: function (data, _enc) { parts.push(Array.isArray(data) ? data.slice() : __utf8Bytes(typeof data === 'string' ? data : String(data))); return this; },",
  "    digest: function (enc) {",
  "      var all = []; parts.forEach(function (p) { all = all.concat(p); });",
  "      var out = keyBytes ? __hmacBytes(alg, keyBytes, all) : __hashBytes(alg, all);",
  "      var b64 = __b64FromBytes(out), hex = __toHex(out);",
  "      var str = String(enc || 'hex').toLowerCase() === 'base64' ? b64 : hex;",
  "      var wrapper = new String(str);",
  "      wrapper.toHex = function () { return hex; };",
  "      wrapper.toString = function (e) { return String(e || 'hex').toLowerCase() === 'base64' ? b64 : hex; };",
  "      return wrapper;",
  "    },",
  "  };",
  "}",
  "function __cryptoModule() {",
  "  var mod = {",
  "    createHash: function (alg) { __hashBytes(alg, []); return __makeHashCtx(alg, null); },",
  "    createHmac: function (alg, key) { return __makeHashCtx(alg, __utf8Bytes(key)); },",
  "    randomBytes: function (n) {",
  "      var size = Math.max(1, Math.min(65536, Number(n) || 16));",
  "      var bytes = new Uint8Array(size);",
  "      if (__webcrypto && __webcrypto.getRandomValues) __webcrypto.getRandomValues(bytes);",
  "      else for (var i = 0; i < size; i++) bytes[i] = Math.floor(Math.random() * 256);",
  "      return {",
  "        length: size,",
  "        toString: function (enc) { var arr = Array.prototype.slice.call(bytes); return String(enc || 'hex').toLowerCase() === 'base64' ? __b64FromBytes(arr) : __toHex(arr); },",
  "        toHex: function () { return __toHex(bytes); },",
  "      };",
  "    },",
  "    md5: function (text) { return __toHex(__hashBytes('md5', __utf8Bytes(text))); },",
  "    sha1: function (text) { return __toHex(__hashBytes('sha1', __utf8Bytes(text))); },",
  "    sha256: function (text) { return __toHex(__hashBytes('sha256', __utf8Bytes(text))); },",
  "    hmacSha256: function (key, text) { return __toHex(__hmacBytes('sha256', __utf8Bytes(key), __utf8Bytes(text))); },",
  "    subtle: __webcrypto ? __webcrypto.subtle : undefined,",
  "    randomUUID: function () { return uuid(); },",
  "  };",
  "  return mod;",
  "}",
  "var crypto = __cryptoModule();",
  "var CryptoJS = {",
  "  MD5: function (m) { return __wrapDigest(__hashBytes('md5', __utf8Bytes(m))); },",
  "  SHA1: function (m) { return __wrapDigest(__hashBytes('sha1', __utf8Bytes(m))); },",
  "  SHA256: function (m) { return __wrapDigest(__hashBytes('sha256', __utf8Bytes(m))); },",
  "  HmacMD5: function (m, k) { return __wrapDigest(__hmacBytes('md5', __utf8Bytes(k), __utf8Bytes(m))); },",
  "  HmacSHA1: function (m, k) { return __wrapDigest(__hmacBytes('sha1', __utf8Bytes(k), __utf8Bytes(m))); },",
  "  HmacSHA256: function (m, k) { return __wrapDigest(__hmacBytes('sha256', __utf8Bytes(k), __utf8Bytes(m))); },",
  "  enc: { Hex: { stringify: function (w) { return w.toString(); } } },",
  "};",
  "",
  "// ---- Built-in markup parser: cheerio / xml subset (pure, no DOM, no network) ----",
  "function __decodeEntities(text) {",
  "  return String(text).replace(/&(#x?[0-9a-fA-F]+|amp|lt|gt|quot|apos|nbsp);/g, function (_, ent) {",
  "    if (ent === 'amp') return '&';",
  "    if (ent === 'lt') return '<';",
  "    if (ent === 'gt') return '>';",
  "    if (ent === 'quot') return '\"';",
  "    if (ent === 'apos') return \"'\";",
  "    if (ent === 'nbsp') return ' ';",
  "    if (ent.charAt(1) === 'x' || ent.charAt(1) === 'X') return String.fromCharCode(parseInt(ent.slice(2), 16));",
  "    return String.fromCharCode(parseInt(ent.slice(1), 10));",
  "  });",
  "}",
  "function __parseMarkup(input) {",
  "  var s = String(input || ''), root = { tag: '#root', attrs: {}, children: [], parent: null }, cur = root;",
  "  var voidTags = { area:1, base:1, br:1, col:1, embed:1, hr:1, img:1, input:1, link:1, meta:1, param:1, source:1, track:1, wbr:1 };",
  "  var re = /<!--[\\s\\S]*?-->|<!\\[CDATA\\[[\\s\\S]*?\\]\\]>|<\\/\\s*([a-zA-Z0-9:_-]+)\\s*>|<([a-zA-Z0-9:_-]+)((?:\\s+[a-zA-Z0-9:_-]+(?:\\s*=\\s*(?:\"[^\"]*\"|'[^']*'|[^\\s\"'<>]+))?)*\\s*)\\/?>/g;",
  "  var last = 0, m;",
  "  function addText(raw) {",
  "    if (!raw) return;",
  "    cur.children.push({ tag: '#text', text: __decodeEntities(raw), children: [], parent: cur, attrs: {} });",
  "  }",
  "  while ((m = re.exec(s)) !== null) {",
  "    addText(s.slice(last, m.index));",
  "    last = re.lastIndex;",
  "    if (m[0].indexOf('<!--') === 0) continue;",
  "    if (m[0].indexOf('<!CDATA') === 0 || m[0].indexOf('<![CDATA[') === 0) {",
  "      var cd = m[0].slice(9, -3);",
  "      cur.children.push({ tag: '#text', text: cd, children: [], parent: cur, attrs: {} });",
  "      continue;",
  "    }",
  "    if (m[1]) {",
  "      var closeTag = m[1].toLowerCase(), p = cur;",
  "      while (p && p !== root) { if (String(p.tag).toLowerCase() === closeTag) { cur = p.parent || root; break; } p = p.parent; }",
  "      continue;",
  "    }",
  "    var tagName = m[2], attrRaw = m[3] || '';",
  "    var attrs = {}, are = /([a-zA-Z0-9:_-]+)(?:\\s*=\\s*(\"[^\"]*\"|'[^']*'|[^\\s\"'<>]+))?/g, am;",
  "    while ((am = are.exec(attrRaw)) !== null) {",
  "      var av = am[2] === undefined ? '' : am[2].replace(/^[\"']|[\"']$/g, '');",
  "      __setOwn(attrs, am[1], __decodeEntities(av));",
  "    }",
  "    var node = { tag: tagName, attrs: attrs, children: [], parent: cur, selfClosing: /\\/\\s*>$/.test(m[0]) || voidTags[tagName.toLowerCase()] === 1 };",
  "    cur.children.push(node);",
  "    if (!node.selfClosing) cur = node;",
  "  }",
  "  addText(s.slice(last));",
  "  return root;",
  "}",
  "function __textOf(node) {",
  "  if (node.tag === '#text') return node.text || '';",
  "  return (node.children || []).map(__textOf).join('');",
  "}",
  "function __innerHtml(node) {",
  "  return (node.children || []).map(__serializeNode).join('');",
  "}",
  "function __serializeNode(node) {",
  "  if (node.tag === '#text') return node.text || '';",
  "  var attrs = Object.keys(node.attrs || {}).map(function (k) { return ' ' + k + '=\"' + String(node.attrs[k]).replace(/\"/g, '&quot;') + '\"'; }).join('');",
  "  return '<' + node.tag + attrs + '>' + __innerHtml(node) + '</' + node.tag + '>';",
  "}",
  "function __matchSimple(node, simple) {",
  "  if (node.tag === '#text') return false;",
  "  var rest = simple;",
  "  var tagMatch = rest.match(/^[a-zA-Z0-9:_-]+|^\\*/);",
  "  if (tagMatch && tagMatch[0] !== '*') { if (String(node.tag).toLowerCase() !== tagMatch[0].toLowerCase()) return false; }",
  "  if (tagMatch) rest = rest.slice(tagMatch[0].length);",
  "  var re = /([.#])([a-zA-Z0-9_-]+)|\\[([a-zA-Z0-9:_-]+)(?:([~\\*\\^\\$\\|]?=)(?:\"([^\"]*)\"|'([^']*)'|([^\\]]*)))?\\]/g, sm;",
  "  var consumed = 0;",
  "  while ((sm = re.exec(rest)) !== null) {",
  "    if (sm.index !== consumed) return false;",
  "    consumed = re.lastIndex;",
  "    if (sm[1] === '#') { if ((node.attrs.id || '') !== sm[2]) return false; }",
  "    else if (sm[1] === '.') { if (String(node.attrs.class || '').split(/\\s+/).indexOf(sm[2]) < 0) return false; }",
  "    else {",
  "      var attr = sm[3];",
  "      if (!Object.prototype.hasOwnProperty.call(node.attrs, attr)) return false;",
  "      if (sm[4]) {",
  "        var val = node.attrs[attr], target = sm[5] !== undefined ? sm[5] : (sm[6] !== undefined ? sm[6] : sm[7]);",
  "        if (sm[4] === '=' && val !== target) return false;",
  "        if (sm[4] === '*=' && val.indexOf(target) < 0) return false;",
  "        if (sm[4] === '^=' && val.indexOf(target) !== 0) return false;",
  "        if (sm[4] === '$=' && val.slice(-target.length) !== target) return false;",
  "      }",
  "    }",
  "  }",
  "  return consumed === rest.length;",
  "}",
  "function __descendants(node, includeSelf) {",
  "  var out = [];",
  "  if (includeSelf && node.tag !== '#root' && node.tag !== '#text') out.push(node);",
  "  (node.children || []).forEach(function (c) { out = out.concat(__descendants(c, true)); });",
  "  return out;",
  "}",
  "function __querySelectorAll(roots, selector) {",
  "  var groups = String(selector || '').split(',').map(function (g) { return g.trim(); }).filter(Boolean);",
  "  var result = [];",
  "  function pushUnique(list) { list.forEach(function (n) { if (result.indexOf(n) < 0) result.push(n); }); }",
  "  groups.forEach(function (group) {",
  "    var tokens = group.replace(/\\s*>\\s*/g, ' > ').trim().split(/\\s+/);",
  "    var current = roots;",
  "    for (var i = 0; i < tokens.length; i++) {",
  "      if (tokens[i] === '>') continue;",
  "      var isChild = i > 0 && tokens[i - 1] === '>';",
  "      var next = [];",
  "      current.forEach(function (r) {",
  "        var pool = isChild ? (r.children || []) : __descendants(r, false);",
  "        pool.forEach(function (n) { if (__matchSimple(n, tokens[i]) && next.indexOf(n) < 0) next.push(n); });",
  "      });",
  "      current = next;",
  "    }",
  "    pushUnique(current);",
  "  });",
  "  return result;",
  "}",
  "function __wrapMarkupNodes(nodes) {",
  "  var api = {",
  "    length: nodes.length,",
  "    get: function (i) { return i === undefined ? nodes.slice() : nodes[i]; },",
  "    eq: function (i) { var idx = Number(i); return __wrapMarkupNodes(nodes[idx < 0 ? nodes.length + idx : idx] ? [nodes[idx < 0 ? nodes.length + idx : idx]] : []); },",
  "    first: function () { return __wrapMarkupNodes(nodes.length ? [nodes[0]] : []); },",
  "    last: function () { return __wrapMarkupNodes(nodes.length ? [nodes[nodes.length - 1]] : []); },",
  "    each: function (fn) { nodes.forEach(function (n, i) { fn.call(n, i, n); }); return api; },",
  "    map: function (fn) { return nodes.map(function (n, i) { return fn.call(n, i, n); }); },",
  "    text: function () { return nodes.map(__textOf).join(''); },",
  "    html: function () { return nodes.length ? __innerHtml(nodes[0]) : null; },",
  "    attr: function (name) { return nodes[0] && nodes[0].attrs ? nodes[0].attrs[name] : undefined; },",
  "    prop: function (name) { return this.attr(name); },",
  "    val: function () { return this.attr('value'); },",
  "    find: function (sel) {",
  "      var all = [];",
  "      nodes.forEach(function (n) { __querySelectorAll([n], sel).forEach(function (x) { if (all.indexOf(x) < 0) all.push(x); }); });",
  "      return __wrapMarkupNodes(all);",
  "    },",
  "    children: function (sel) {",
  "      var kids = [];",
  "      nodes.forEach(function (n) { (n.children || []).forEach(function (c) { if (c.tag !== '#text' && kids.indexOf(c) < 0) kids.push(c); }); });",
  "      if (sel) kids = kids.filter(function (k) { return __matchSimple(k, sel); });",
  "      return __wrapMarkupNodes(kids);",
  "    },",
  "    filter: function (sel) {",
  "      if (typeof sel === 'function') return __wrapMarkupNodes(nodes.filter(function (n, i) { return sel.call(n, i, n); }));",
  "      return __wrapMarkupNodes(nodes.filter(function (n) { return __matchSimple(n, sel); }));",
  "    },",
  "  };",
  "  nodes.forEach(function (n, i) { api[i] = n; });",
  "  return api;",
  "}",
  "function __makeMarkupQuery(rootNode) {",
  "  var fn = function (selector) {",
  "    if (!selector) return __wrapMarkupNodes(__descendants(rootNode, false));",
  "    return __wrapMarkupNodes(__querySelectorAll([rootNode], selector));",
  "  };",
  "  fn.root = function () { return __wrapMarkupNodes([rootNode]); };",
  "  fn.html = function () { return __innerHtml(rootNode); };",
  "  return fn;",
  "}",
  "var cheerio = {",
  "  load: function (markup) { return __makeMarkupQuery(__parseMarkup(markup)); },",
  "};",
  "var xmlParser = {",
  "  parse: function (xmlText) { return __makeMarkupQuery(__parseMarkup(xmlText)); },",
  "};",
  "function parseXml(xmlText) { return __makeMarkupQuery(__parseMarkup(xmlText)); }",
  "",
  "// Whitelisted pure-function require: native modules and external npm packages are rejected.",
  "function require(name) {",
  "  var n = String(name).trim().toLowerCase();",
  "  if (n === 'lodash' || n === 'underscore') return _;",
  "  if (n === 'cheerio') return cheerio;",
  "  if (n === 'crypto' || n === 'node:crypto') return crypto;",
  "  if (n === 'crypto-js') return CryptoJS;",
  "  if (n === 'xml' || n === 'xml2js-lite') return xmlParser;",
  "  throw new Error('脚本沙箱不支持 require(\"' + name + '\")：仅内置白名单纯函数模块 lodash / cheerio / crypto / crypto-js / xml');",
  "}",
  "",
  "// ---- Postman pm.* compatibility API ----",
  "function __pmScope() {",
  "  return {",
  "    get: function (key) { return getVar(key); },",
  "    set: function (key, value) { return setVar(key, value); },",
  "    unset: function (key) { unsetVar(key); },",
  "    has: function (key) { return getVar(key) !== undefined; },",
  "    clear: function () { Object.keys(variables).forEach(function (k) { unsetVar(k); }); },",
  "    toObject: function () { return Object.assign({}, variables); },",
  "  };",
  "}",
  "function __pmExpect(value) {",
  "  function fmt(v) { try { return typeof v === 'string' ? v : JSON.stringify(v); } catch (e) { return String(v); } }",
  "  var self = {",
  "    to: null, be: null, have: null, and: null, a: function (type) { assert(typeof value === String(type), '期望类型为 ' + type + '，实际 ' + typeof value); return self; },",
  "    eql: function (expected) { assert(__deepEqual(value, expected), '期望深等于 ' + fmt(expected) + '，实际 ' + fmt(value)); return self; },",
  "    equal: function (expected) { assert(value === expected, '期望严格等于 ' + fmt(expected) + '，实际 ' + fmt(value)); return self; },",
  "    above: function (n) { assert(Number(value) > Number(n), '期望大于 ' + n + '，实际 ' + value); return self; },",
  "    below: function (n) { assert(Number(value) < Number(n), '期望小于 ' + n + '，实际 ' + value); return self; },",
  "    least: function (n) { assert(Number(value) >= Number(n), '期望至少为 ' + n + '，实际 ' + value); return self; },",
  "    most: function (n) { assert(Number(value) <= Number(n), '期望至多为 ' + n + '，实际 ' + value); return self; },",
  "    include: function (item) {",
  "      var ok = typeof value === 'string' ? value.indexOf(String(item)) >= 0 : Array.isArray(value) ? value.indexOf(item) >= 0 : (item && typeof item === 'object' ? Object.keys(item).every(function (k) { return value && value[k] === item[k]; }) : false);",
  "      assert(ok, '期望包含 ' + fmt(item) + '，实际 ' + fmt(value)); return self;",
  "    },",
  "    property: function (name) { assert(value !== null && typeof value === 'object' && Object.prototype.hasOwnProperty.call(value, name), '期望对象包含属性 '+ name); return self; },",
  "    members: function (list) { assert(Array.isArray(value) && list.every(function (x) { return value.indexOf(x) >= 0; }), '期望数组成员包含 ' + fmt(list)); return self; },",
  "    match: function (re) { assert((re instanceof RegExp ? re : new RegExp(String(re))).test(String(value)), '期望匹配正则 ' + re); return self; },",
  "    lengthOf: function (n) { assert(value != null && value.length === Number(n), '期望长度为 ' + n + '，实际 ' + (value && value.length)); return self; },",
  "    ok: function () { assert(Boolean(value), '期望为真值，实际 ' + fmt(value)); return self; },",
  "  };",
  "  self.to = self; self.be = self; self.have = self; self.and = self;",
  "  return self;",
  "}",
  "function __pmResponseTo() {",
  "  var to = {",
  "    have: {",
  "      status: function (code) { var ok = response && (code instanceof RegExp ? code.test(String(response.status)) : response.status === Number(code)); assert(ok, '期望 HTTP 状态 ' + code + '，实际 ' + (response && response.status)); return true; },",
  "      header: function (name, val) { var actual = header(name); assert(actual !== null && (val === undefined || String(actual).indexOf(String(val)) >= 0), '期望响应头 ' + name); return true; },",
  "      jsonBody: function () { var b = pm.response.json(); assert(b && typeof b === 'object', '期望 JSON 响应体'); return true; },",
  "      body: function (text) { var raw = pm.response.text(); assert(raw.indexOf(String(text)) >= 0, '期望响应体包含 '+ text); return true; },",
  "    },",
  "    be: {",
  "      ok: function () { assert(response && response.status >= 200 && response.status < 300, '期望 2xx 响应'); return true; },",
  "      success: function () { assert(response && response.status >= 200 && response.status < 300, '期望成功响应'); return true; },",
  "    },",
  "  };",
  "  return to;",
  "}",
  "var pm = {",
  "  test: test,",
  "  expect: __pmExpect,",
  "  environment: __pmScope(),",
  "  variables: { get: function (k) { return getVar(k); }, set: function (k, v) { return setVar(k, v); }, unset: function (k) { unsetVar(k); }, toObject: function () { return Object.assign({}, variables); } },",
  "  globals: __pmScope(),",
  "  collectionVariables: __pmScope(),",
  "  iterationData: __pmScope(),",
  "  response: {",
  "    get code() { return response ? response.status : 0; },",
  "    get reason() { return response ? response.statusText : ''; },",
  "    get responseTime() { return response ? response.timeMs : 0; },",
  "    get headers() { return response ? response.headers : {}; },",
  "    text: function () { return response ? String(response.text !== undefined ? response.text : (typeof response.body === 'string' ? response.body : JSON.stringify(response.body))) : ''; },",
  "    json: function () {",
  "      if (!response) throw new Error('前置阶段没有响应体，无法调用 pm.response.json()');",
  "      if (response.bodyKind === 'json' || (response.body && typeof response.body === 'object')) return response.body;",
  "      try { return JSON.parse(pm.response.text()); } catch (e) { throw new Error('响应体不是合法 JSON：' + e.message); }",
  "    },",
  "    header: function (name) { return header(name); },",
  "    get to() { return __pmResponseTo(); },",
  "  },",
  "  get request() {",
  "    return {",
  "      get method() { return request ? request.method : undefined; },",
  "      get url() { return request ? { toString: function () { return String(request.url || ''); } } : undefined; },",
  "      get headers() { return { get: function (name) { return getHeader(name); }, all: function () { return (request && request.headers) || []; } }; },",
  "      get body() { return request ? request.body : undefined; },",
  "    };",
  "  },",
  "  info: { get requestName() { return request ? request.name : ''; }, iteration: 1 },",
  "};",
].join("\n");

export const RESPONSE_VIEW_SOURCE = [
  "function __responseView(raw) {",
  "  if (!raw) return null;",
  "  var headers = {};",
  "  for (var i = 0; i < (raw.headers || []).length; i++) Object.defineProperty(headers, String(raw.headers[i].name).toLowerCase(), { value: raw.headers[i].value, enumerable: true, configurable: true, writable: true });",
  "  var parsed = raw.body;",
  "  if (raw.bodyKind === 'json') { try { parsed = JSON.parse(raw.body); } catch (e) { parsed = raw.body; } }",
  "  return {",
  "    status: raw.status, statusText: raw.statusText, ok: raw.ok,",
  "    timeMs: raw.timeMs, size: raw.size, url: raw.url, resolvedUrl: raw.resolvedUrl,",
  "    headers: headers, body: parsed, text: raw.body, bodyKind: raw.bodyKind,",
  "    timings: raw.timings || null, rawRequest: raw.rawRequest || '', rawResponse: raw.rawResponse || '',",
  "  };",
  "}",
].join("\n");

/** Builds one self-contained Worker source with the user code as a real function body. */
function workerSource(code: string): string {
  const responseObject = [
    RESPONSE_VIEW_SOURCE,
    "",
    "async function __main() {",
    code,
    "}",
    "",
    "self.onmessage = async function (event) {",
    "  var payload = event.data || {};",
    "  request = payload.request;",
    "  variables = payload.variables || {};",
  "  response = __responseView(payload.response);",
  "  if (payload.sse && response) response.sse = payload.sse;",
  "  __logs = []; __tests = []; __mutations = []; __pending = [];",
    "  var error = null;",
    "  try { await __main(); await Promise.all(__pending); }",
    "  catch (e) { error = String((e && e.message) || e); }",
    "  self.postMessage({ request: request, variables: variables, logs: __logs, tests: __tests, mutations: __mutations, error: error });",
    "};",
  ].join("\n");
  return WORKER_HELPERS_SOURCE + "\n" + responseObject;
}

/** Runs one script phase. Never rejects: failures come back in `error`. */
export function runScript(options: ScriptRunOptions): Promise<ScriptRunResult> {
  const started = Date.now();
  const {
    code,
    request,
    variables,
    response = null,
    sse = null,
    timeoutMs = 2000,
  } = options;

  const empty = (error: string | null = null): ScriptRunResult => ({
    request: clone(request),
    variables: { ...variables },
    logs: [],
    tests: [],
    mutations: [],
    error,
    durationMs: Date.now() - started,
  });

  if (!code.trim()) return Promise.resolve(empty());

  return new Promise((resolve) => {
    let worker: Worker | null = null;
    let blobUrl = "";
    let settled = false;

    const finish = (result: ScriptRunResult) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      worker?.terminate();
      if (blobUrl) URL.revokeObjectURL(blobUrl);
      resolve(result);
    };

    const timer = setTimeout(() => {
      finish({ ...empty(), error: `脚本执行超过 ${timeoutMs}ms，已强制终止` });
    }, timeoutMs);

    try {
      const blob = new Blob([workerSource(code)], { type: "text/javascript" });
      blobUrl = URL.createObjectURL(blob);
      worker = new Worker(blobUrl);

      worker.onmessage = (event: MessageEvent<WorkerResult>) => {
        const data = event.data;
        finish({
          request: data.request ?? clone(request),
          variables: data.variables ?? variables,
          logs: data.logs ?? [],
          tests: data.tests ?? [],
          mutations: data.mutations ?? [],
          error: data.error ?? null,
          durationMs: Date.now() - started,
        });
      };
      worker.onerror = (event: ErrorEvent) => {
        finish({ ...empty(), error: `脚本语法/运行错误：${event.message || "未知错误"}` });
      };
      worker.postMessage({
        request: clone(request),
        variables: { ...variables },
        response: response ? clone(response) : null,
        sse,
      });
    } catch (error) {
      finish({
        ...empty(),
        error: `无法启动脚本引擎：${error instanceof Error ? error.message : String(error)}`,
      });
    }
  });
}

// --------------------------------------------------------- assertions ----

export function selectPath(root: unknown, path: string): unknown {
  let value = root;
  if (!path || path === "$") return value;
  const parts = path
    .replace(/^\$\.?/, "")
    .replace(/\[(\d+)\]/g, ".$1")
    .split(".")
    .filter(Boolean);
  for (const part of parts) {
    if (value === null || value === undefined) return undefined;
    if (Object.getOwnPropertyDescriptor(Object(value), part) === undefined) return undefined;
    value = (value as Record<string, unknown>)[part];
  }
  return value;
}

function compare(actual: unknown, op: AssertionSpec["op"], expected: string): boolean {
  const text = actual === undefined || actual === null ? "" : String(actual);
  const numeric = Number(actual);
  const target = Number(expected);
  switch (op) {
    case "eq":
      return text === expected || (Number.isFinite(numeric) && numeric === target);
    case "ne":
      return text !== expected && !(Number.isFinite(numeric) && numeric === target);
    case "gt":
      return Number.isFinite(numeric) && numeric > target;
    case "gte":
      return Number.isFinite(numeric) && numeric >= target;
    case "lt":
      return Number.isFinite(numeric) && numeric < target;
    case "lte":
      return Number.isFinite(numeric) && numeric <= target;
    case "contains":
      return text.includes(expected);
    case "matches":
      try {
        return new RegExp(expected).test(text);
      } catch {
        return false;
      }
    case "exists":
      return actual !== undefined && actual !== null;
    default:
      return false;
  }
}

/** Declarative checks are pure data — no code execution, no network. */
export function evaluateAssertions(
  list: AssertionSpec[] | undefined,
  response: ResponseData,
): AssertionResult[] {
  let parsedBody: unknown = response.body;
  if (response.bodyKind === "json") {
    try {
      parsedBody = JSON.parse(response.body);
    } catch {
      /* keep the raw text */
    }
  }
  const headers = Object.fromEntries(
    response.headers.map((item) => [item.name.toLowerCase(), item.value]),
  );

  return (list ?? [])
    .filter((rule) => rule.enabled)
    .map((rule) => {
      let actual: unknown;
      switch (rule.source) {
        case "status":
          actual = response.status;
          break;
        case "header":
          actual = Object.prototype.hasOwnProperty.call(headers, (rule.path || "").toLowerCase())
            ? headers[(rule.path || "").toLowerCase()]
            : undefined;
          break;
        case "latency":
          actual = response.timeMs;
          break;
        case "text":
          actual = response.body;
          break;
        default:
          actual = selectPath(parsedBody, rule.path || "$");
      }
      const ok = compare(actual, rule.op, rule.value);
      return {
        name: rule.name || `${rule.source} ${rule.op} ${rule.value}`,
        ok,
        message: ok ? "" : `期望 ${rule.op} ${rule.value}，实际 ${String(actual)}`,
        origin: "assertion" as const,
        source: rule.source,
        path: rule.path || "$",
        op: rule.op,
        expected: rule.value,
        actual: actual === undefined ? "undefined" : String(actual),
      };
    });
}

export const SCRIPT_HELPERS: { signature: string; description: string }[] = [
  { signature: "getVar(name)", description: "读取环境变量" },
  { signature: "setVar(name, value)", description: "写变量，pre 中会影响 {{VAR}}" },
  { signature: "unsetVar(name)", description: "删除变量" },
  { signature: "getHeader(name)", description: "读取请求头" },
  { signature: "setHeader(name, value)", description: "注入 / 覆盖请求头" },
  { signature: "unsetHeader(name)", description: "删除请求头" },
  { signature: "getQuery(name)", description: "读取查询参数" },
  { signature: "setQuery(name, value)", description: "注入 / 覆盖查询参数" },
  { signature: "setUrl(url)", description: "改写请求 URL" },
  { signature: "setBody(value)", description: "改写请求体（对象自动转 JSON）" },
  { signature: "log(...values)", description: "写入 Script Logs" },
  { signature: "test(name, fn)", description: "命名测试，结果进 Tests 页" },
  { signature: "assert(cond, msg)", description: "断言，失败使 test 标红" },
  { signature: "response", description: "后置专用：status / body / headers / text" },
  { signature: "json(path)", description: "后置专用：$.data.items[0].id" },
  { signature: "header(name)", description: "后置专用：读响应头" },
  { signature: "uuid()", description: "生成 UUID" },
  { signature: "now()", description: "毫秒时间戳" },
  { signature: "timestamp()", description: "ISO 时间" },
  { signature: "randomHex(n)", description: "随机十六进制串" },
  { signature: "base64(text)", description: "Base64 编码" },
  { signature: "base64url(text)", description: "URL 安全 Base64" },
  { signature: "await sha256(text)", description: "SHA-256（异步）" },
  { signature: "await hmac(alg, key, text)", description: "HMAC 签名（异步）" },
  { signature: "pm.test(name, fn) / pm.expect(v).to...", description: "Postman 兼容测试与 Chai 风格断言" },
  { signature: "pm.environment / pm.globals / pm.variables", description: "Postman 变量作用域兼容（读写脚本变量）" },
  { signature: "pm.response.json() / pm.response.text()", description: "Postman 响应读取兼容" },
  { signature: "_.get(obj, path) / _.groupBy / _.sortBy / _.uniqBy …", description: "内置 lodash 纯函数子集（也支持 require('lodash')）" },
  { signature: "require('crypto') / require('crypto-js')", description: "内置同步 MD5/SHA1/SHA256/HMAC（白名单纯函数模块）" },
  { signature: "const $ = cheerio.load(html)", description: "内置 HTML/XML 解析与 CSS 子集选择器（支持 require('cheerio')）" },
];
