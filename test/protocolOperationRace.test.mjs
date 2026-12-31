import assert from "node:assert/strict";
import test, { after, beforeEach } from "node:test";

import { createIntegrationsSlice } from "../src/store/workspace/slices/integrations.ts";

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

test("a stale gRPC method response cannot replace the newly selected method's result", async () => {
  let state;
  const runtime = { workspaceEpoch: 0, workspaceAbort: new AbortController() };
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const slice = createIntegrationsSlice({ set, get, runtime, mutate: () => {} });
  state = {
    ...slice,
    grpcSchema: { descriptorId: "d-1", files: [], services: [] },
    grpcMethodPath: "/pkg.Svc/A",
    grpcAddress: "127.0.0.1:50051",
    grpcMessage: "{}",
    grpcVerifyTls: true,
    grpcCaPem: "",
    grpcBusy: null,
    grpcError: null,
    grpcResult: null,
  };

  const calls = [];
  invokeHandler = (command, args) => {
    if (command !== "grpc_invoke") return Promise.resolve(null);
    const pending = deferred();
    calls.push({ method: args.spec.method, pending });
    return pending.promise;
  };

  const first = slice.grpcInvoke();
  await flush();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].method, "A");

  slice.selectGrpcMethod("/pkg.Svc/B");
  assert.equal(state.grpcBusy, null, "switching method must not leave the invoke button stuck");
  const second = slice.grpcInvoke();
  await flush();
  assert.equal(calls.length, 2);
  assert.equal(calls[1].method, "B");

  calls[1].pending.resolve({ responseJson: '{"method":"B"}', statusCode: "OK" });
  await second;
  calls[0].pending.resolve({ responseJson: '{"method":"A"}', statusCode: "OK" });
  await first;
  await flush();

  assert.equal(state.grpcResult.responseJson, '{"method":"B"}');
  assert.equal(state.grpcError, null);
  assert.equal(state.grpcBusy, null);
});

test("a gRPC invoke from the previous workspace cannot paint into the new project", async () => {
  let state;
  const runtime = { workspaceEpoch: 0, workspaceAbort: new AbortController() };
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const slice = createIntegrationsSlice({ set, get, runtime, mutate: () => {} });
  state = {
    ...slice,
    grpcSchema: { descriptorId: "old", files: [], services: [] },
    grpcMethodPath: "/pkg.Svc/A",
    grpcAddress: "127.0.0.1:50051",
    grpcMessage: "{}",
    grpcVerifyTls: true,
    grpcCaPem: "",
    grpcBusy: null,
    grpcError: null,
    grpcResult: null,
  };

  const pending = deferred();
  invokeHandler = (command) =>
    command === "grpc_invoke" ? pending.promise : Promise.resolve(null);

  const first = slice.grpcInvoke();
  await flush();
  assert.equal(state.grpcBusy, "invoke");

  runtime.workspaceEpoch += 1;
  set({ grpcBusy: null, grpcResult: null, grpcError: null });
  pending.resolve({ responseJson: '{"project":"old"}', statusCode: "OK" });
  await first;
  await flush();

  assert.equal(state.grpcResult, null);
  assert.equal(state.grpcError, null);
  assert.equal(state.grpcBusy, null);
});

test("only the newest gRPC reflection response may replace the schema", async () => {
  let state;
  const runtime = { workspaceEpoch: 0, workspaceAbort: new AbortController() };
  const set = (patch) => {
    state =
      typeof patch === "function"
        ? { ...state, ...patch(state) }
        : { ...state, ...patch };
  };
  const get = () => state;
  const slice = createIntegrationsSlice({ set, get, runtime, mutate: () => {} });
  state = {
    ...slice,
    grpcAddress: "127.0.0.1:50051",
    grpcVerifyTls: true,
    grpcCaPem: "",
    grpcBusy: null,
    grpcError: null,
    grpcResult: null,
  };

  const calls = [];
  invokeHandler = (command, args) => {
    if (command !== "grpc_reflect") return Promise.resolve(null);
    const pending = deferred();
    calls.push({ address: args.address, pending });
    return pending.promise;
  };
  const schema = (descriptorId, path) => ({
    descriptorId,
    files: [],
    services: [
      {
        name: "pkg.Svc",
        methods: [
          {
            name: "Call",
            path,
            inputType: "In",
            outputType: "Out",
            clientStreaming: false,
            serverStreaming: false,
          },
        ],
      },
    ],
  });

  state.grpcAddress = "old.example:50051";
  const first = slice.grpcReflect();
  await flush();
  state.grpcAddress = "new.example:50051";
  const second = slice.grpcReflect();
  await flush();

  calls[1].pending.resolve(schema("new", "/pkg.Svc/New"));
  await second;
  await flush();
  assert.equal(state.grpcSchema.descriptorId, "new");
  assert.equal(state.grpcMethodPath, "/pkg.Svc/New");

  calls[0].pending.resolve(schema("old", "/pkg.Svc/Old"));
  await first;
  await flush();
  assert.equal(state.grpcSchema.descriptorId, "new");
  assert.equal(state.grpcMethodPath, "/pkg.Svc/New");
  assert.equal(state.grpcBusy, null);
});
