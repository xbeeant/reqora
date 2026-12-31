import { codePointLength, truncateDisplayText } from "./unicodeText.ts";

export function formatReportName(name: string): string {
  return codePointLength(name) > 32 ? truncateDisplayText(name, 31) : name;
}
