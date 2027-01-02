import { ArrowLeftIcon } from "@phosphor-icons/react";

import { WorktreeMachine } from "@/remote/MachineBadge";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { ScrollArea } from "@/components/ui/scroll-area";
import type { InboxItem, InboxKind } from "@/inbox/inbox-items";
import { useInboxStore } from "@/inbox/inbox-store";
import { useInboxItems } from "@/inbox/use-inbox-items";
import { useNavigationStore } from "@/navigation/navigation-store";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

const SECTIONS: { title: string; kinds: InboxKind[] }[] = [
  { title: copy.inbox.needsYou, kinds: ["permission", "needsYou"] },
  { title: copy.inbox.review, kinds: ["done"] },
  { title: copy.inbox.working, kinds: ["working"] },
];

export function InboxPanel({ onNavigate }: { onNavigate?: () => void }) {
  const items = useInboxItems();
  const selected = useInboxStore((state) => state.selected);
  return (
    <div className="flex h-full flex-col bg-sidebar text-sidebar-foreground">
      <div className="flex items-center gap-1 p-2">
        <TooltipIconButton
          size="icon"
          label={copy.inbox.back}
          // Keeps the panel or drawer as it is; only what it lists changes.
          onClick={() => useNavigationStore.getState().showProjects(true, true)}
        >
          <ArrowLeftIcon />
        </TooltipIconButton>
        <h2 className="text-ui font-medium">{copy.inbox.title}</h2>
      </div>
      <ScrollArea className="min-h-0 flex-1 [&>div>div]:block!">
        {items.length === 0 && (
          <p className="p-3 text-ui text-muted-foreground">
            {copy.inbox.empty}
          </p>
        )}
        {SECTIONS.map(({ title, kinds }) => {
          const shown = items.filter((item) => kinds.includes(item.kind));
          if (shown.length === 0) return null;
          return (
            <section key={title} className="px-2 pt-2">
              <h3 className="flex h-7 items-center gap-2 px-1.5 text-meta text-muted-foreground">
                {title}
                <span className="tabular-nums">{shown.length}</span>
              </h3>
              <ul className="grid grid-cols-1 gap-1">
                {shown.map((item) => (
                  <li key={item.key}>
                    <Row
                      item={item}
                      current={item.key === selected}
                      onSelect={() => {
                        useInboxStore.getState().select(item.key);
                        onNavigate?.();
                      }}
                    />
                  </li>
                ))}
              </ul>
            </section>
          );
        })}
      </ScrollArea>
    </div>
  );
}

function Row({
  item,
  current,
  onSelect,
}: {
  item: InboxItem;
  current: boolean;
  onSelect: () => void;
}) {
  return (
    <button
      type="button"
      data-inbox-item={item.key}
      aria-current={current ? "true" : undefined}
      onClick={onSelect}
      className={cn(
        "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring",
        current ? "bg-muted" : "hover:bg-muted/50",
      )}
    >
      <AgentBrandIcon harness={item.harness} className="size-4 shrink-0" />
      <span className="grid min-w-0">
        <span className="truncate text-ui">
          {item.title ?? copy.inbox.summary[item.kind]}
        </span>
        <span className="flex min-w-0 items-center gap-1.5 text-meta text-muted-foreground">
          <span className="truncate">{item.place}</span>
          <WorktreeMachine path={item.worktree} />
        </span>
      </span>
    </button>
  );
}
