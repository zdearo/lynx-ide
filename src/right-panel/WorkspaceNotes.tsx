import { ArrowsInIcon, NoteIcon } from "@phosphor-icons/react";
import { useLayoutEffect, useRef } from "react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { TeamNotesPanel } from "@/team/TeamNotesPanel";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

export function WorkspaceNotes() {
  const worktree = useWorkspaceStore((state) => state.selectedWorktreePath);
  return worktree && <TeamNotesPanel key={worktree} worktree={worktree} />;
}

/** The floating notes section promoted to the workspace, without disposing the team map below it. */
export function ExpandedNotes({ worktree }: { worktree: string }) {
  const title = useRef<HTMLHeadingElement>(null);
  const collapse = () => {
    const panel = useRightPanelStore.getState();
    panel.selectSection("notes");
    panel.openDocked();
    panel.expandSection(null);
    // The floating panel mounts in the same commit; return to the entry point.
    requestAnimationFrame(() => {
      document
        .querySelector<HTMLButtonElement>("[data-expand-workspace-notes]")
        ?.focus();
    });
  };

  useLayoutEffect(() => {
    title.current?.focus();
  }, []);

  return (
    <section
      className="flex h-full min-h-0 flex-col bg-background"
      aria-labelledby="expanded-team-notes-heading"
      onKeyDown={(event) => {
        if (event.key === "Escape" && !event.defaultPrevented) collapse();
      }}
    >
      <header className="flex h-11 shrink-0 items-center gap-2 border-b border-hairline bg-sidebar px-3">
        <NoteIcon aria-hidden className="size-4 text-muted-foreground" />
        <h2
          ref={title}
          id="expanded-team-notes-heading"
          tabIndex={-1}
          className="min-w-0 flex-1 truncate text-ui font-semibold focus:outline-none"
        >
          {copy.team.note.tab}
        </h2>
        <TooltipIconButton
          label={copy.rightPanel.collapse(copy.team.note.tab)}
          onClick={collapse}
        >
          <ArrowsInIcon weight="regular" />
        </TooltipIconButton>
      </header>
      <TeamNotesPanel key={worktree} worktree={worktree} expanded />
    </section>
  );
}
