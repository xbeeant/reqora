/**
 * Export helpers for the local mock server's bounded access log.
 * Pure and deterministic: no clock, no network, no workspace mutation.
 */
import type { MockAccessLogEntry } from "../types.ts";

export type MockLogFormat = "json" | "jsonl" | "csv";

const CSV_HEADER = ["at", "method", "path", "matchedId", "status", "durationMs"];
const CSV_NEEDS_QUOTE = /[",\r\n]/;

function csvCell(value: string): string {
  return CSV_NEEDS_QUOTE.test(value) ? `"${value.replace(/"/g, '""')}"` : value;
}

/** Serialize the access log without changing entry order. */
export function serializeMockLog(
  entries: readonly MockAccessLogEntry[],
  format: MockLogFormat = "json",
): string {
  if (format === "json") return JSON.stringify(entries, null, 2);
  if (format === "jsonl") {
    return entries.length === 0 ? "" : `${entries.map((entry) => JSON.stringify(entry)).join("\n")}\n`;
  }
  const rows: string[][] = [CSV_HEADER];
  for (const entry of entries) {
    rows.push([
      new Date(entry.at).toISOString(),
      entry.method,
      entry.path,
      entry.matchedId ?? "",
      String(entry.status),
      String(entry.durationMs),
    ]);
  }
  return `${rows.map((row) => row.map(csvCell).join(",")).join("\n")}\n`;
}
