import { useState } from "react";

import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { commands } from "@/bindings";

import {
  Dialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import type { NavigationViewId } from "./navigation-store";

const files = import.meta.glob<string>("../../docs/{pt,en}/*/*.md", {
  query: "?raw",
  import: "default",
  eager: true,
});
const pages = Object.entries(files).map(([path, source]) => {
  const key = path.slice("../../docs/".length, -3);
  const body = source.replace(/^---\r?\n[\s\S]*?\r?\n---\s*/, "");
  return { key, body, title: body.split("\n")[0].replace(/^# /, "") };
});
function normalize(text: string) {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}
const start: Record<NavigationViewId, string> = {
  inbox: "agents/overview",
  projects: "getting-started/first-project",
  browsers: "workspace/browser",
  bots: "bots/overview",
  preview: "remote/ssh",
};
export default function HelpCenter({
  onOpenChange,
  view,
  bot = false,
}: {
  onOpenChange: (open: boolean) => void;
  view: NavigationViewId;
  /** A bot's chat is on screen, so help starts at the bots. */
  bot?: boolean;
}) {
  const [lang, setLang] = useState(
    navigator.language.startsWith("pt") ? "pt" : "en",
  );
  const [query, setQuery] = useState("");
  const [slug, setSlug] = useState(bot ? "bots/overview" : start[view]);
  const page = pages.find((p) => p.key === lang + "/" + slug);
  const pt = lang === "pt";
  function navigate(href: string) {
    const url = new URL(
      href,
      "https://lynx.zdearo.dev/" + lang + "/" + slug + ".md",
    );
    if (
      url.origin === "https://lynx.zdearo.dev" &&
      url.pathname.startsWith("/" + lang + "/") &&
      url.pathname.endsWith(".md")
    ) {
      setSlug(url.pathname.slice(4, -3));
      setQuery("");
    } else if (url.protocol === "https:") void commands.openLink(url.href);
  }
  return (
    <Dialog open onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-4xl">
        <DialogTitle>{pt ? "Ajuda do Lynx" : "Lynx Help"}</DialogTitle>
        <DialogDescription className="sr-only">
          {pt ? "Guias offline" : "Offline guides"}
        </DialogDescription>
        <div className="flex gap-2">
          <Input
            placeholder={pt ? "Buscar nos guias" : "Search guides"}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <Button variant="outline" onClick={() => setLang(pt ? "en" : "pt")}>
            {pt ? "EN" : "PT"}
          </Button>
        </div>
        <div className="grid h-[60vh] grid-cols-[minmax(8rem,30%)_1fr] gap-4">
          <div className="overflow-auto">
            {pages
              .filter(
                (p) =>
                  p.key.startsWith(lang + "/") &&
                  normalize(p.body).includes(normalize(query)),
              )
              .map((p) => (
                <button
                  type="button"
                  className="block w-full rounded-md px-2 py-1.5 text-left text-sm hover:bg-muted aria-current:bg-muted"
                  key={p.key}
                  aria-current={p === page ? "page" : undefined}
                  onClick={() => setSlug(p.key.slice(3))}
                >
                  {p.title}
                </button>
              ))}
          </div>
          <article
            key={page?.key}
            className="overflow-auto pr-3 text-sm leading-relaxed [&_h1]:text-xl [&_h2]:mt-5 [&_h2]:text-base [&_h3]:mt-4 [&_h1]:font-semibold [&_h2]:font-semibold [&_h3]:font-semibold [&_p]:my-3 [&_li]:ml-5 [&_ul]:list-disc [&_ol]:list-decimal [&_code]:bg-muted [&_pre]:overflow-auto [&_td]:border [&_td]:p-2"
          >
            <Markdown
              remarkPlugins={[remarkGfm]}
              components={{
                a: ({ href, children }) => (
                  <button
                    className="text-left underline"
                    onClick={() => href && navigate(href)}
                  >
                    {children}
                  </button>
                ),
              }}
            >
              {page?.body}
            </Markdown>
            <Button
              variant="link"
              onClick={() =>
                void commands.openLink(
                  "https://lynx.zdearo.dev/" +
                    (pt ? "" : "en/") +
                    "docs/" +
                    slug,
                )
              }
            >
              {pt ? "Abrir na web" : "Open on web"}
            </Button>
          </article>
        </div>
      </DialogContent>
    </Dialog>
  );
}
