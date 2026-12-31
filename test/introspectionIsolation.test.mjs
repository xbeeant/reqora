import assert from "node:assert/strict";
import test, { after, beforeEach } from "node:test";

import { emptyRequest, emptySnapshot } from "../src/lib/defaults.ts";
import { createProtocolsSlice } from "../src/store/workspace/slices/protocols.ts";

const originalWindow = globalThis.window;
let invokeHandler = async () => undefined;

globalThis.window = {
  __TAURI_INTERNALS__: {
    invoke: (command, args) => invokeHandler(command, args),
    transformCallback: () => 1,
    unregisterCallback: () => {},
  },
};

after(() => {
  globalThis.window = originalWindow;
});

beforeEach(() => {
  invokeHandler = async () => undefined;
});

function deferred() {
  let resolve;
  const promise = new Promise((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

async function flush() {
  await Promise.resolve();
  await new Promise((resolve) => setTimeout(resolve, 0));
}

function graphqlRequest(id) {
  return {
    ...emptyRequest(),
    id,
    name: id,
    url: `https://${id}.example.test/graphql`,
    body: { type: "graphql", query: "", variables: "" },
  };
}

function graphqlResponse(queryType) {
  return {
    requestId: "r",
    status: 200,
    statusText: "OK",
    ok: true,
    timeMs: 1,
    size: 64,
    url: "https://example.test/graphql",
    resolvedUrl: "https://example.test/graphql",
    headers: [],
    body: JSON.stringify({
      data: {
        __schema: {
          queryType: { name: queryType },
          mutationType: null,
          types: [],
        },
      },
    }),
    bodyKind: "json",
    truncated: false,
  };
}

test("overlapping GraphQL introspection stays scoped to its request tab", async () => {
  let state;
  const runtime = { workspaceEpoch: 0, workspaceAbort: new AbortController() };
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const slice = createProtocolsSlice({ set, get, runtime, mutate: () => {} });
  const requestA = graphqlRequest("req-a");
  const requestB = graphqlRequest("req-b");
  state = {
    ...slice,
    snapshot: emptySnapshot(),
    draft: requestA,
    activeTab: { kind: "request", id: requestA.id },
    tabs: [{ kind: "request", id: requestA.id }],
    introspecting: false,
    introspectionError: null,
    introspectionSchema: null,
  };

  const responses = [];
  invokeHandler = (command) => {
    if (command !== "send_request") return Promise.resolve(null);
    const pending = deferred();
    responses.push(pending);
    return pending.promise;
  };

  const first = slice.introspect();
  await flush();
  assert.equal(responses.length, 1);

  set({
    draft: requestB,
    activeTab: { kind: "request", id: requestB.id },
    tabs: [...state.tabs, { kind: "request", id: requestB.id }],
  });
  const second = slice.introspect();
  await flush();
  assert.equal(responses.length, 2, "a different request tab must not be blocked by tab A");

  responses[1].resolve(graphqlResponse("QueryB"));
  await second;
  responses[0].resolve(graphqlResponse("QueryA"));
  await first;
  await flush();

  assert.equal(state.introspectionSchema.queryType, "QueryB");
  assert.equal(state.introspectionOwnerId, requestB.id);
  assert.equal(state.introspecting, false);
});
