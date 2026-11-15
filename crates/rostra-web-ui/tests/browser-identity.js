// Run against the built, import-free WASM artifact, not a crypto mock.
import assert from "node:assert/strict";
import { createPrivateKey, createPublicKey, verify, webcrypto } from "node:crypto";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const wasm = readFileSync(process.env.ROSTRA_BROWSER_IDENTITY_WASM ??
  new URL("../../../target/wasm32-unknown-unknown/release/rostra_browser_identity.wasm", import.meta.url));
const glue = readFileSync(process.env.ROSTRA_BROWSER_IDENTITY_JS ??
  new URL("../assets/browser-identity.js", import.meta.url), "utf8");
const module = await WebAssembly.compile(wasm);
assert.equal(WebAssembly.Module.imports(module).length, 0);
const endpoint = "A".repeat(52);

async function identity() {
  const { exports: runtime } = await WebAssembly.instantiate(module, {});
  function result(length) {
    const result = JSON.parse(new TextDecoder().decode(
      new Uint8Array(runtime.memory.buffer, runtime.identity_output(), length)));
    if (result.error) throw new Error(result.error);
    return result.ok;
  }
  function command(value) {
    const input = new TextEncoder().encode(JSON.stringify(value));
    const ptr = runtime.identity_input(input.length);
    assert.ok(ptr);
    new Uint8Array(runtime.memory.buffer, ptr, input.length).set(input);
    return result(runtime.identity_command());
  }
  command.binary = (event, content, now) => {
    command({ command: "prepare_event", event, now });
    const ptr = runtime.identity_event_input(content.length);
    if (!ptr) throw new Error("Incorrect content length");
    new Uint8Array(runtime.memory.buffer, ptr, content.length).set(content);
    return result(runtime.identity_sign_event());
  };
  return command;
}

test("binary WASM signing preserves the full existing 200MiB media boundary", async () => {
  const fixture = JSON.parse(readFileSync(process.env.ROSTRA_BROWSER_MEDIA_VECTOR ??
    new URL("../../rostra-browser-identity/tests/fixtures/media-signature.json", import.meta.url)));
  const command = await identity();
  command({ command: "generate", entropy: Array(32).fill(7) });
  const prefix = Buffer.concat([
    Buffer.from([0xa2, 0x61, 0x6d, 0x78, 24]), Buffer.from("application/octet-stream"),
    Buffer.from([0x61, 0x64, 0x9a]), Buffer.alloc(4),
  ]);
  prefix.writeUInt32BE(fixture.data_len, prefix.length - 4);
  const content = Buffer.alloc(prefix.length + fixture.data_len * 2);
  prefix.copy(content);
  content.fill(Buffer.from([0x18, 0xff]), prefix.length);
  assert.equal(content.length, fixture.event.content_len);
  assert.throws(() => command.binary(fixture.event, new Uint8Array(0), 1_700_000_000), /length/);
  const signed = command.binary(fixture.event, content, 1_700_000_000);
  assert.equal(signed.signature, fixture.signature);
});

test("WASM preserves raw-entropy Ed25519 identity and restores only authenticated ciphertext", async () => {
  const command = await identity();
  const entropy = Array(32).fill(7); // Public deterministic test vector, not a credential.
  const { id } = command({ command: "generate", entropy });
  const { phrase } = command({ command: "recover" });
  const imported = await identity();
  assert.equal(imported({ command: "import", phrase }).id, id);
  const nonce = "01".repeat(32);
  const origin = "https://example.test";
  const { signature } = command({ command: "authenticate", origin, nonce, endpoint });
  const privateKey = createPrivateKey({
    key: Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), Buffer.from(entropy)]),
    format: "der", type: "pkcs8",
  });
  assert.ok(verify(null, Buffer.from(`rostra-browser-auth-v1\n${origin}\n${id}\n${nonce}\n`),
    createPublicKey(privateKey), Buffer.from(signature, "hex")));
  const key = Array(32).fill(9);
  const generation = "ab".repeat(32);
  const { wrapped } = command({ command: "wrap", key, generation, nonce: Array(24).fill(3) });
  assert.equal(wrapped.ciphertext.length, 48);
  command({ command: "lock" });
  assert.throws(() => command({ command: "recover" }), /locked/);
  const nextPage = await identity();
  nextPage({ command: "unwrap", key, generation, id, wrapped, endpoint });
  assert.ok(nextPage({ command: "recover" }).phrase === phrase);
  wrapped.ciphertext[0] ^= 1;
  assert.throws(() => nextPage({ command: "unwrap", key, generation, id, wrapped, endpoint }), /unwrap/);
  assert.throws(() => nextPage({ command: "recover" }), /locked/);
});

function harness({ phrase, id, moduleFails = false, storageFails = false, restore }) {
  const requests = [];
  const values = new Map();
  if (restore) values.set("rostra.browser-identity.v1", JSON.stringify(restore));
  let connected;
  const connection = new Promise((resolve) => { connected = resolve; });
  let submit;
  let destination;
  const field = { value: phrase, removeAttribute() { delete this.name; } };
  const trust = { checked: false, addEventListener() {} };
  const status = { textContent: "" };
  const form = {
    dataset: {},
    querySelector(selector) {
      return {
        ".o-unlockScreen__mnemonic": field,
        ".o-unlockScreen__id": { value: id },
        "#trust-server": trust,
      }[selector] ?? null;
    },
    addEventListener(name, callback) { if (name === "submit") submit = callback; },
  };
  const document = {
    body: {},
    querySelector: (selector) => selector === ".o-unlockScreen__form" && !restore ? form : null,
    querySelectorAll: () => [],
    getElementById: () => status,
    addEventListener() {},
  };
  const generation = "ab".repeat(32);
  const key = Array(32).fill(9);
  const fetch = async (path, options) => {
    requests.push({ path, options });
    if (path.endsWith(".wasm")) {
      if (moduleFails) throw new Error("module unavailable");
      return { ok: true, arrayBuffer: async () => wasm };
    }
    const result = path.endsWith("/challenge") ?
      { nonce: "01".repeat(32), origin: "https://example.test", endpoint } :
      path.endsWith("/session") ? { id, generation, key: [...key], endpoint } : { id };
    return { ok: true, json: async () => result };
  };
  vm.runInNewContext(glue, {
    document, window: { isSecureContext: true, addEventListener() {} },
    location: { origin: "https://example.test", href: "https://example.test/following", protocol: "https:",
      assign: (url) => { destination = url; } },
    localStorage: {
      setItem(name, value) { if (storageFails) throw new Error("storage unavailable"); values.set(name, value); },
      getItem: (name) => values.get(name) ?? null,
      removeItem: (name) => values.delete(name),
    },
    MutationObserver: class { observe() {} },
    WebSocket: class {
      constructor() { this.sent = []; connected(this); }
      send(value) { this.sent.push(JSON.parse(value)); }
      close() { this.closed = true; }
    },
    TextEncoder, TextDecoder, Uint8Array, ArrayBuffer, WebAssembly, URL, crypto: webcrypto,
    fetch, clearTimeout() {}, console,
  });
  return { requests, values, field, status, connection, destination: () => destination,
    submit: () => submit({ preventDefault() {}, stopImmediatePropagation() {} }) };
}

test("restored signing accepts one paired binary frame and rejects malformed framing", async () => {
  const command = await identity();
  const { id } = command({ command: "generate", entropy: Array(32).fill(7) });
  const { wrapped } = command({ command: "wrap", key: Array(32).fill(9),
    generation: "ab".repeat(32), nonce: Array(24).fill(3) });
  const event = {
    author: id, version: 0, flags: 0, kind: 0, timestamp: Math.floor(Date.now() / 1000),
    content_len: 0, content_hash: "A".repeat(52), key_aux: "A".repeat(22),
    parent_prev: null, parent_aux: null,
  };
  const header = JSON.stringify({ number: 1, request: { type: "event", event }, content_len: 0 });
  for (const mode of ["valid", "unexpected", "repeated", "truncated"]) {
    const ui = harness({ id, restore: wrapped });
    const socket = await ui.connection;
    socket.onmessage({ data: '{"ready":true}' });
    if (mode !== "unexpected") socket.onmessage({ data: header });
    if (mode === "repeated") socket.onmessage({ data: header });
    else socket.onmessage({ data: new ArrayBuffer(mode === "truncated" ? 1 : 0) });
    if (mode === "valid") {
      assert.equal(socket.sent.length, 1);
      assert.equal(socket.sent[0].number, 1);
      assert.match(socket.sent[0].signature, /^[0-9a-f]{128}$/);
      socket.onmessage({ data: new ArrayBuffer(0) });
      assert.equal(socket.sent.length, 1, "repeated binary cannot sign again");
    } else {
      assert.equal(socket.sent.length, 0);
    }
    assert.equal(socket.closed, true);
  }
});

test("default login sends proof only, stores ciphertext only, and navigates normally", async () => {
  const command = await identity();
  const { id } = command({ command: "generate", entropy: Array(32).fill(7) });
  const { phrase } = command({ command: "recover" });
  const ui = harness({ phrase, id });
  await ui.submit();
  assert.equal(ui.field.name, undefined);
  assert.equal(ui.field.value, "");
  assert.equal(ui.destination(), "https://example.test/");
  assert.deepEqual(ui.requests.map(({ path }) => path), [
    "/assets/browser-identity.wasm", "/identity/challenge", "/identity/prove", "/identity/session",
  ]);
  assert.ok(!JSON.stringify(ui.requests).includes(phrase));
  assert.equal(ui.values.size, 1);
  const stored = JSON.parse([...ui.values.values()][0]);
  assert.equal(stored.ciphertext.length, 48);
  assert.equal(stored.key, undefined);
  assert.ok(!JSON.stringify(stored).includes(phrase));
});

test("module or storage failure cannot cause default secret upload", async () => {
  const command = await identity();
  const { id } = command({ command: "generate", entropy: Array(32).fill(7) });
  const { phrase } = command({ command: "recover" });
  for (const failure of [{ moduleFails: true }, { storageFails: true }]) {
    const ui = harness({ phrase, id, ...failure });
    await ui.submit();
    assert.equal(ui.field.name, undefined);
    assert.equal(ui.destination(), undefined);
    assert.equal(ui.values.size, 0);
    assert.ok(ui.requests.every(({ path }) => path.endsWith(".wasm")));
    assert.ok(!JSON.stringify(ui.requests).includes(phrase));
    assert.match(ui.status.textContent, /No identity secret/);
  }
});
