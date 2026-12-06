/**
 * JSON-with-comments support (Yaak-style JSONC), without a dependency.
 *
 * Comments are blanked out with spaces rather than deleted, so character
 * offsets and line numbers stay aligned with the original text — useful when
 * surfacing a JSON.parse error. Strings are never touched, so URLs like
 * `https://x/y` and escaped quotes survive unchanged.
 */

/** Remove both comment styles outside JSON strings (slashes and block form). */
export function stripJsonComments(input: string): string {
  let out = "";
  let quote = false;
  let escaped = false;
  let i = 0;
  while (i < input.length) {
    const ch = input[i];
    if (quote) {
      out += ch;
      if (escaped) escaped = false;
      else if (ch === "\\") escaped = true;
      else if (ch === '"') quote = false;
      i += 1;
      continue;
    }
    if (ch === '"') {
      quote = true;
      out += ch;
      i += 1;
      continue;
    }
    if (ch === "/" && input[i + 1] === "/") {
      out += "  ";
      i += 2;
      while (i < input.length && input[i] !== "\n" && input[i] !== "\r") {
        out += " ";
        i += 1;
      }
      continue;
    }
    if (ch === "/" && input[i + 1] === "*") {
      out += "  ";
      i += 2;
      while (i < input.length && !(input[i] === "*" && input[i + 1] === "/")) {
        const inner = input[i];
        out += inner === "\n" || inner === "\r" ? inner : " ";
        i += 1;
      }
      if (i < input.length) {
        out += "  ";
        i += 2;
      }
      continue;
    }
    out += ch;
    i += 1;
  }
  return out;
}

/** Parse JSONC; plain JSON still takes the zero-copy fast path. */
export function parseJsonc(input: string): unknown {
  try {
    return JSON.parse(input);
  } catch {
    return JSON.parse(stripJsonComments(input));
  }
}

/** Pretty-print JSONC, returning the original text when it cannot be parsed. */
export function prettyJsonc(input: string): string {
  try {
    return JSON.stringify(parseJsonc(input), null, 2);
  } catch {
    return input;
  }
}
