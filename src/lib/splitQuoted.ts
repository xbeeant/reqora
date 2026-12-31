/**
 * 引号感知的分隔符拆分：支持 `""` 转义引号。
 * 只负责拆分，trim / 截断等后处理由调用方按需进行。
 */
export function splitQuotedRow(line: string, separator: string): string[] {
  const cells: string[] = [];
  let current = "";
  let inQuotes = false;
  let atCellStart = true;
  for (let index = 0; index < line.length; index += 1) {
    const char = line[index];
    if (inQuotes) {
      if (char === '"') {
        if (line[index + 1] === '"') {
          current += '"';
          index += 1;
        } else {
          inQuotes = false;
        }
      } else {
        current += char;
      }
    } else if (char === separator) {
      cells.push(current);
      current = "";
      atCellStart = true;
    } else if (atCellStart && char === '"') {
      inQuotes = true;
      atCellStart = false;
    } else {
      current += char;
      if (char.trim() !== "") atCellStart = false;
    }
  }
  cells.push(current);
  return cells;
}
