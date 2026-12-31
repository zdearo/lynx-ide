import { useEffect, useRef, useState } from "react";

import {
  WIDGET_LIMIT,
  WIDGET_TOKENS,
  widgetDocument,
  widgetTitle,
} from "@/bots/generated-ui/widget-document";
import {
  froze,
  markAlive,
  markRunning,
  widgetId,
} from "@/bots/generated-ui/widget-guard";
import { Button } from "@/components/ui/button";
import { openLink } from "@/bots/open-link";
import { copy } from "@/ui-copy";

const MAX_HEIGHT = 600;

function theme(): string {
  if (typeof document === "undefined") return "";
  const style = getComputedStyle(document.documentElement);
  return [
    `color-scheme:${style.colorScheme || "dark"}`,
    ...WIDGET_TOKENS.map((name) => `${name}:${style.getPropertyValue(name)}`),
  ].join(";");
}

/**
 * HTML and scripts the bot wrote, in a frame of its own origin: it can't reach the app or fetch
 * anything. See `widget-guard.ts` for the one thing it can do to the app.
 */
export function BotWidget({ html }: { html: string }) {
  const [key] = useState(() => crypto.randomUUID());
  const [source] = useState(() => widgetDocument(html, theme(), key));
  const id = widgetId(html);
  const [paused, setPaused] = useState(() => froze(id));
  const [left, setLeft] = useState(false);
  const [height, setHeight] = useState(0);
  const frame = useRef<HTMLIFrameElement>(null);
  const loads = useRef(0);
  const tooLong = html.length > WIDGET_LIMIT;
  const shown = !paused && !left && !tooLong;

  useEffect(() => {
    if (!shown) return;
    function receive({ source: from, data }: MessageEvent) {
      if (!from || from !== frame.current?.contentWindow) return;
      if (typeof data?.lynxHeight === "number") {
        setHeight(Math.min(MAX_HEIGHT, Math.ceil(data.lynxHeight)));
      }
      if (data?.lynxAlive) markAlive(id);
      if (typeof data?.lynxOpen === "string" && data.key === key) {
        openLink(data.lynxOpen);
      }
    }
    window.addEventListener("message", receive);
    // Marked before the frame has had a chance to run anything.
    markRunning(id);
    return () => {
      window.removeEventListener("message", receive);
      markAlive(id);
    };
  }, [shown, id, key]);

  if (tooLong || left) {
    return (
      <p className="my-1.5 text-meta text-muted-foreground">
        {copy.bots.chat.uiInvalid}
      </p>
    );
  }
  if (paused) {
    return (
      <div className="my-1.5 flex items-center gap-2 text-meta text-muted-foreground">
        <span>{copy.bots.generatedUi.widgetPaused}</span>
        <Button size="sm" variant="secondary" onClick={() => setPaused(false)}>
          {copy.bots.generatedUi.widgetRun}
        </Button>
      </div>
    );
  }

  return (
    <iframe
      ref={frame}
      title={widgetTitle(html) ?? copy.bots.generatedUi.widget}
      sandbox="allow-scripts"
      srcDoc={source}
      // A second load means a script took the frame to another page.
      onLoad={() => {
        loads.current += 1;
        if (loads.current > 1) setLeft(true);
      }}
      style={{ height }}
      className="my-2.5 block w-full max-w-3xl border-0"
    />
  );
}
