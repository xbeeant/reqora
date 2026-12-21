import { Trash2 } from "lucide-react";
import { useT } from "../i18n";
import { Button } from "./ui";

/** 场景 / 套件共用的最近一次运行报告头部。 */
export function RunReportHeader({ run, onClear }: {
  run: {
    at: number;
    total: number;
    passed: number;
    failed: number;
    skipped: number;
    timeMs: number;
  };
  onClear: () => void;
}) {
  const t = useT();
  return (
    <div className="flex items-center gap-3">
      <span className="text-xs font-semibold text-ink">{t("testing.col.lastRun")}</span>
      <span className="text-2xs text-ink-faint">
        {t("testing.viewRun.meta", {
          at: new Date(run.at).toLocaleString("zh-CN"),
          ms: run.timeMs,
        })}
      </span>
      <span className={`wb-case-pill ${run.failed > 0 ? "fail" : "ok"}`}>
        {run.failed > 0
          ? t("testing.runStat.fail", { count: run.failed })
          : t("testing.runStat.pass", { passed: run.passed, total: run.total })}
        {run.skipped > 0 ? ` · ${t("testing.runStat.skipped", { count: run.skipped })}` : ""}
      </span>
      <Button size="sm" variant="ghost" className="ml-auto" onClick={onClear}>
        <Trash2 className="h-3.5 w-3.5" />
        {t("testing.clearReport")}
      </Button>
    </div>
  );
}
