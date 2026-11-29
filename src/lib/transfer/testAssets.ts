/**
 * reqora.test.v1 原生测试资产导入：只做只读解析，生成导入弹窗用的预览集合
 * 与环境变量名，真正的资产载荷放在 ImportResult.testAssets 里。
 */
import type { Collection, Environment, RequestDraft } from "../../types.ts";
import { decodeTestAssets } from "../testAssets.ts";
import type { ImportResult } from "./shared.ts";
import { asRecord } from "./shared.ts";
import { parseMinimalYaml } from "./yaml.ts";

/**
 * 解析 `reqora.test.v1` 测试资产（YAML / JSON），返回与既有导入器同形的
 * ImportResult。纯只读解析：不写工作区、不生成随机 id；collections /
 * environments 只用于导入弹窗的只读预览，真正的资产载荷放在 testAssets 里。
 */
export function importTestAssets(content: string): ImportResult {
  const text = content.trim();
  if (text === "") throw new Error("无法解析 reqora.test.v1：内容为空");
  let data: unknown;
  if (text.startsWith("{")) {
    try {
      data = JSON.parse(text);
    } catch {
      throw new Error("无法解析 reqora.test.v1：JSON 格式有误");
    }
  } else {
    data = parseMinimalYaml(text);
  }
  const assets = decodeTestAssets(data);

  const previewItems: RequestDraft[] = [];
  for (const caseItem of assets.cases) {
    const request = asRecord(caseItem.request);
    if (request) previewItems.push(request as unknown as RequestDraft);
  }
  const collections: Omit<Collection, "id">[] = previewItems.length > 0
    ? [{ name: "测试资产用例", items: previewItems }]
    : [];
  const environments: Omit<Environment, "id">[] = assets.environmentVariableNames.length > 0
    ? [{
        name: "导出资产中的环境变量名",
        variables: assets.environmentVariableNames.map((key, index) => ({
          id: `env-name-${index}`, key, value: "", enabled: true,
        })),
      }]
    : [];
  const warnings = [
    `测试资产：用例 ${assets.cases.length} / 场景 ${assets.scenarios.length} / 套件 ${assets.suites.length} / 断言规则 ${assets.assertionRules.length} / 脚本片段 ${assets.scriptLibrary.length} / Mock 规则 ${assets.mockRules.length} / CSV 数据集 ${assets.csvDataSets.length}`,
    `私密变量名（不含值）：${assets.privateVariableNames.length} 个；环境变量名：${assets.environmentVariableNames.length} 个`,
    "reqora.test.v1 只含变量名不含值；token / 口令 / API Key 以 {{占位符}} 表示，导入后需在本机重新填写。",
  ];
  return { collections, environments, warnings, testAssets: assets.document };
}
