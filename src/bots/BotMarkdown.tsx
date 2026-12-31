import { memo } from "react";
import Markdown, { defaultUrlTransform, type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { toast } from "sonner";

import { commands } from "@/bindings";
import { CodeBlock } from "@/bots/CodeBlock";
import { withPieces } from "@/bots/reply-pieces";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

/** Opens a link in the browser, so the app's own window stays where it is. */
function openLink(url: string) {
  unwrap(commands.openLink(url)).catch((error: unknown) =>
    toast.error(copy.bots.chat.linkFailed, {
      description: errorMessage(error),
    }),
  );
}

// Every element gets our own look. An https link opens in the browser; the app's window never navigates.
const COMPONENTS: Components = {
  p: ({ children }) => (
    <p className="my-1.5 first:mt-0 last:mb-0">{children}</p>
  ),
  ul: ({ children }) => (
    <ul className="my-1.5 list-disc pl-5 marker:text-muted-foreground">
      {children}
    </ul>
  ),
  ol: ({ children }) => (
    <ol className="my-1.5 list-decimal pl-5 marker:text-muted-foreground">
      {children}
    </ol>
  ),
  li: ({ children }) => <li className="my-0.5">{children}</li>,
  h1: ({ children }) => (
    <p className="mt-3 mb-1 font-medium first:mt-0">{children}</p>
  ),
  h2: ({ children }) => (
    <p className="mt-3 mb-1 font-medium first:mt-0">{children}</p>
  ),
  h3: ({ children }) => (
    <p className="mt-3 mb-1 font-medium first:mt-0">{children}</p>
  ),
  blockquote: ({ children }) => (
    <blockquote className="my-1.5 border-l-2 border-border pl-3 text-muted-foreground">
      {children}
    </blockquote>
  ),
  pre: ({ children }) => <CodeBlock>{children}</CodeBlock>,
  code: ({ children }) => (
    <code className="rounded-sm bg-muted px-1 py-0.5 font-mono text-meta [pre_&]:bg-transparent [pre_&]:p-0">
      {children}
    </code>
  ),
  a: ({ children, href }) =>
    href?.startsWith("https://") ? (
      <a
        href={href}
        className="underline underline-offset-2"
        onClick={(event) => {
          event.preventDefault();
          openLink(href);
        }}
      >
        {children}
      </a>
    ) : (
      <span className="underline underline-offset-2" title={href}>
        {children}
      </span>
    ),
  img: ({ alt }) => <span>{alt}</span>,
  table: ({ children }) => (
    <div className="my-2 overflow-x-auto">
      <table className="w-full border-collapse text-meta">{children}</table>
    </div>
  ),
  th: ({ children }) => (
    <th className="border-b border-border px-2 py-1 text-left font-medium">
      {children}
    </th>
  ),
  td: ({ children }) => (
    <td className="border-b border-border px-2 py-1">{children}</td>
  ),
};

/** A bot's words, as Markdown. Raw HTML in them is left out, so nothing in a reply can run. */
export function BotMarkdown({ children }: { children: string }) {
  return (
    <Markdown remarkPlugins={[remarkGfm]} components={COMPONENTS}>
      {children}
    </Markdown>
  );
}

const CHAT_COMPONENTS: Components = {
  ...COMPONENTS,
  p: ({ children }) => <p className="my-3 first:mt-0 last:mb-0">{children}</p>,
  ul: ({ children }) => (
    <ul className="my-3 list-disc space-y-1 pl-5 marker:text-muted-foreground first:mt-0 last:mb-0">
      {children}
    </ul>
  ),
  ol: ({ children }) => (
    <ol className="my-3 list-decimal space-y-1 pl-5 marker:text-muted-foreground first:mt-0 last:mb-0">
      {children}
    </ol>
  ),
  li: ({ children }) => <li>{children}</li>,
  h1: ({ children }) => (
    <h2 className="mt-5 mb-2 text-base leading-snug font-semibold first:mt-0">
      {children}
    </h2>
  ),
  h2: ({ children }) => (
    <h2 className="mt-5 mb-2 text-base leading-snug font-semibold first:mt-0">
      {children}
    </h2>
  ),
  h3: ({ children }) => (
    <h3 className="mt-4 mb-1.5 leading-snug font-semibold first:mt-0">
      {children}
    </h3>
  ),
  strong: ({ children }) => (
    <strong className="font-semibold">{children}</strong>
  ),
  hr: () => <hr className="my-4" />,
  blockquote: ({ children }) => (
    <blockquote className="my-3 border-l border-border pl-3 text-muted-foreground">
      {children}
    </blockquote>
  ),
  table: ({ children }) => (
    <div className="my-3 overflow-x-auto rounded-lg bg-muted/40">
      <table className="w-full border-collapse text-meta">{children}</table>
    </div>
  ),
  th: ({ children }) => (
    <th className="border-b border-border bg-muted/50 px-3 py-2 text-left font-medium">
      {children}
    </th>
  ),
  tbody: ({ children }) => (
    <tbody className="divide-y divide-border/70">{children}</tbody>
  ),
  td: ({ children }) => <td className="px-3 py-2">{children}</td>,
};

/**
 * A chat reply's Markdown. The text a stream shows is paced by its caller, not here. By default it keeps
 * the readable prose width; a full-width chat can turn that cap off while keeping the same wrapping.
 */
interface ChatMarkdownProps {
  children: string;
  /** Let paragraphs use the whole message column instead of the prose measure. */
  wideReplies?: boolean;
  /** Draws an image the reply names. Without it, only its description is shown. */
  image?: Components["img"];
  /** Draws `lynx:` links as pieces; a reply button sends its own text through this. */
  onReply?: (text: string) => void;
  pieces?: boolean;
}

const keepPieces = (url: string) =>
  url.startsWith("lynx:") ? url : defaultUrlTransform(url);

// Draft renders and new provider deltas do not change earlier messages. Keep
// their ReactMarkdown parse and resulting tree until the text or layout changes.
export const ChatMarkdown = memo(function ChatMarkdown({
  children,
  wideReplies = false,
  image,
  onReply,
  pieces = false,
}: ChatMarkdownProps) {
  if (!children) return null;
  const base = image ? { ...CHAT_COMPONENTS, img: image } : CHAT_COMPONENTS;
  return (
    <div
      className={cn(
        "min-w-0 leading-relaxed break-words",
        !wideReplies && "max-w-prose",
      )}
    >
      <Markdown
        remarkPlugins={[remarkGfm]}
        components={pieces ? withPieces(base, onReply) : base}
        urlTransform={pieces ? keepPieces : undefined}
      >
        {children}
      </Markdown>
    </div>
  );
});
