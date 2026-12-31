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

test("emitK6Script reproduces plan concurrency, ramp, think time and status threshold", () => {
  const { plan } = buildLoadPlan(snapshot, { collection: "Smoke" }, {
    iterations: 7,
    concurrency: 3,
    rampUpMs: 1500,
    thinkMs: 250,
    failOnStatus: 500,
  });
  const script = emitK6Script(plan);
  assert.match(script, /reqora\.load\.v1/);
  assert.ok(!script.includes("supersecret123"));

  const optionsMatch = script.match(/export const options = ([\s\S]*?);\n/);
  assert.ok(optionsMatch, "generated script must export k6 options");
  const options = JSON.parse(optionsMatch[1]);
  assert.deepEqual(options.scenarios, {
    worker_1: { executor: "per-vu-iterations", vus: 1, iterations: 3, startTime: "0ms" },
    worker_2: { executor: "per-vu-iterations", vus: 1, iterations: 2, startTime: "500ms" },
    worker_3: { executor: "per-vu-iterations", vus: 1, iterations: 2, startTime: "1000ms" },
  });
  const total = Object.values(options.scenarios).reduce(
    (sum, scenario) => sum + scenario.iterations,
    0,
  );
  assert.equal(total, 7);
  assert.match(script, /import \{ check, sleep \} from 'k6';/);
  assert.match(script, /const THINK_MS = 250;/);
  assert.match(script, /const FAIL_ON_STATUS = 500;/);
  assert.match(
    script,
    /check\(res, \{ \[`status < \$\{FAIL_ON_STATUS\}`\]: \(r\) => r\.status > 0 && r\.status < FAIL_ON_STATUS \}\);/,
  );
  assert.match(script, /if \(THINK_MS > 0\) sleep\(THINK_MS \/ 1000\);/);
});

test("emitK6Script keeps iterations as total requests across all targets", () => {
  const { plan } = buildLoadPlan(snapshot, { collection: "Smoke" }, {
    iterations: 6,
    concurrency: 2,
  });
  const script = emitK6Script(plan);
  assert.match(script, /const target = TARGETS\[[^\n]+% TARGETS\.length\];/);
  assert.equal((script.match(/http\.request\(/g) ?? []).length, 1);
  assert.doesNotMatch(script, /for \(const target of TARGETS\)/);
});

test("emitK6Script offsets per-worker iterations so collection targets stay balanced", () => {
  const { plan } = buildLoadPlan(snapshot, { collection: "Smoke" }, {
    iterations: 7,
    concurrency: 3,
  });
  const script = emitK6Script(plan);
  const optionsMatch = script.match(/export const options = ([\s\S]*?);\n/);
  const offsetMatch = script.match(/const TARGET_OFFSETS = ([\s\S]*?);\n/);
  assert.ok(optionsMatch);
  assert.ok(offsetMatch, "each scenario needs its own global iteration offset");
  const scenarios = JSON.parse(optionsMatch[1]).scenarios;
  const offsets = JSON.parse(offsetMatch[1]);
  assert.deepEqual(offsets, { worker_1: 0, worker_2: 3, worker_3: 5 });
  assert.match(
    script,
    /const target = TARGETS\[\(\(TARGET_OFFSETS\[exec\.scenario\.name\] \?\? 0\) \+ exec\.scenario\.iterationInTest\) % TARGETS\.length\];/,
  );

  const visits = [0, 0];
  for (const [name, scenario] of Object.entries(scenarios)) {
    for (let iteration = 0; iteration < scenario.iterations; iteration += 1) {
      visits[(offsets[name] + iteration) % plan.targets.length] += 1;
    }
  }
  assert.deepEqual(visits, [4, 3]);
});

test("emitK6Script makes failed status checks fail the k6 process", () => {
  const { plan } = buildLoadPlan(snapshot, { collection: "Smoke" }, {
    iterations: 2,
    concurrency: 1,
    failOnStatus: 450,
  });
  const script = emitK6Script(plan);
  const optionsMatch = script.match(/export const options = ([\s\S]*?);\n/);
  assert.ok(optionsMatch);
  const options = JSON.parse(optionsMatch[1]);
  assert.deepEqual(options.thresholds, { checks: ["rate==1"] });
});
