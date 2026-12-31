import assert from "node:assert/strict";
import test from "node:test";

const { inspectJwt } = await import("../src/lib/jwt.ts");

const b64 = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
const makeToken = (payload, header = { alg: "HS256", typ: "JWT" }, signature = "sig") =>
  `${b64(header)}.${b64(payload)}.${Buffer.from(signature).toString("base64url")}`;

test("decodes header and payload without verifying the signature", () => {
  const now = 1_800_000_000_000;
  const token = makeToken({
    sub: "user-1",
    iat: Math.floor(now / 1000) - 30,
    exp: Math.floor(now / 1000) + 300,
  });
  const result = inspectJwt(token, now);
  assert.equal(result.ok, true);
  assert.equal(result.status, "valid");
  assert.equal(result.header.alg, "HS256");
  assert.equal(result.payload.sub, "user-1");
  assert.equal(result.expiresAt, (Math.floor(now / 1000) + 300) * 1000);
  assert.equal(result.signatureBytes, 3);
});

test("flags expired and not-yet-valid tokens with clock skew", () => {
  const now = 1_800_000_000_000;
  const seconds = Math.floor(now / 1000);
  assert.equal(inspectJwt(makeToken({ exp: seconds - 120 }), now).status, "expired");
  // Within the default one-minute skew an just-expired token stays time-valid.
  assert.equal(inspectJwt(makeToken({ exp: seconds - 20 }), now).status, "valid");
  assert.equal(inspectJwt(makeToken({ nbf: seconds + 300 }), now).status, "notYetValid");
});

test("numeric zero time claims are kept and treated as 1970, not missing", () => {
  const now = 1_800_000_000_000;
  const result = inspectJwt(makeToken({ exp: 0 }), now);
  assert.equal(result.ok, true);
  assert.equal(result.expiresAt, 0);
  assert.equal(result.status, "expired");
  const issued = inspectJwt(makeToken({ iat: 0 }), now);
  assert.equal(issued.issuedAt, 0);
  assert.equal(issued.status, "unknown");
});

test("reports template and malformed inputs without throwing", () => {
  assert.equal(inspectJwt("{{token}}").reason, "template");
  assert.equal(inspectJwt("").reason, "empty");
  assert.equal(inspectJwt("a.b.c.d").reason, "shape");
  assert.equal(inspectJwt("!!!.e30.sig").reason, "json");
  assert.equal(inspectJwt("x".repeat(17_000)).reason, "tooLong");
});

test("warns on an empty signature and bounds claim count", () => {
  const payload = Object.fromEntries(
    Array.from({ length: 100 }, (_, index) => [`claim-${index}`, index]),
  );
  const result = inspectJwt(makeToken(payload, { alg: "none" }, ""));
  assert.equal(result.signatureBytes, 0);
  assert.ok(result.warnings.some((warning) => /signature/i.test(warning)));
  assert.equal(Object.keys(result.payload).length, 60);
});

test("decoded claims named __proto__ remain ordinary payload data", () => {
  const payload = JSON.parse('{"__proto__":{"role":"kept"},"sub":"user"}');
  const result = inspectJwt(makeToken(payload));
  assert.equal(result.ok, true);
  assert.equal(Object.hasOwn(result.payload, "__proto__"), true);
  assert.equal(Reflect.get(result.payload, "__proto__").role, "kept");
  assert.equal(Object.getPrototypeOf(result.payload), Object.prototype);
});
