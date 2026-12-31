import { memo, useMemo } from "react";

import { ChatMarkdown } from "@/bots/BotMarkdown";
import { BotWidget } from "@/bots/generated-ui/BotWidget";
import { GeneratedBotUi } from "@/bots/generated-ui/GeneratedBotUi";
import { LocalDisclosure } from "@/bots/generated-ui/LocalControls";
import { replyParts, type ReplyState } from "@/bots/generated-ui/reply-blocks";
import { parseGeneratedUiSpec } from "@/bots/generated-ui/spec";
import { copy } from "@/ui-copy";

interface BotReplyContentProps {
  text: string;
  state: ReplyState;
  /** Absent: the UI is shown but cannot answer (the box is blocked). */
  onRespond?: (response: string) => Promise<void>;
  /** Let Markdown segments use the whole reply column; generated widgets keep their own limits. */
  wideReplies?: boolean;
  /** The chat screen's bot: `lynx:` links become pieces, and a reply button answers with this. */
  pieces?: boolean;
}

/** A bot's reply in a 1:1 chat: its Markdown, and each `lynx-ui` block as a UI or a readable notice. */
export const BotReplyContent = memo(function BotReplyContent({
  text,
  state,
  onRespond,
  wideReplies = false,
  pieces = false,
}: BotReplyContentProps) {
  const parts = useMemo(() => {
    const immediate = [];
    const decisions = [];
    for (const [index, part] of replyParts(text, state).entries()) {
      const spec = part.kind === "ui" ? parseGeneratedUiSpec(part.raw) : null;
      const item = { index, part, spec };
      if (
        spec &&
        Object.values(spec.elements).some((element) => element.type === "Form")
      )
        decisions.push(item);
      else immediate.push(item);
    }
    return [...immediate, ...decisions];
  }, [text, state]);
  return (
    <>
      {parts.map(({ part, index, spec }) => {
        if (part.kind === "markdown") {
          return (
            <ChatMarkdown
              key={index}
              wideReplies={wideReplies}
              pieces={pieces}
              onReply={
                pieces && onRespond
                  ? (answer) => void onRespond(answer)
                  : undefined
              }
            >
              {part.text}
            </ChatMarkdown>
          );
        }
        if (part.kind === "progress") {
          return (
            <LocalDisclosure
              key={index}
              label={copy.bots.chat.thinkingSummary}
              initiallyOpen={false}
            >
              <p className="whitespace-pre-wrap text-meta text-muted-foreground">
                {part.text}
              </p>
            </LocalDisclosure>
          );
        }
        if (part.kind === "cut") {
          return <UiNotice key={index}>{copy.bots.chat.uiCut}</UiNotice>;
        }
        if (part.kind === "widget") {
          return <BotWidget key={index} html={part.raw} />;
        }
        return <ReplyWidget key={index} spec={spec} onRespond={onRespond} />;
      })}
    </>
  );
});

/** Only a completed reply can expose a generated widget. */
const ReplyWidget = memo(function ReplyWidget({
  spec,
  onRespond,
}: {
  spec: ReturnType<typeof parseGeneratedUiSpec>;
  onRespond?: (response: string) => Promise<void>;
}) {
  if (spec === null) return <UiNotice>{copy.bots.chat.uiInvalid}</UiNotice>;
  return <GeneratedBotUi spec={spec} interactive onRespond={onRespond} />;
});

function UiNotice({ children }: { children: string }) {
  return <p className="my-1.5 text-meta text-muted-foreground">{children}</p>;
}
