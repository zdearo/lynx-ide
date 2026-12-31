import { useEffect, useRef, useState } from "react";

import {
  WIDGET_LIMIT,
  WIDGET_TOKENS,
  widgetDocument,
  widgetTitle,
} from "@/bots/generated-ui/widget-document";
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
 * HTML the bot wrote, in a frame of its own origin: it can't reach the app, and the only script that
 * runs is the one reporting the height and the clicked link.
 */
export function BotWidget({ html }: { html: string }) {
  const [source] = useState(() =>
    widgetDocument(html, theme(), crypto.randomUUID()),
  );
  const [height, setHeight] = useState(0);
  const frame = useRef<HTMLIFrameElement>(null);

  useEffect(() => {
    function receive({ source: from, data }: MessageEvent) {
      if (!from || from !== frame.current?.contentWindow) return;
      if (typeof data?.lynxHeight === "number") {
        setHeight(Math.min(MAX_HEIGHT, Math.ceil(data.lynxHeight)));
      }
      if (typeof data?.lynxOpen === "string") openLink(data.lynxOpen);
    }
    window.addEventListener("message", receive);
    return () => window.removeEventListener("message", receive);
  }, []);

  if (html.length > WIDGET_LIMIT) {
    return (
      <p className="my-1.5 text-meta text-muted-foreground">
        {copy.bots.chat.uiInvalid}
      </p>
    );
  }

  return (
    <iframe
      ref={frame}
      title={widgetTitle(html) ?? copy.bots.generatedUi.widget}
      sandbox="allow-scripts"
      srcDoc={source}
      style={{ height }}
      className="my-2.5 block w-full max-w-3xl border-0"
    />
  );
}
