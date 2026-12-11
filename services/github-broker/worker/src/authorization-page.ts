import { isSecret, requireValue, response, secret } from "./protocol";

// The logo is inlined from assets/logo.svg so the callback never loads subresources.
const logo = `<svg aria-hidden="true" viewBox="0 0 512 512">
  <rect width="512" height="512" rx="112" fill="#f0974b"/>
  <mask id="lynx-cuts">
    <rect width="512" height="512" fill="#fff"/>
    <g stroke="#000" stroke-width="12" stroke-linecap="round">
      <path d="M122 118 174 90"/><path d="M390 118 338 90"/>
    </g>
    <path d="M236 384h40l-20 22z" fill="#000" stroke="#000" stroke-width="8" stroke-linejoin="round"/>
  </mask>
  <g transform="translate(46 43.6) scale(.82)">
    <path mask="url(#lynx-cuts)" fill="#0f0f0f" stroke="#0f0f0f" stroke-width="14" stroke-linejoin="round" d="M256 200 214 178 140 62 112 238 62 320 128 342 114 404 256 456 398 404 384 342 450 320 400 238 372 62 298 178Z"/>
    <g fill="#fafafa" stroke="#fafafa" stroke-width="8" stroke-linejoin="round">
      <path d="M150 290 226 320 190 336Z"/><path d="M362 290 286 320 322 336Z"/>
    </g>
  </g>
</svg>`;

// The dark surfaces match the Lynx desktop theme. This page has no third-party assets.
const style = `
  :root {
    color-scheme: dark;
    --background: #0f0f0f;
    --card: #171717;
    --sidebar: #121212;
    --border: #2d2d2d;
    --text: #fafafa;
    --muted: #b5b5b5;
    --lynx: #f0974b;
    --success: #85d6ac;
    font: 14px/1.55 ui-sans-serif, system-ui, sans-serif;
    background: var(--background);
    color: var(--text);
  }
  *, *::before, *::after { box-sizing: border-box; }
  body {
    min-block-size: 100vh;
    min-block-size: 100dvh;
    display: grid;
    place-items: center;
    padding: clamp(12px, 4vw, 36px);
    margin: 0;
  }
  main {
    width: min(100%, 530px);
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 12px;
    overflow: hidden;
    box-shadow: 0 14px 46px #0005;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    padding: 15px clamp(18px, 5vw, 30px);
    background: var(--sidebar);
    border-bottom: 1px solid var(--border);
  }
  .brand { display: flex; gap: 9px; align-items: center; font-weight: 700; font-size: 16px; }
  .brand svg { width: 25px; height: 25px; flex: none; }
  .product {
    color: var(--muted);
    font-size: 12px;
    border: 1px solid var(--border);
    padding: 2px 8px;
    border-radius: 5px;
  }
  .body { padding: clamp(18px, 5vw, 30px); }
  h1 { margin: 0 0 8px; font-size: clamp(22px, 6vw, 27px); line-height: 1.2; letter-spacing: -.025em; }
  p { margin: 0; }
  .description, .notice { color: var(--muted); }
  .proof {
    margin-top: 24px;
    padding: 12px 14px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--sidebar);
  }
  #code-label {
    display: block;
    margin-bottom: 4px;
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
  }
  #verification {
    display: block;
    border-radius: 4px;
    font: 500 clamp(12px, 3.2vw, 14px)/1.45 ui-monospace, monospace;
    overflow-wrap: anywhere;
    user-select: all;
  }
  .actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 12px;
    margin-top: 14px;
  }
  button {
    display: inline-flex;
    min-height: 39px;
    align-items: center;
    justify-content: center;
    gap: 7px;
    padding: 6px 12px;
    background: var(--text);
    color: var(--background);
    border: 1px solid transparent;
    border-radius: 7px;
    font: inherit;
    font-weight: 650;
    cursor: pointer;
  }
  button:hover { background: #dedede; }
  button:focus-visible, #verification:focus-visible { outline: 2px solid var(--lynx); outline-offset: 3px; }
  button[hidden], .check-icon { display: none; }
  button[data-copied] { background: #1a3025; border-color: #325340; color: var(--success); }
  button[data-copied] .copy-icon { display: none; }
  button[data-copied] .check-icon { display: block; }
  button svg, .notice svg { width: 16px; height: 16px; flex: none; }
  #copy-status { color: var(--muted); font-size: 13px; }
  #copy-status[data-copied] { color: var(--success); }
  .notice {
    display: flex;
    align-items: flex-start;
    gap: 7px;
    margin-top: 22px;
    padding-top: 14px;
    border-top: 1px solid var(--border);
    font-size: 12px;
  }
  .notice svg { margin-top: 1px; }
`;

const script = `
  const button = document.getElementById("copy-code");
  const label = document.getElementById("copy-label");
  const code = document.getElementById("verification");
  const status = document.getElementById("copy-status");
  button.hidden = false;
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.dataset.copied = "";
      status.dataset.copied = "";
      label.textContent = "Copied";
      status.textContent = "Paste the code in Lynx to finish.";
    } catch {
      delete button.dataset.copied;
      delete status.dataset.copied;
      label.textContent = "Copy code";
      code.focus();
      const selection = window.getSelection();
      if (selection) {
        const range = document.createRange();
        range.selectNodeContents(code);
        selection.removeAllRanges();
        selection.addRange(range);
      }
      status.textContent = "Copy the selected code manually, then paste it in Lynx.";
    }
  });
`;

export function authorizationPage(code: string): Response {
  // Only the broker's opaque code is interpolated, never an OAuth param or GitHub token.
  requireValue(isSecret(code), 500);
  const nonce = secret();
  const page = response(`<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>Connect GitHub to Lynx</title>
    <style nonce="${nonce}">${style}</style>
  </head>
  <body>
    <main aria-labelledby="title">
      <header>
        <span class="brand">${logo} Lynx</span>
        <span class="product">GitHub connection</span>
      </header>
      <div class="body">
        <h1 id="title">Finish connecting GitHub</h1>
        <p class="description">Copy this one-time code and paste it into the GitHub connection window in Lynx.</p>
        <div class="proof">
          <span id="code-label">One-time code</span>
          <code id="verification" tabindex="0" aria-labelledby="code-label">${code}</code>
        </div>
        <div class="actions">
          <button id="copy-code" type="button" hidden>
            <svg class="copy-icon" aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="9" y="9" width="11" height="11" rx="2"/><path d="M15 9V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h3"/></svg>
            <svg class="check-icon" aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12 4 4L19 6"/></svg>
            <span id="copy-label">Copy code</span>
          </button>
          <p id="copy-status" role="status"></p>
        </div>
        <p class="notice">
          <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><rect x="5" y="10" width="14" height="10" rx="2"/><path d="M8 10V7a4 4 0 0 1 8 0v3m-4 4v2"/></svg>
          <span>Do not share this code. You can close this tab once connected.</span>
        </p>
      </div>
    </main>
    <script nonce="${nonce}">${script}</script>
  </body>
</html>`);
  page.headers.set(
    "content-security-policy",
    `default-src 'none'; script-src 'nonce-${nonce}'; style-src 'nonce-${nonce}'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'`,
  );
  return page;
}
