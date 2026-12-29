import { useEffect, useState } from "react";

import { commands } from "@/bindings";
import {
  Dialog,
  DialogContent,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

import { worktreeImagePath } from "./image-path";
import { imageUrl } from "./prompt-images";

/** A thumbnail that opens the image at full size. */
export function ChatImage({ src, alt }: { src: string; alt: string }) {
  return (
    <Dialog>
      <DialogTrigger
        aria-label={copy.chat.enlarge(alt)}
        className="inline-flex min-h-6 max-w-full min-w-6 cursor-zoom-in items-center justify-center rounded-md outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <img src={src} alt={alt} className="max-h-48 max-w-full rounded-md" />
      </DialogTrigger>
      <DialogContent
        aria-describedby={undefined}
        className="max-h-[90vh] w-auto max-w-[90vw] sm:max-w-[90vw]"
      >
        <DialogTitle className="sr-only">{alt}</DialogTitle>
        <img
          src={src}
          alt={alt}
          className="max-h-[80vh] max-w-full object-contain"
        />
      </DialogContent>
    </Dialog>
  );
}

/** An image a reply names by its path. Its description stands in until, or unless, it loads. */
export function WorktreeImage({
  worktree,
  source,
  alt,
}: {
  worktree: string;
  source: string;
  alt: string;
}) {
  const path = worktreeImagePath(worktree, source);
  const [loaded, setLoaded] = useState<{ path: string; url: string }>();
  useEffect(() => {
    if (!path) return;
    let latest = true;
    void unwrap(commands.readFileImage(worktree, path))
      .then((image) => {
        if (latest) setLoaded({ path, url: imageUrl(image) });
      })
      // Missing or not an image: the description stays.
      .catch(() => {});
    return () => {
      latest = false;
    };
  }, [worktree, path]);
  return loaded && loaded.path === path ? (
    <ChatImage src={loaded.url} alt={alt || loaded.path} />
  ) : (
    <span>{alt || source}</span>
  );
}
