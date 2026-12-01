// Minimal W3C WebDriver client for tauri-driver, plus the few page helpers the scenarios share.
const ELEMENT_KEY = "element-6066-11e4-a52e-4f735466cecf";

export class AppSession {
  constructor(base) {
    this.base = base;
    this.sid = null;
  }

  async #call(method, path, body) {
    const response = await fetch(`${this.base}${path}`, {
      method,
      headers: { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const json = await response.json().catch(() => ({}));
    if (!response.ok)
      throw new Error(
        `${method} ${path}: ${json.value?.message ?? response.status}`,
      );
    return json.value;
  }

  async open(application) {
    const value = await this.#call("POST", "/session", {
      capabilities: { alwaysMatch: { "tauri:options": { application } } },
    });
    this.sid = value.sessionId;
  }

  close() {
    const sid = this.sid;
    this.sid = null;
    return sid ? this.#call("DELETE", `/session/${sid}`) : null;
  }

  run(script, ...args) {
    return this.#call("POST", `/session/${this.sid}/execute/sync`, {
      script,
      args,
    });
  }

  refresh() {
    return this.#call("POST", `/session/${this.sid}/refresh`, {});
  }

  // Calls a Tauri command from inside the webview, the way the screen does.
  async ipc(cmd, args = {}) {
    const result = await this.#call(
      "POST",
      `/session/${this.sid}/execute/async`,
      {
        script: `const [cmd, args, done] = arguments;
        window.__TAURI_INTERNALS__.invoke(cmd, args).then(
          (value) => done({ ok: true, value }),
          (error) => done({ ok: false, error: typeof error === 'string' ? error : JSON.stringify(error) }));`,
        args: [cmd, args],
      },
    );
    if (!result.ok) throw new Error(`${cmd}: ${result.error}`);
    return result.value;
  }

  // A real key chord, e.g. "Control+Shift+T" (letters are sent upper-case while Shift is held).
  async press(chord) {
    const parts = chord.split("+");
    const modifiers = parts.slice(0, -1).map((name) => MODIFIERS[name] ?? name);
    const last = parts.at(-1);
    const key =
      KEYS[last] ??
      (modifiers.includes(MODIFIERS.Shift) ? last.toUpperCase() : last);
    const actions = [
      ...modifiers.map((value) => ({ type: "keyDown", value })),
      { type: "keyDown", value: key },
      { type: "keyUp", value: key },
      ...[...modifiers].reverse().map((value) => ({ type: "keyUp", value })),
    ];
    await this.#call("POST", `/session/${this.sid}/actions`, {
      actions: [{ type: "key", id: "keyboard", actions }],
    });
    await this.#call("DELETE", `/session/${this.sid}/actions`);
  }

  // Types text into the focused element.
  async type(text) {
    const actions = [...text].flatMap((value) => [
      { type: "keyDown", value },
      { type: "keyUp", value },
    ]);
    await this.#call("POST", `/session/${this.sid}/actions`, {
      actions: [{ type: "key", id: "keyboard", actions }],
    });
    await this.#call("DELETE", `/session/${this.sid}/actions`);
  }

  // The first visible element of `selector` whose accessible name (aria-label, else text) matches `pattern`.
  async find(selector, pattern) {
    const element = await this.run(
      `const [selector, source] = arguments;
       const re = new RegExp(source);
       const name = (el) => el.getAttribute('aria-label') ?? el.textContent ?? '';
       return [...document.querySelectorAll(selector)].find(
         (el) => el.getClientRects().length > 0 && re.test(name(el).trim())) ?? null;`,
      selector,
      pattern.source,
    );
    return element ? element[ELEMENT_KEY] : null;
  }

  button = (pattern) => this.find("button, [role=button]", pattern);

  async click(element) {
    await this.#call(
      "POST",
      `/session/${this.sid}/element/${element}/click`,
      {},
    );
  }

  async rightClick(element) {
    await this.#call("POST", `/session/${this.sid}/actions`, {
      actions: [
        {
          type: "pointer",
          id: "mouse",
          parameters: { pointerType: "mouse" },
          actions: [
            {
              type: "pointerMove",
              origin: { [ELEMENT_KEY]: element },
              x: 0,
              y: 0,
            },
            { type: "pointerDown", button: 2 },
            { type: "pointerUp", button: 2 },
          ],
        },
      ],
    });
    await this.#call("DELETE", `/session/${this.sid}/actions`);
  }

  async clickButton(pattern, timeoutMs = 5000) {
    const element = await this.waitFor(
      () => this.button(pattern),
      timeoutMs,
      `button ${pattern}`,
    );
    await this.click(element);
  }

  async waitFor(probe, timeoutMs, label) {
    const until = Date.now() + timeoutMs;
    for (;;) {
      const value = await probe();
      if (value) return value;
      if (Date.now() > until) throw new Error(`timed out waiting for ${label}`);
      await sleep(100);
    }
  }
}

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const MODIFIERS = { Control: "", Shift: "", Alt: "", Meta: "" };
const KEYS = {
  Enter: "",
  Escape: "",
  ArrowDown: "",
  ArrowUp: "",
  Comma: ",",
};
