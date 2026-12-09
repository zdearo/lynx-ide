import { memo, type KeyboardEvent } from "react";
import { ArrowUpIcon, StopIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import { isWriting, threadOf, useBotChatStore } from "@/bots/bot-chat-store";
import { botDrafts, useBotDraft } from "@/bots/bot-draft-store";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";

interface BotComposerProps {
  thread: string;
  placeholder: string;
  blocked?: string;
  onSend: () => void;
}

/** Draft edits and focus stay here. A keystroke never renders the conversation log. */
export const BotComposer = memo(function BotComposer({
  thread,
  placeholder,
  blocked,
  onSend,
}: BotComposerProps) {
  const draft = useBotDraft(thread);
  const writing = useBotChatStore((state) =>
    isWriting(threadOf(state, thread)),
  );
  const isBot = thread.startsWith("bot:");
  const text = copy.bots.chat;

  function submit(stopFirst = false) {
    const cacheValue = botDrafts.read(thread);
    const message = cacheValue.trim();
    const state = useBotChatStore.getState();
    if (
      !message ||
      blocked !== undefined ||
      (!isBot && isWriting(threadOf(state, thread)))
    ) {
      return;
    }
    onSend();
    botDrafts.clearIfUnchanged(thread, cacheValue);
    if (stopFirst) void state.stopAndSend(thread, message);
    else void state.send(thread, message);
  }

  function stopAnswer() {
    useBotChatStore
      .getState()
      .stop(thread)
      .catch((error: unknown) =>
        toast.error(text.stopFailed, { description: errorMessage(error) }),
      );
  }

  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    // Enter sends; Shift+Enter adds a line, and an IME confirmation isn't a send.
    if (
      event.key === "Enter" &&
      !event.shiftKey &&
      !event.nativeEvent.isComposing &&
      event.keyCode !== 229
    ) {
      event.preventDefault();
      submit();
    }
  }

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
      className="px-6 pt-2 pb-4"
    >
      <div className="flex items-end gap-2 rounded-lg border border-input bg-muted/40 p-2 focus-within:ring-2 focus-within:ring-ring">
        <Textarea
          value={draft}
          rows={1}
          aria-label={placeholder}
          placeholder={blocked ?? placeholder}
          disabled={blocked !== undefined}
          onChange={(event) => botDrafts.write(thread, event.target.value)}
          onKeyDown={onKeyDown}
          className="max-h-40 min-h-8 flex-1 resize-none border-0 bg-transparent px-2 py-1.5 shadow-none focus-visible:ring-0 dark:bg-transparent"
        />
        {writing && (
          <TooltipIconButton
            label={text.stop}
            variant="default"
            size="icon-sm"
            className="rounded-full"
            onClick={stopAnswer}
          >
            <StopIcon />
          </TooltipIconButton>
        )}
        {writing && isBot && draft.trim() !== "" && (
          <Button size="sm" variant="outline" onClick={() => submit(true)}>
            {text.stopAndSend}
          </Button>
        )}
        <TooltipIconButton
          label={text.send}
          variant="default"
          size="icon-sm"
          className="rounded-full"
          disabled={
            !draft.trim() || blocked !== undefined || (writing && !isBot)
          }
          onClick={() => submit()}
        >
          <ArrowUpIcon />
        </TooltipIconButton>
      </div>
    </form>
  );
});
