import { memo, useMemo } from "react";

import { ChatMarkdown } from "@/bots/BotMarkdown";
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
}

/** A bot's reply in a 1:1 chat: its Markdown, and each `lynx-ui` block as a UI or a readable notice. */
export const BotReplyContent = memo(function BotReplyContent({
  text,
  state,
  onRespond,
  wideReplies = false,
}: BotReplyContentProps) {
  const parts = useMemo(() => replyParts(text, state), [text, state]);
  return (
    <>
      {parts.map((part, index) => {
        if (part.kind === "markdown") {
          return (
            <ChatMarkdown key={index} wideReplies={wideReplies}>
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
        if (part.kind === "building") {
          return <UiNotice key={index}>{copy.bots.chat.uiBuilding}</UiNotice>;
        }
        if (part.kind === "cut") {
          return <UiNotice key={index}>{copy.bots.chat.uiCut}</UiNotice>;
        }
        return (
          <ReplyWidget
            key={index}
            raw={part.raw}
            interactive={state === "complete"}
            onRespond={state === "complete" ? onRespond : undefined}
          />
        );
      })}
    </>
  );
});

/** A closed block stays the same as the prose after it streams in. */
const ReplyWidget = memo(function ReplyWidget({
  raw,
  interactive,
  onRespond,
}: {
  raw: string;
  interactive: boolean;
  onRespond?: (response: string) => Promise<void>;
}) {
  const spec = useMemo(() => parseGeneratedUiSpec(raw), [raw]);
  if (spec === null) return <UiNotice>{copy.bots.chat.uiInvalid}</UiNotice>;
  return (
    <GeneratedBotUi
      spec={spec}
      interactive={interactive}
      onRespond={onRespond}
    />
  );
});

function UiNotice({ children }: { children: string }) {
  return <p className="my-1.5 text-meta text-muted-foreground">{children}</p>;
}
