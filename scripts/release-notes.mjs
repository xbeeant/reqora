#!/usr/bin/env node
// Extract the changelog section for a release version so it can be embedded in
// the GitHub Release body. When the section is missing, an empty file is
// written: GitHub's generated release notes still cover that release.

import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

function parseArgs(argv) {
  const options = { changelog: "CHANGELOG.md" };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--version" || arg === "--changelog" || arg === "--out") {
      const value = argv[++i];
      if (!value) throw new Error(`${arg} requires a value`);
      options[arg.slice(2)] = value;
    } else if (arg === "--help") {
      process.stdout.write(
        "Usage: node scripts/release-notes.mjs --version <version> --out <file> [--changelog <file>]\n",
      );
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }
  if (!options.version || !options.out) {
    throw new Error("--version and --out are required");
  }
  return options;
}

function extractSection(changelog, version) {
  const lines = changelog.split(/\r?\n/);
  const wanted = version.replace(/^v/, "");
  const start = lines.findIndex((line) => {
    const match = /^##\s+\[([^\]]+)\]/.exec(line);
    return match && match[1] === wanted;
  });
  if (start === -1) return "";

  const end = lines.findIndex(
    (line, index) => index > start && (/^##\s+/.test(line) || /^---\s*$/.test(line)),
  );
  const stop = end === -1 ? lines.length : end;
  return `${lines.slice(start, stop).join("\n").trimEnd()}\n`;
}

function main() {
  const { version, changelog, out } = parseArgs(process.argv.slice(2));
  const source = readFileSync(resolve(changelog), "utf8");
  const notes = extractSection(source, version);
  writeFileSync(resolve(out), notes);
  if (!notes) {
    process.stderr.write(
      `::warning::No CHANGELOG.md section found for ${version}; using generated release notes only.\n`,
    );
  } else {
    process.stdout.write(`Extracted CHANGELOG.md section for ${version}.\n`);
  }
}

try {
  main();
} catch (error) {
  process.stderr.write(`::error::${error.message}\n`);
  process.exit(1);
}
