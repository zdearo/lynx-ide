import { lazy, Suspense, type ComponentProps } from "react";

import { copy } from "@/ui-copy";

const RichField = lazy(() =>
  import("@/team/TeamNoteRichField").then(({ TeamNoteRichField }) => ({
    default: TeamNoteRichField,
  })),
);

export function TeamNoteRichEditor(props: ComponentProps<typeof RichField>) {
  return (
    <Suspense
      fallback={
        <p role="status" className="py-3 text-meta text-muted-foreground">
          {copy.team.note.rich.loading}
        </p>
      }
    >
      <RichField {...props} />
    </Suspense>
  );
}
