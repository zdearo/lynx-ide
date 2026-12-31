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

// Scripts run, but nothing is fetched. Images are the way out to the network.
const POLICY =
  "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: https:; font-src data:";

/**
 * Runs before the bot's scripts and removes itself, so only it knows `key`: a link opens on a real
 * click, never because a script asked. `lynxAlive` says the page survived its first second.
 */
const bridge = (key: string) =>
  `(()=>{const send=parent.postMessage.bind(parent);document.currentScript.remove();addEventListener("click",(event)=>{const link=event.target.closest("a,area");if(!link)return;event.preventDefault();const url=link.getAttribute("href")||link.getAttribute("xlink:href");if(event.isTrusted&&url)send({lynxOpen:url,key:"${key}"},"*")},true);addEventListener("DOMContentLoaded",()=>{new ResizeObserver(()=>send({lynxHeight:document.body.scrollHeight},"*")).observe(document.body)});addEventListener("load",()=>setTimeout(()=>send({lynxAlive:true},"*"),1000))})()`;

export function widgetDocument(
  html: string,
  theme: string,
  key: string,
): string {
  // A meta refresh would take the frame to a remote page.
  const body = html.replace(/<meta\b/gi, "<x-meta");
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${POLICY}"><script>${bridge(key)}</script><style>:root{${theme}}html,body{margin:0;background:transparent;overflow:hidden}body{display:flow-root;color:var(--foreground);font:14px/1.45 system-ui,sans-serif}a{color:inherit;cursor:pointer}img{max-width:100%}*{box-sizing:border-box}@media (prefers-reduced-motion:reduce){*{animation:none!important;transition:none!important}}</style></head><body>${body}</body></html>`;
}

export function widgetTitle(html: string): string | undefined {
  return /<title>([^<]{1,120})<\/title>/i.exec(html)?.[1].trim() || undefined;
}
