// First-party storage/network glue. Identity derivation, wrapping, and signing
// stay in the import-free Rust/WASM module. No credential-upload fallback.
(() => {
  "use strict";
  const storageKey = "rostra.browser-identity.v1";
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  let runtime;
  let loading;
  let socket;
  let generation;
  let ready = false;
  let stopped = false;
  let retry;

  function status(message) {
    let node = document.getElementById("identity-status");
    if (!node) {
      node = document.createElement("p");
      node.id = "identity-status";
      node.setAttribute("role", "status");
      node.setAttribute("aria-live", "polite");
      document.body.prepend(node);
    }
    node.textContent = message;
  }

  async function load() {
    if (!loading) loading = (async () => {
      if (!window.isSecureContext) throw new Error("Browser signing requires HTTPS or loopback access.");
      const response = await fetch("/assets/browser-identity.wasm", { credentials: "same-origin" });
      if (!response.ok) throw new Error("Browser signing module is unavailable.");
      const module = await WebAssembly.compile(await response.arrayBuffer());
      if (WebAssembly.Module.imports(module).length) throw new Error("Unexpected signing module imports.");
      runtime = (await WebAssembly.instantiate(module, {})).exports;
    })();
    await loading;
  }

  function command(value) {
    const input = encoder.encode(JSON.stringify(value));
    const pointer = runtime.identity_input(input.length);
    if (!pointer) throw new Error("Signing request is too large.");
    new Uint8Array(runtime.memory.buffer, pointer, input.length).set(input);
    input.fill(0);
    return result(runtime.identity_command());
  }

  function result(length) {
    const bytes = new Uint8Array(runtime.memory.buffer, runtime.identity_output(), length);
    const result = JSON.parse(decoder.decode(bytes));
    bytes.fill(0);
    if (result.error) throw new Error(result.error);
    return result.ok;
  }

  function random(length) {
    return Array.from(crypto.getRandomValues(new Uint8Array(length)));
  }

  async function post(path, body) {
    const response = await fetch(path, {
      method: "POST", credentials: "same-origin", cache: "no-store",
      headers: { "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (!response.ok) {
      const error = new Error("Browser session unavailable. Import your recovery phrase to sign in again.");
      error.expired = response.status === 403;
      throw error;
    }
    return response.json();
  }

  function lock() {
    stopped = true;
    ready = false;
    clearTimeout(retry);
    if (socket) { socket.onclose = null; socket.close(); socket = null; }
    if (runtime) command({ command: "lock" });
    const recovery = document.querySelector("[data-browser-recovery]");
    if (recovery) recovery.value = "";
  }

  // Never delete a new account's ciphertext from an old document.
  function forget(expectedGeneration) {
    try {
      const stored = JSON.parse(localStorage.getItem(storageKey));
      if (stored && (!expectedGeneration || stored.generation === expectedGeneration)) {
        localStorage.removeItem(storageKey);
      }
    } catch { /* Unavailable storage already fails restoration closed. */ }
  }

  function recovery() {
    const field = document.querySelector("[data-browser-recovery]");
    if (field && ready) field.value = command({ command: "recover" }).phrase;
    if (ready) {
      for (const link of document.querySelectorAll('a[href="/messages"], a[href="/settings/messages"]')) {
        link.removeAttribute("href");
        link.setAttribute("aria-disabled", "true");
        link.title = "Private messages require server-trusted sign-in.";
      }
    }
  }

  function connect() {
    const url = new URL("/identity/socket", location.href);
    url.protocol = location.protocol === "https:" ? "wss:" : "ws:";
    const connection = new WebSocket(url);
    socket = connection;
    connection.binaryType = "arraybuffer";
    let pending;
    let lastNumber = 0;
    connection.onmessage = (event) => {
      try {
        if (typeof event.data !== "string") {
          if (!pending || !(event.data instanceof ArrayBuffer) ||
              event.data.byteLength !== pending.content_len) throw new Error("Unexpected event content.");
          command({ command: "prepare_event", event: pending.request.event, now: pending.now });
          const pointer = runtime.identity_event_input(event.data.byteLength);
          if (!pointer) throw new Error("Invalid event content size.");
          new Uint8Array(runtime.memory.buffer, pointer, event.data.byteLength).set(new Uint8Array(event.data));
          const signed = result(runtime.identity_sign_event());
          connection.send(JSON.stringify({ number: pending.number, signature: signed.signature }));
          pending = undefined;
          return;
        }
        if (pending) throw new Error("Event content frame is missing.");
        const message = JSON.parse(event.data);
        if (message.ready === true) {
          if (ready) throw new Error("Repeated signing handshake.");
          ready = true;
          status("Browser signing is ready. Private messages require server-trusted sign-in.");
          recovery();
          return;
        }
        if (!ready || !Number.isSafeInteger(message.number) || message.number <= lastNumber) throw new Error("Invalid signing request.");
        lastNumber = message.number;
        const now = Math.floor(Date.now() / 1000);
        if (message.request?.type === "event") {
          if (!Number.isSafeInteger(message.content_len) || message.content_len < 0 ||
              message.content_len > 400 * 1024 * 1024 + 1024 ||
              message.request.event.content_len !== message.content_len) throw new Error("Invalid event content size.");
          pending = { ...message, now };
          return;
        }
        const signed = command({ command: "sign", request: message.request, now });
        connection.send(JSON.stringify({ number: message.number, signature: signed.signature }));
      } catch {
        // Reject rather than returning a signature for an unsupported proposal.
        connection.close();
        status("A signing request was rejected. Retrying the connection.");
      }
    };
    connection.onclose = () => {
      ready = false;
      if (!stopped) {
        status("Browser signing disconnected. Reconnecting…");
        retry = setTimeout(restore, 1500);
      }
    };
  }

  async function restore() {
    try {
      const text = localStorage.getItem(storageKey);
      if (!text) return;
      const wrapped = JSON.parse(text);
      generation = wrapped.generation;
      status("Restoring browser signing…");
      const session = await post("/identity/session");
      await load();
      command({ command: "unwrap", ...session, wrapped });
      session.key.fill(0);
      stopped = false;
      connect();
    } catch (error) {
      lock();
      // A transient network failure is not evidence of expiry.
      if (error.expired) forget(generation);
      status(`${error.message} No identity secret has been sent to the server.`);
    }
  }

  const form = document.querySelector(".o-unlockScreen__form");
  if (form) {
    const phrase = form.querySelector(".o-unlockScreen__mnemonic");
    const id = form.querySelector(".o-unlockScreen__id");
    const trust = form.querySelector("#trust-server");
    const trusted = () => form.dataset.serverTrusted === "true" || trust?.checked === true;
    const updateTrust = () => {
      if (trusted()) phrase.name = "password";
      else phrase.removeAttribute("name");
    };
    updateTrust();
    trust?.addEventListener("change", updateTrust);
    form.querySelector(".o-unlockScreen__generateButton")?.addEventListener("click", async () => {
      try {
        await load();
        id.value = command({ command: "generate", entropy: random(32) }).id;
        phrase.value = command({ command: "recover" }).phrase;
        status("Save the recovery phrase in your password manager before signing in.");
      } catch (error) { status(error.message); }
    });
    form.addEventListener("submit", async (event) => {
      updateTrust();
      if (trusted() || !phrase.value.trim()) {
        lock();
        forget();
        return; // Explicit server-trusted or ordinary read-only HTTP login.
      }
      event.preventDefault();
      event.stopImmediatePropagation();
      try {
        await load();
        const imported = command({ command: "import", phrase: phrase.value.trim() });
        if (id.value.trim() && id.value.trim() !== imported.id) throw new Error("Identity does not match the recovery phrase.");
        // Check storage before authenticating, without ever writing plaintext.
        const probe = `${storageKey}.probe`;
        localStorage.setItem(probe, "1");
        localStorage.removeItem(probe);
        const challenge = await post("/identity/challenge", { id: imported.id });
        const proof = command({ command: "authenticate", ...challenge });
        await post("/identity/prove", proof);
        const session = await post("/identity/session");
        if (session.id !== imported.id) throw new Error("The signed-in account changed. Sign in again.");
        const wrapped = command({ command: "wrap", key: session.key, generation: session.generation, nonce: random(24) }).wrapped;
        session.key.fill(0);
        localStorage.setItem(storageKey, JSON.stringify(wrapped));
        phrase.value = "";
        lock();
        const target = new URL(form.querySelector("[name=redirect]")?.value || "/", location.origin);
        location.assign(target.origin === location.origin ? target.href : "/");
      } catch (error) {
        lock();
        status(`${error.message} No identity secret has been sent to the server.`);
      }
    }, true);
  } else {
    restore();
  }

  document.addEventListener("submit", (event) => {
    if (new URL(event.target.action, location.href).pathname === "/unlock/logout") {
      lock();
      forget(generation);
    }
  }, true);
  window.addEventListener("storage", (event) => {
    if (event.key === storageKey || event.key === null) {
      lock();
      // The cookie is shared too; render the new session instead of signing
      // from an old account's page.
      if (!form) location.reload();
    }
  });
  window.addEventListener("pagehide", lock);
  window.addEventListener("pageshow", (event) => {
    if (event.persisted && !form) restore();
  });
  // Settings fragments may arrive through Alpine AJAX after signing is ready.
  new MutationObserver(recovery).observe(document.body, { childList: true, subtree: true });
})();
