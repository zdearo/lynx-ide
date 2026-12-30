import { lazy, Suspense, useMemo, useState } from "react";
import { ArrowBendUpLeftIcon, EyeIcon, TrayIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import { useBotsStore } from "@/bots/bots-store";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { FilterStrip } from "@/components/SegmentedControl";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { waiting, type InboxItem } from "@/inbox/inbox-items";
import { useInboxItems } from "@/inbox/use-inbox-items";
import { errorMessage } from "@/lib/error-message";
import { TopStrip } from "@/navigation/TopStrip";
import { StatusBar } from "@/status-bar/StatusBar";
import { useTerminalStore } from "@/terminal/terminal-store";
import { tabTitles } from "@/terminal/terminal-tab-title";
import { copy } from "@/ui-copy";
import { windowScopeCopy } from "@/ui-copy/window-scope";
import { ScopedPane } from "@/windows/ScopedPane";
import { MAIN_WINDOW_LABEL } from "@/windows/window-identity";
import { ownerOfTerminal, ownerOfWorktree } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";
import type { WindowClaim } from "@/windows/window-types";
import {
  claimedScope,
  paneProjects,
  workWindowContent,
  type PaneContext,
  type WorkWindowPane,
} from "@/windows/work-window-content";
import { showSession } from "@/workspace/projects/SessionList";
import { useWorkspaceStore } from "@/workspace/workspace-store";

const DetachedTerminal = lazy(() =>
  import("@/windows/DetachedTerminal").then((module) => ({
    default: module.DetachedTerminal,
  })),
);
const DetachedBot = lazy(() =>
  import("@/bots/DetachedBotView").then((module) => ({
    default: module.DetachedBotView,
  })),
);

/**
 * A secondary window: what was moved there and nothing else. No rail, no global views; each pane
 * has the layout that fits what it holds.
 */
export function SecondaryShell({ claims }: { claims: readonly WindowClaim[] }) {
  const panes = useMemo(() => workWindowContent(claims), [claims]);
  const context = usePaneContext();
  const titles = usePaneTitles(panes, context);
  const [picked, setPicked] = useState<WorkWindowPane["key"] | null>(null);
  // A workspace opens on its board; this is the one that has a session on screen instead.
  const [focused, setFocused] = useState<WorkWindowPane["key"] | null>(null);
  const pane = panes.find((entry) => entry.key === picked) ?? panes[0];

  const reveal = (item: InboxItem) => {
    const target =
      panes.find(
        (entry) => entry.kind === "terminal" && entry.id === item.sessionId,
      ) ??
      panes.find((entry) =>
        paneProjects(entry, context).some(({ worktrees }) =>
          worktrees.some((worktree) => worktree.path === item.worktree),
        ),
      );
    if (!target) return;
    setPicked(target.key);
    if (target.kind === "terminal") return;
    setFocused(target.key);
    const id = item.chatId ?? item.sessionId;
    if (id)
      showSession({
        kind: item.chatId ? "chat" : "terminal",
        id,
        worktree: item.worktree,
      });
  };

  const lead = pane && (
    <div className="flex min-w-0 shrink items-center gap-1 pl-1.5">
      <WindowActions pane={pane} />
      <Waiting context={context} onReveal={reveal} />
      {panes.length > 1 ? (
        <FilterStrip
          label={windowScopeCopy.paneTabs}
          value={pane.key}
          onChange={setPicked}
          className="w-auto min-w-0 overflow-x-auto"
          options={panes.map((entry) => ({
            value: entry.key,
            label: titles.get(entry.key) ?? "",
          }))}
        />
      ) : (
        <h1 className="truncate px-2 text-ui font-medium">
          {titles.get(pane.key)}
        </h1>
      )}
    </div>
  );

  return (
    <div className="flex h-full flex-col bg-frame text-foreground">
      <TopStrip lead={lead ?? <span />} />
      <div
        data-window-pane={pane?.kind}
        className="flex min-h-0 flex-1 gap-1.5 px-1.5"
      >
        {!pane ? (
          <EmptyWindow />
        ) : pane.kind === "terminal" || pane.kind === "bot" ? (
          <div className="surface-block flex min-h-0 min-w-0 flex-1">
            <Suspense fallback={null}>
              {pane.kind === "terminal" ? (
                <DetachedTerminal key={pane.id} sessionId={pane.id} />
              ) : (
                <DetachedBot key={pane.id} botId={pane.id} />
              )}
            </Suspense>
          </div>
        ) : (
          <ScopedPane
            key={pane.key}
            pane={pane}
            context={context}
            focused={focused === pane.key}
            onFocus={(on) => setFocused(on ? pane.key : null)}
          />
        )}
      </div>
      <StatusBar />
    </div>
  );
}

function usePaneContext(): PaneContext {
  const windows = useWindowStore((state) => state.windows);
  const label = useWindowStore((state) => state.label);
  const repos = useWorkspaceStore((state) => state.repos);
  const folders = useWorkspaceStore((state) => state.folders);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  return useMemo(
    () => ({ windows, label, repos, folders, worktrees }),
    [windows, label, repos, folders, worktrees],
  );
}

/** What each pane is called: the real names, never "Terminal 1". */
function usePaneTitles(
  panes: readonly WorkWindowPane[],
  { repos, folders, worktrees }: PaneContext,
): Map<WorkWindowPane["key"], string> {
  const sessions = useTerminalStore((state) => state.sessions);
  const bots = useBotsStore((state) => state.bots);
  const placeOf = (path: string) => {
    for (const repo of repos) {
      const found = worktrees[repo.id]?.find((entry) => entry.path === path);
      if (found) return `${repo.name} / ${found.branch ?? found.name}`;
    }
    return null;
  };
  const titleOf = ({ kind, id }: WorkWindowPane): string => {
    if (kind === "workspace") {
      const scope = claimedScope(id);
      if (scope === null) return windowScopeCopy.noWorkspace;
      return (
        folders.find((folder) => folder.id === scope)?.name ??
        windowScopeCopy.workspace
      );
    }
    if (kind === "project")
      return (
        repos.find((repo) => repo.id === id)?.name ?? windowScopeCopy.project
      );
    if (kind === "worktree") return placeOf(id) ?? windowScopeCopy.worktree;
    if (kind === "bot")
      return bots?.find((bot) => bot.id === id)?.name ?? windowScopeCopy.bot;
    const session = sessions.find((entry) => entry.id === id);
    if (!session) return windowScopeCopy.terminal;
    const name =
      session.title ??
      tabTitles(
        sessions.filter((entry) => entry.worktreePath === session.worktreePath),
      ).get(id) ??
      session.shell;
    const place = placeOf(session.worktreePath);
    return place ? `${place} · ${name}` : name;
  };
  return new Map(panes.map((pane) => [pane.key, titleOf(pane)]));
}

/** Back to the main window, or give this back to it. */
function WindowActions({ pane }: { pane: WorkWindowPane }) {
  const run = (task: Promise<void>, failure: string) =>
    void task.catch((error: unknown) =>
      toast.error(failure, { description: errorMessage(error) }),
    );
  return (
    <>
      <TooltipIconButton
        size="icon"
        label={copy.windows.showMainWindow}
        onClick={() =>
          run(
            useWindowStore.getState().focus(MAIN_WINDOW_LABEL),
            copy.windows.showFailed,
          )
        }
      >
        <EyeIcon />
      </TooltipIconButton>
      <TooltipIconButton
        size="icon"
        label={copy.windows.returnToMain}
        onClick={() =>
          run(
            useWindowStore
              .getState()
              .move({ kind: pane.kind, id: pane.id }, MAIN_WINDOW_LABEL),
            copy.windows.moveFailed,
          )
        }
      >
        <ArrowBendUpLeftIcon />
      </TooltipIconButton>
    </>
  );
}

/** The inbox of this window only. */
function Waiting({
  context,
  onReveal,
}: {
  context: PaneContext;
  onReveal: (item: InboxItem) => void;
}) {
  const items = waiting(useInboxItems()).filter((item) => {
    const owner = item.sessionId
      ? ownerOfTerminal(context.windows, context, {
          id: item.sessionId,
          worktreePath: item.worktree,
        })
      : ownerOfWorktree(context.windows, context, item.worktree);
    return owner === context.label;
  });
  if (items.length === 0) return null;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <TooltipIconButton
          size="icon"
          label={copy.inbox.count(items.length)}
          className="relative"
        >
          <TrayIcon />
          <span
            aria-hidden
            className="absolute -top-0.5 -right-0.5 rounded-full bg-amber-400 px-1 text-meta font-semibold text-black tabular-nums"
          >
            {items.length}
          </span>
        </TooltipIconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="min-w-64">
        {items.map((item) => (
          <DropdownMenuItem key={item.key} onSelect={() => onReveal(item)}>
            {item.harness && <AgentBrandIcon harness={item.harness} />}
            <span className="min-w-0 flex-1 truncate">
              {item.title ?? copy.inbox.summary[item.kind]}
            </span>
            <span className="text-meta text-muted-foreground">
              {item.place}
            </span>
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function EmptyWindow() {
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-2 px-6 text-center">
      <p className="text-ui font-medium">{windowScopeCopy.emptyTitle}</p>
      <p className="max-w-sm text-meta text-muted-foreground">
        {windowScopeCopy.emptyBody}
      </p>
    </div>
  );
}
