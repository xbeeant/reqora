// OpenAPI component schemas become reusable data models and contract
// validation bindings, instead of being flattened into response rows only.
import assert from "node:assert/strict";
import test from "node:test";

const { importOpenApi } = await import("../src/lib/transfer/openapi.ts");
const { mergeImportedDataModels } = await import("../src/lib/importTarget.ts");
const { validateResponse } = await import("../src/lib/validate.ts");
const { emptyRequest } = await import("../src/lib/defaults.ts");

const SPEC = {
  openapi: "3.0.3",
  info: { title: "Contract API", version: "1.0" },
  components: {
    schemas: {
      Role: { type: "string", enum: ["admin", "user"] },
      User: {
        type: "object",
        required: ["id", "role"],
        properties: {
          id: { type: "string" },
          role: { $ref: "#/components/schemas/Role" },
        },
      },
    },
  },
  paths: {
    "/users/{id}": {
      get: {
        operationId: "getUser",
        responses: {
          "200": {
            description: "OK",
            content: {
              "application/json": {
                schema: { $ref: "#/components/schemas/User" },
              },
            },
          },
        },
      },
    },
  },
};

test("importOpenApi turns component schemas into data models with model:// refs", () => {
  const result = importOpenApi(JSON.stringify(SPEC));
  assert.equal(result.dataModels?.length, 2);
  const user = result.dataModels.find((model) => model.name === "User");
  const role = result.dataModels.find((model) => model.name === "Role");
  assert.ok(user && role);
  assert.match(user.schemaText, /model:\/\/Role/);
  assert.doesNotMatch(user.schemaText, /#\/components\/schemas/);
  assert.match(role.schemaText, /"enum"/);
});

test("imported response examples bind to the generated model id", () => {
  const result = importOpenApi(JSON.stringify(SPEC));
  const user = result.dataModels.find((model) => model.name === "User");
  const example = result.collections[0].items[0].doc.responses[0];
  assert.equal(example.modelId, user.id);
});

test("bound contract models validate a live response through model:// refs", () => {
  const result = importOpenApi(JSON.stringify(SPEC));
  const draft = { ...emptyRequest(), doc: result.collections[0].items[0].doc };
  const response = {
    status: 200,
    headers: [{ name: "content-type", value: "application/json" }],
    bodyKind: "json",
    body: JSON.stringify({ id: "u-1", role: "root" }),
  };
  const findings = validateResponse(draft, response, result.dataModels);
  assert.ok(
    findings.some((finding) => finding.name === "json-shape" && /枚举/.test(finding.message)),
    findings.map((finding) => finding.message).join("; "),
  );
});

test("repeated imports keep the existing model id and remap example bindings", () => {
  const first = importOpenApi(JSON.stringify(SPEC));
  const existing = first.dataModels.map((model) => ({
    ...model,
    id: `local-${model.name}`,
    schemaText: "{}",
  }));
  const second = importOpenApi(JSON.stringify(SPEC));
  const merged = mergeImportedDataModels(existing, second.dataModels);
  assert.equal(merged.added, 0);
  assert.equal(merged.merged, 2);
  const user = merged.models.find((model) => model.name === "User");
  assert.equal(user.id, "local-User");
  assert.match(user.schemaText, /model:\/\/Role/);
  assert.equal(
    merged.idById.get(second.dataModels.find((model) => model.name === "User").id),
    "local-User",
  );
});
