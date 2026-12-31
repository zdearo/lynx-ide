/** Characters of HTML accepted for one widget. */
export const WIDGET_LIMIT = 40_000;

/** The theme tokens a widget can use as CSS variables. */
export const WIDGET_TOKENS = [
  "--foreground",
  "--muted-foreground",
  "--card",
  "--muted",
  "--border",
  "--agent",
  "--diff-added",
  "--diff-modified",
  "--diff-removed",
] as const;

// Only the script carrying the nonce runs: nothing the bot writes does. Images are the one way out.
const policy = (nonce: string) =>
  `default-src 'none'; script-src 'nonce-${nonce}'; style-src 'unsafe-inline'; img-src data: https:; font-src data:`;

// Tells the app the height and the link the person clicked; the frame never navigates.
const BRIDGE = `addEventListener("click",(event)=>{const link=event.target.closest("a,area");if(!link)return;event.preventDefault();const url=link.getAttribute("href")||link.getAttribute("xlink:href");if(event.isTrusted&&url)parent.postMessage({lynxOpen:url},"*")},true);new ResizeObserver(()=>parent.postMessage({lynxHeight:document.body.scrollHeight},"*")).observe(document.body);`;

export function widgetDocument(
  html: string,
  theme: string,
  nonce: string,
): string {
  // A meta refresh would take the frame to a remote page.
  const body = html.replace(/<meta\b/gi, "<x-meta");
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${policy(nonce)}"><style>:root{${theme}}html,body{margin:0;background:transparent;overflow:hidden}body{display:flow-root;color:var(--foreground);font:14px/1.45 system-ui,sans-serif}a{color:inherit;cursor:pointer}img{max-width:100%}*{box-sizing:border-box}@media (prefers-reduced-motion:reduce){*{animation:none!important;transition:none!important}}</style></head><body>${body}<script nonce="${nonce}">${BRIDGE}</script></body></html>`;
}

export function widgetTitle(html: string): string | undefined {
  return /<title>([^<]{1,120})<\/title>/i.exec(html)?.[1].trim() || undefined;
}
