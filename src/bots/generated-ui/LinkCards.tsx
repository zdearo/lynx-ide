import { useState } from "react";

import { openLink } from "@/bots/open-link";
import type { PropsOf } from "@/bots/generated-ui/catalog";

type Item = PropsOf<"LinkCards">["items"][number];

function LinkCard({ title, url, image, source, summary }: Item) {
  // A picture that doesn't load leaves the card as text.
  const [broken, setBroken] = useState(false);
  return (
    <button
      type="button"
      onClick={() => openLink(url)}
      className="flex min-w-0 items-start gap-3 rounded-md bg-muted/40 p-2 text-left outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring"
    >
      {image && !broken && (
        <img
          src={image}
          alt=""
          loading="lazy"
          referrerPolicy="no-referrer"
          onError={() => setBroken(true)}
          className="h-16 w-24 shrink-0 rounded-sm object-cover"
        />
      )}
      <span className="flex min-w-0 flex-col gap-0.5">
        <span className="line-clamp-2 font-medium">{title}</span>
        {summary && (
          <span className="line-clamp-2 text-meta text-muted-foreground">
            {summary}
          </span>
        )}
        <span className="truncate text-meta text-muted-foreground">
          {source ?? new URL(url).hostname}
        </span>
      </span>
    </button>
  );
}

export function LinkCards({ items }: PropsOf<"LinkCards">) {
  return (
    <div className="flex flex-col gap-1.5">
      {items.map((item, index) => (
        <LinkCard key={index} {...item} />
      ))}
    </div>
  );
}
