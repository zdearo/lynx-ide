import { memo, useEffect, useRef, useState, type KeyboardEvent } from "react";
import {
  ArrowUpIcon,
  ImageSquareIcon,
  PaperclipIcon,
  StopIcon,
  XIcon,
} from "@phosphor-icons/react";
import { toast } from "sonner";

import { isWriting, threadOf, useBotChatStore } from "@/bots/bot-chat-store";
import { botDrafts, useBotDraft } from "@/bots/bot-draft-store";
import { encodeBotImage, IMAGE_TYPES, prepareBotImage } from "@/bots/bot-image";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage } from "@/lib/error-message";
import { observePerformanceInput } from "@/settings/performance-probe";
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
  const picker = useRef<HTMLInputElement>(null);
  const [image, setImage] =
    useState<Awaited<ReturnType<typeof prepareBotImage>>>();
  const [preview, setPreview] = useState<string>();
  const [preparing, setPreparing] = useState(false);
  const [sending, setSending] = useState(false);
  const busyImage = useRef(false);
  const allowImage = isBot && blocked === undefined;
  const canSend = Boolean(draft.trim() || image) && !preparing && !sending;

  useEffect(() => {
    if (!image) return;
    const url = URL.createObjectURL(image.blob);
    setPreview(url);
    return () => URL.revokeObjectURL(url);
  }, [image]);

  async function attach(file: File) {
    if (!allowImage || busyImage.current) return;
    busyImage.current = true;
    setPreparing(true);
    try {
      setImage(await prepareBotImage(file));
    } catch (error) {
      toast.error(text.imageReadFailed, { description: errorMessage(error) });
    } finally {
      busyImage.current = false;
      setPreparing(false);
    }
  }

  async function submit(stopFirst = false) {
    const cacheValue = botDrafts.read(thread);
    const message = cacheValue.trim();
    const state = useBotChatStore.getState();
    if (
      (!message && !image) ||
      busyImage.current ||
      blocked !== undefined ||
      (!isBot && isWriting(threadOf(state, thread)))
    ) {
      return;
    }
    if (image) {
      busyImage.current = true;
      setSending(true);
      let upload;
      try {
        upload = await encodeBotImage(image);
      } catch (error) {
        toast.error(text.sendFailed, { description: errorMessage(error) });
        return;
      } finally {
        busyImage.current = false;
        setSending(false);
      }
      onSend();
      setImage(undefined);
      setPreview(undefined);
      botDrafts.clearIfUnchanged(thread, cacheValue);
      // The IPC promise may be the whole turn, not just admission. Leave the composer
      // free for the next message; a failed admission does not overwrite a newer draft.
      if (!(await state.send(thread, message, upload))) {
        setImage((current) => current ?? image);
        if (botDrafts.read(thread) === "") botDrafts.write(thread, cacheValue);
      }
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
      void submit();
      return;
    }
    observePerformanceInput(event.timeStamp);
  }

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
      className="px-6 pt-2 pb-4"
      onDragOver={(event) => {
        if (allowImage && event.dataTransfer.types.includes("Files")) {
          event.preventDefault();
          event.dataTransfer.dropEffect = "copy";
        }
      }}
      onDrop={(event) => {
        const file = event.dataTransfer.files[0];
        if (!allowImage || !file) return;
        event.preventDefault();
        void attach(file);
      }}
    >
      {image && (
        <div className="mb-2 flex min-w-0 items-center gap-2 rounded-md border border-hairline bg-muted/40 px-2 py-1">
          {preview ? (
            <img
              src={preview}
              alt=""
              className="size-9 shrink-0 rounded-sm object-cover"
            />
          ) : (
            <ImageSquareIcon className="shrink-0" aria-hidden />
          )}
          <div className="min-w-0 flex-1">
            <p className="truncate text-ui">{image.name}</p>
            <p className="text-meta text-muted-foreground">
              {text.imageSendNotice}
            </p>
          </div>
          <TooltipIconButton
            label={text.imageRemove}
            disabled={sending || preparing}
            onClick={() => {
              setImage(undefined);
              setPreview(undefined);
            }}
          >
            <XIcon />
          </TooltipIconButton>
        </div>
      )}
      {preparing && (
        <p className="mb-1 text-meta text-muted-foreground" role="status">
          {text.imagePreparing}
        </p>
      )}
      <div className="flex items-end gap-2 rounded-lg border border-input bg-muted/40 p-2 focus-within:ring-2 focus-within:ring-ring">
        {isBot && (
          <>
            <input
              ref={picker}
              type="file"
              accept={IMAGE_TYPES.join(",")}
              hidden
              onChange={(event) => {
                const file = event.target.files?.[0];
                event.target.value = "";
                if (file) void attach(file);
              }}
            />
            <TooltipIconButton
              label={text.imageAttach}
              disabled={!allowImage || preparing || sending}
              size="icon-sm"
              onClick={() => picker.current?.click()}
            >
              <PaperclipIcon />
            </TooltipIconButton>
          </>
        )}
        <Textarea
          value={draft}
          rows={1}
          aria-label={placeholder}
          placeholder={blocked ?? placeholder}
          disabled={blocked !== undefined}
          onChange={(event) => botDrafts.write(thread, event.target.value)}
          onKeyDown={onKeyDown}
          onPaste={(event) => {
            if (!allowImage) return;
            const pasted = Array.from(event.clipboardData.files).find((file) =>
              IMAGE_TYPES.includes(file.type),
            );
            if (pasted) {
              event.preventDefault();
              void attach(pasted);
            }
          }}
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
        {writing && isBot && !image && !preparing && draft.trim() !== "" && (
          <Button size="sm" variant="outline" onClick={() => void submit(true)}>
            {text.stopAndSend}
          </Button>
        )}
        <TooltipIconButton
          label={text.send}
          variant="default"
          size="icon-sm"
          className="rounded-full"
          disabled={!canSend || blocked !== undefined || (writing && !isBot)}
          onClick={() => void submit()}
        >
          <ArrowUpIcon />
        </TooltipIconButton>
      </div>
    </form>
  );
});
