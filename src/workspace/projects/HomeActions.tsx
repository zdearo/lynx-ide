import { useState } from "react";
import {
  ArrowCounterClockwiseIcon,
  MagnifyingGlassIcon,
  NotePencilIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";

import { WorktreeMachine } from "@/remote/MachineBadge";
import { useHomeBotsStore } from "@/bots/home-bots-store";
import { threadAge } from "@/bots/thread-age";
import { useChatStore } from "@/chat/chat-store";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { SegmentedControl } from "@/components/SegmentedControl";
import { useEditorStore } from "@/editor/editor-store";
import { revealInProject } from "@/inbox/reveal-worktree";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

import {
  dateGroup,
  finishedWorker,
  type ProjectSession,
} from "./project-sessions";
import { useSessions } from "@/workspace/projects/use-project-sessions";

export const HOME_ROW =
  "flex h-7 w-full items-center gap-2 rounded-md px-1.5 text-left text-ui outline-none hover:bg-sidebar-accent/50 focus-visible:ring-2 focus-visible:ring-ring";

/** An empty composer on the worktree in hand, or the first project's own. */
export function NewSessionAction({ onNavigate }: { onNavigate?: () => void }) {
  const start = () => {
    const { selectedWorktreePath, repos, worktrees } =
      useWorkspaceStore.getState();
    const path =
      selectedWorktreePath ??
      repos.flatMap((repo) => worktrees[repo.id] ?? [])[0]?.path;
    if (!path) return;
    useHomeBotsStore.getState().leave();
    useEditorStore.getState().show(path, null);
    useWorkspaceStore.getState().selectWorktree(path);
    useChatStore.getState().fresh(path);
    onNavigate?.();
  };
  return (
    <button type="button" onClick={start} className={HOME_ROW}>
      <NotePencilIcon aria-hidden className="size-4 shrink-0" />
      {copy.sessions.new}
    </button>
  );
}

/** The sessions of every workspace: by date, or searched by title, project or branch. */
export function SearchSessionsAction({
  onNavigate,
}: {
  onNavigate?: () => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)} className={HOME_ROW}>
        <MagnifyingGlassIcon aria-hidden className="size-4 shrink-0" />
        {copy.sessions.search}
      </button>
      {open && (
        <Dialog open onOpenChange={setOpen}>
          <DialogContent
            // Esc and a click outside close it; a button would sit on the field.
            showCloseButton={false}
            className="overflow-hidden p-0 sm:max-w-2xl"
          >
            <DialogTitle className="sr-only">
              {copy.sessions.search}
            </DialogTitle>
            <DialogDescription className="sr-only">
              {copy.sessions.searchHint}
            </DialogDescription>
            <History
              onPick={() => {
                setOpen(false);
                onNavigate?.();
              }}
            />
          </DialogContent>
        </Dialog>
      )}
    </>
  );
}

const ALL = "all";
const GROUPS = ["today", "yesterday", "week", "older"] as const;

type HistoryRow = ProjectSession & { project: string };

function History({ onPick }: { onPick: () => void }) {
  const repos = useWorkspaceStore((state) => state.repos);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  // Read once on opening: ages do not need to tick under the cursor.
  const [now] = useState(() => Math.floor(Date.now() / 1000));
  const [query, setQuery] = useState("");
  const [project, setProject] = useState(ALL);
  const [view, setView] = useState<"all" | "archived">("all");
  const places = new Map(
    repos.flatMap((repo) =>
      (worktrees[repo.id] ?? []).map((worktree) => [worktree.path, repo]),
    ),
  );
  const rows = useSessions(
    repos.flatMap((repo) => worktrees[repo.id] ?? []),
    true,
  )
    .filter((row) => !finishedWorker(row))
    .flatMap((row): HistoryRow[] => {
      const repo = places.get(row.worktree)!;
      if (project !== ALL && repo.id !== project) return [];
      return [{ ...row, project: repo.name }];
    })
    // A search looks through the archived ones too.
    .filter((row) =>
      view === "archived" ? row.archived : query || !row.archived,
    )
    .sort((a, b) => b.updatedAt - a.updatedAt);
  // A search is one list, ranked by how well each matches.
  const groups = query
    ? [{ key: "found", heading: undefined, rows }]
    : GROUPS.map((group) => ({
        key: group,
        heading: copy.sessions.dates[group],
        rows: rows.filter((row) => dateGroup(row.updatedAt, now) === group),
      })).filter((group) => group.rows.length > 0);

  const item = (row: HistoryRow) => (
    <CommandItem
      key={row.id}
      value={row.id}
      keywords={[row.title, row.project, row.branch ?? ""]}
      onSelect={() => {
        revealInProject(row.worktree, {
          [row.kind === "terminal" ? "sessionId" : "chatId"]: row.id,
        });
        onPick();
      }}
    >
      {row.harness ? (
        <AgentBrandIcon harness={row.harness} className="size-4" />
      ) : (
        <TerminalWindowIcon aria-hidden />
      )}
      <span className="truncate">{row.title}</span>
      <span className="min-w-0 flex-1 truncate text-muted-foreground">
        {[row.project, row.branch].filter(Boolean).join(" / ")}
      </span>
      <WorktreeMachine path={row.worktree} />
      {row.archived && (
        <>
          <span className="shrink-0 text-meta text-muted-foreground">
            {copy.sessions.archived}
          </span>
          {/* Mouse only: Enter on the row restores it and opens it. */}
          <TooltipIconButton
            size="icon-xs"
            tabIndex={-1}
            label={copy.sessions.restore(row.title)}
            onClick={(event) => {
              event.stopPropagation();
              useChatStore.getState().restore(row.id);
            }}
          >
            <ArrowCounterClockwiseIcon />
          </TooltipIconButton>
        </>
      )}
      <span className="shrink-0 text-meta text-muted-foreground">
        {threadAge(row.updatedAt, now)}
      </span>
    </CommandItem>
  );

  return (
    <>
      <Command className="p-1">
        <CommandInput
          placeholder={copy.sessions.search}
          value={query}
          onValueChange={setQuery}
        />
        <CommandList className="h-[60vh] max-h-[60vh] px-1">
          <CommandEmpty>
            {query ? copy.sessions.noResults : copy.sessions.none}
          </CommandEmpty>
          {groups.map((group) => (
            <CommandGroup key={group.key} heading={group.heading}>
              {group.rows.map(item)}
            </CommandGroup>
          ))}
        </CommandList>
      </Command>
      {/* Outside the command, which would take Enter from them. */}
      <div className="flex items-center justify-between gap-2 px-3 pb-2">
        <SegmentedControl
          label={copy.sessions.show}
          options={[
            { value: "all", label: copy.sessions.allSessions },
            { value: "archived", label: copy.sessions.archived },
          ]}
          value={view}
          onChange={setView}
        />
        <Select value={project} onValueChange={setProject}>
          <SelectTrigger aria-label={copy.sessions.project}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent position="popper" align="end">
            <SelectItem value={ALL}>{copy.sessions.allProjects}</SelectItem>
            {repos.map((repo) => (
              <SelectItem key={repo.id} value={repo.id}>
                {repo.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
    </>
  );
}
