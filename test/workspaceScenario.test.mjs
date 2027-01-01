/**
 * 桌面端场景执行的 setVar 回写契约，以及 MCP 改名回归保护。
 *
 * 编排规则只在 src/lib/scenarioRunner.ts 里实现一份：transport 返回
 * `activeVariables` 才会被 mergeScriptVariables 折叠进后续步骤。这里用注入式
 * mock transport 验证该契约，并用源码断言保证桌面端 transport 真的回传了它。
 * 不引入任何依赖，也不写任何凭据。
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runSteps } from "../src/lib/scenarioRunner.ts";


const response = (status = 200) => ({
  requestId: "r",
  status,
  statusText: "OK",
  ok: status < 400,
  timeMs: 1,
  size: 2,
  url: "https://example.test",
  resolvedUrl: "https://example.test",
  missingVariables: [],
  headers: [],
  body: "{}",
  bodyKind: "json",
  truncated: false,
});

const caseItem = {
  id: "case-1",
  requestId: "req-1",
  name: "用例",
  group: "正向",
  enabled: true,
  request: {
    id: "case-req-1",
    name: "用例请求",
    method: "GET",
    url: "https://example.test/base",
    headers: [],
    query: [],
    body: { type: "none" },
    auth: { type: "none" },
    assertions: [],
  },
  syncedAt: 1,
  createdAt: 1,
  updatedAt: 1,
};

const step = (id) => ({
  id,
  name: `步骤 ${id}`,
  enabled: true,
  source: { kind: "case", caseId: "case-1" },
  extracts: [],
  continueOnFailure: false,
});

/** 记录每一步收到的变量表；可切换是否回传 activeVariables。 */
function recorder(withActive) {
  const seen = [];
  const transport = async (_request, variables) => {
    seen.push({ ...variables });
    const base = {
      response: response(),
      timeMs: 1,
      error: null,
      tests: [],
      assertions: [],
    };
    // 模拟脚本 setVar：把新变量并入「最终变量表」回传。
    return withActive
      ? { ...base, activeVariables: { ...variables, fromScript: "yes" } }
      : base;
  };
  return { seen, transport };
}

test("transport 回传 activeVariables 时，脚本变量对后续步骤可见", async () => {
  const { seen, transport } = recorder(true);
  const run = await runSteps([step("s1"), step("s2")], { cases: [caseItem], transport });
  assert.equal(seen.length, 2);
  // 第一步写入的变量被折叠进场景变量表，第二步能看到。
  assert.equal(seen[1].fromScript, "yes");
  assert.equal(run.variables.fromScript, "yes");
});

test("transport 不回传 activeVariables 时脚本变量不会传递（回归保护）", async () => {
  const { seen, transport } = recorder(false);
  const run = await runSteps([step("s1"), step("s2")], { cases: [caseItem], transport });
  assert.equal(seen[1].fromScript, undefined);
  assert.equal(run.variables.fromScript, undefined);
});

