import { memo, useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import { commands, type ChatImage } from "@/bindings";
import { localPng } from "@/bots/bot-image";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

/** No URLs from the model and no reads for a card outside the visible chat. */
export const BotMessageImage = memo(function BotMessageImage({
  thread,
  image,
}: {
  thread: string;
  image: ChatImage;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);
  const [url, setUrl] = useState<string>();
  const [open, setOpen] = useState(false);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [saving, setSaving] = useState(false);
  const text = copy.bots.chat;

  useEffect(() => {
    if (!ref.current) return;
    let release: ReturnType<typeof setTimeout> | undefined;
    const observer = new IntersectionObserver(
      ([entry]) => {
        clearTimeout(release);
        if (entry?.isIntersecting) setVisible(true);
        else if (!open) release = setTimeout(() => setVisible(false), 1200);
      },
      { rootMargin: "120px" },
    );
    observer.observe(ref.current);
    return () => {
      clearTimeout(release);
      observer.disconnect();
    };
  }, [open]);

  useEffect(() => {
    const [kind, bot, threadId] = thread.split(":");
    if (!visible || kind !== "bot" || !bot || !threadId) {
      setUrl(undefined);
      return;
    }
    let current = true;
    let blobUrl: string | undefined;
    void unwrap(commands.botsReadImage(bot, threadId, image.id))
      .then(({ mime, data }) => {
        if (!current) return;
        if (mime !== "image/png") throw new Error(text.imageReadFailed);
        blobUrl = URL.createObjectURL(localPng(data));
        setUrl(blobUrl);
      })
      .catch(() => {
        if (current) setFailed(true);
      });
    return () => {
      current = false;
      if (blobUrl) URL.revokeObjectURL(blobUrl);
    };
  }, [attempt, image.id, text.imageReadFailed, thread, visible]);

  async function save() {
    const [kind, bot, threadId] = thread.split(":");
    if (saving || kind !== "bot" || !bot || !threadId) return;
    setSaving(true);
    try {
      if (await unwrap(commands.botsSaveImage(bot, threadId, image.id)))
        toast.success(text.imageSaved);
    } catch (error) {
      toast.error(text.imageSaveFailed, { description: errorMessage(error) });
    } finally {
      setSaving(false);
    }
  }

  const scale = Math.min(1, 512 / image.width, 256 / image.height);
  const frame = {
    width: image.width * scale,
    aspectRatio: `${image.width}/${image.height}`,
  };
  return (
    <div ref={ref} className="mt-2 max-w-lg">
      {failed ? (
        <div className="flex flex-wrap items-center gap-2 rounded-md p-2 text-meta text-muted-foreground bg-muted/40">
          <span>{text.imageReadFailed}</span>
          <Button
            size="sm"
            variant="outline"
            onClick={() => {
              setUrl(undefined);
              setFailed(false);
              setAttempt((value) => value + 1);
            }}
          >
            {text.imageRetry}
          </Button>
        </div>
      ) : url ? (
        <>
          <button
            type="button"
            aria-label={text.imageOpen(image.name)}
            className="block max-w-full overflow-hidden rounded-lg bg-muted focus-visible:ring-2 focus-visible:ring-ring"
            style={frame}
            onClick={() => setOpen(true)}
          >
            <img
              src={url}
              alt={image.name}
              width={image.width}
              height={image.height}
              className="size-full object-contain"
              onError={() => setFailed(true)}
            />
          </button>
          <Dialog open={open} onOpenChange={setOpen}>
            <DialogContent
              showCloseButton={false}
              className="max-h-[90vh] w-fit min-w-64 overflow-auto sm:max-w-4xl"
            >
              <DialogTitle className="break-all">{image.name}</DialogTitle>
              <DialogDescription>{text.imagePreview}</DialogDescription>
              <img
                src={url}
                alt={image.name}
                className="mx-auto max-h-[70vh] max-w-full object-contain"
              />
              <Button
                type="button"
                variant="outline"
                className="justify-self-end"
                disabled={saving}
                onClick={() => void save()}
              >
                {text.imageSave}
              </Button>
            </DialogContent>
          </Dialog>
        </>
      ) : (
        <p
          style={frame}
          className="max-w-full overflow-hidden rounded-md bg-muted/40 p-2 text-meta text-muted-foreground"
        >
          {image.name}
        </p>
      )}
    </div>
  );
});
