import assert from "node:assert/strict";
import { mkdtemp, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { executeCollectionFile } from "../bin/collectionFileRunner.mjs";

test("run-collection imports Postman and executes over the real transport", async () => {
  const server = createServer((request, response) => {
    if (request.url === "/ok") {
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ ok: true }));
      return;
    }
    response.writeHead(500);
    response.end();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const baseUrl = `http://127.0.0.1:${server.address().port}`;
    const directory = await mkdtemp(join(tmpdir(), "reqora-collection-"));
    const file = join(directory, "collection.json");
    await writeFile(
      file,
      JSON.stringify({
        info: { name: "导入集合", schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
        item: [
          { name: "ok", request: { method: "GET", url: { raw: `${baseUrl}/ok` } } },
          { name: "bad", request: { method: "GET", url: { raw: `${baseUrl}/bad` } } },
        ],
      }),
      "utf8",
    );
    const { run } = await executeCollectionFile(file, { stopOnFailure: false });
    assert.equal(run.steps.length, 2);
    assert.equal(run.steps[0].status, 200);
    assert.equal(run.steps[1].status, 500);
    assert.equal(run.failed, 1);
    assert.equal(run.passed, 1);
  } finally {
    server.close();
  }
});
