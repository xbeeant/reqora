/**
 * Load-test planning and bounded execution. Node 22 strips TS types, so tests
 * import the real production module and never touch the network.
 */
import assert from "node:assert/strict";
import test from "node:test";
import {
  buildLoadPlan,
  emitK6Script,
  resolveLoadTargets,
  runLoadPlan,
} from "../src/lib/loadTest.ts";

const snapshot = {
  collections: [
    {
      id: "col-1",
      name: "Smoke",
      items: [
        {
          id: "req-1",
          name: "Login",
          method: "POST",
          url: "https://api.test/login?token=supersecret123",
          folder: "auth",
        },
        {
          id: "req-2",
          name: "Health",
          method: "GET",
          url: "https://api.test/health",
          folder: "ops",
        },
      ],
    },
  ],
};

test("resolveLoadTargets redacts URLs and supports collection/request selectors", () => {
  const byCollection = resolveLoadTargets(snapshot, { collection: "Smoke" });
  assert.equal(byCollection.mode, "collection");
  assert.equal(byCollection.targets.length, 2);
  assert.ok(!byCollection.targets[0].url.includes("supersecret123"));
  assert.ok(byCollection.targets[0].url.includes("<redacted>"));
  const byRequest = resolveLoadTargets(snapshot, { request: "Health" });
  assert.equal(byRequest.mode, "request");
  assert.deepEqual(byRequest.requests.map((item) => item.id), ["req-2"]);
  assert.throws(() => resolveLoadTargets(snapshot, {}), /--collection/);
});

test("buildLoadPlan clamps options deterministically", () => {
  const { plan, requests } = buildLoadPlan(snapshot, { collection: "Smoke" }, {
    iterations: 99_999,
    concurrency: -3,
    rampUpMs: 0,
    thinkMs: 0,
  });
  assert.equal(requests.length, 2);
  assert.equal(plan.schema, "reqora.load-plan.v1");
  assert.equal(plan.options.iterations, 10_000);
  assert.equal(plan.options.concurrency, 1);
  assert.equal(plan.options.failOnStatus, 400);
});

test("runLoadPlan aggregates status, latency and redacted errors", async () => {
  const { plan, requests } = buildLoadPlan(snapshot, { collection: "Smoke" }, {
    iterations: 6,
    concurrency: 2,
    failOnStatus: 400,
  });
  let tick = 0;
  const evidence = await runLoadPlan({
    plan,
    requests,
    now: () => {
      tick += 10;
      return tick;
    },
    sleep: async () => {},
    send: async (_request, index) => ({
      ok: true,
      status: index === 5 ? 500 : 200,
      timeMs: 10,
    }),
  });
  assert.equal(evidence.schema, "reqora.load.v1");
  assert.equal(evidence.summary.requests, 6);
  assert.equal(evidence.summary.ok, 5);
  assert.equal(evidence.summary.failed, 1);
  assert.equal(evidence.statusCounts["200"], 5);
  assert.equal(evidence.statusCounts["500"], 1);
  assert.equal(evidence.summary.p50Ms, 10);
  assert.equal(evidence.summary.p95Ms, 10);
  assert.equal(evidence.errors.length, 1);
  assert.ok(evidence.notes.some((note) => note.includes("不保存响应体")));
});

test("emitK6Script uses the redacted plan without embedding credentials", () => {
  const { plan } = buildLoadPlan(snapshot, { collection: "Smoke" }, {
    iterations: 6,
    concurrency: 2,
  });
  const script = emitK6Script(plan);
  assert.match(script, /reqora\.load\.v1/);
  assert.match(script, /"vus": 2/);
  assert.match(script, /"iterations": 6/);
  assert.ok(!script.includes("supersecret123"));
});

test("emitK6Script keeps iterations as total requests across all targets", () => {
  const { plan } = buildLoadPlan(snapshot, { collection: "Smoke" }, {
    iterations: 6,
    concurrency: 2,
  });
  const script = emitK6Script(plan);
  assert.match(script, /exec\.scenario\.iterationInTest % TARGETS\.length/);
  assert.equal((script.match(/http\.request\(/g) ?? []).length, 1);
  assert.doesNotMatch(script, /for \(const target of TARGETS\)/);
});
