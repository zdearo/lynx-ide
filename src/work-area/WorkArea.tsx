import {
  lazy,
  Suspense,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  type ReactNode,
} from "react";

import { BrowserSection } from "@/browser/BrowserSection";
import { changeSections } from "@/changes/change-sections";
import { ChangesPanel } from "@/changes/ChangesPanel";
import { useChangesStore } from "@/changes/changes-store";
import { useChangesViewStore } from "@/changes/changes-view-store";
import { Button } from "@/components/ui/button";
import {
  activeFileOf,
  useEditorStore,
  type OpenFile,
} from "@/editor/editor-store";
import { isImagePath } from "@/editor/image-file";
import { EmulatorSection } from "@/emulator/EmulatorSection";
import { FilesPanel } from "@/files/FilesPanel";
import { cn } from "@/lib/utils";
import { PullRequestPanel } from "@/pull-request/PullRequestPanel";
import { TeamNotesPanel } from "@/team/TeamNotesPanel";
import { startShellInSelectedWorktree } from "@/terminal/terminal-actions";
import { useTerminalStore } from "@/terminal/terminal-store";
import { TerminalView } from "@/terminal/TerminalView";
import { copy } from "@/ui-copy";

import {
  AREA_MIN_WIDTH,
  CHAT_MIN_WIDTH,
  shownTab,
  useWorkAreaStore,
  type WorkSection,
} from "./work-area-store";
import { useWorkTabs } from "./use-work-tabs";

// CodeMirror loads the first time a file opens, not at startup.
const FileEditor = lazy(() =>
  import("@/editor/FileEditor").then((m) => ({ default: m.FileEditor })),
);

/** The conversation's column, which keeps its width while what is beside it grows or shrinks. */
export const centerClass = (beside: boolean, moving: boolean) =>
  cn(
    "surface-block relative flex min-h-0 min-w-0 flex-col bg-background",
    beside
      ? "w-[clamp(450px,var(--chat-width),max(450px,100%-486px))] shrink-0 @max-[936px]:w-full @max-[936px]:shrink"
      : "w-full",
    moving &&
      "transition-[width] duration-200 ease-out motion-reduce:transition-none",
  );

/** The block beside a conversation: its splitter, and a column that already has its final width. */
export function AreaFrame({
  label,
  closing = false,
  children,
}: {
  label: string;
  closing?: boolean;
  children: ReactNode;
}) {
  const area = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = area.current;
    if (!element) return;
    const measure = () =>
      useWorkAreaStore.setState({ areaWidth: element.offsetWidth });
    measure();
    const observer =
      typeof ResizeObserver === "function" ? new ResizeObserver(measure) : null;
    observer?.observe(element);
    return () => {
      observer?.disconnect();
      useWorkAreaStore.setState({ areaWidth: null });
    };
  }, []);

  return (
    <section
      id="work-area"
      aria-label={label}
      className={cn(
        "surface-block relative flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden bg-background @max-[936px]:absolute @max-[936px]:inset-0 @max-[936px]:z-30",
        // Over the conversation there is no width to give back, so it slides.
        "duration-200 motion-reduce:animate-none",
        closing
          ? "@max-[936px]:animate-out @max-[936px]:fill-mode-forwards @max-[936px]:slide-out-to-right"
          : "@max-[936px]:animate-in @max-[936px]:slide-in-from-right",
      )}
    >
      <Splitter />
      {/* Its final width from the first frame: the track reveals it, and terminals fit once. */}
      <div
        ref={area}
        className="relative min-h-0 w-[calc(100cqw-clamp(450px,var(--chat-width),max(450px,100cqw-486px))-0.375rem)] flex-1 @max-[936px]:w-full"
      >
        {children}
      </div>
    </section>
  );
}

/** The second place of work, beside the conversation: terminals, files and the sections, as tabs. */
export function WorkArea({
  worktree,
  closing = false,
}: {
  worktree: string;
  closing?: boolean;
}) {
  const tabs = useWorkTabs(worktree);
  const picked = useWorkAreaStore((state) => state.active[worktree]);
  const shown = shownTab(
    tabs.map((tab) => tab.key),
    picked,
  );

  return (
    <AreaFrame label={copy.workArea.label} closing={closing}>
      {shown === null ? (
        <Empty worktree={worktree} />
      ) : shown.startsWith("terminal:") ? (
        <Terminal key={shown} id={shown.slice("terminal:".length)} />
      ) : (
        <Suspense fallback={null}>
          <Panel
            worktree={worktree}
            section={
              shown.startsWith("section:")
                ? (shown.slice("section:".length) as WorkSection)
                : "files"
            }
            // A file tab shows its file even when the editor was last on another.
            file={shown.startsWith("file:") ? shown.slice(5) : null}
          />
        </Suspense>
      )}
    </AreaFrame>
  );
}

function Panel({
  worktree,
  section,
  file,
}: {
  worktree: string;
  section: WorkSection;
  file: string | null;
}) {
  switch (section) {
    case "files":
      return <Files worktree={worktree} path={file} />;
    case "changes":
      return <Changes worktree={worktree} />;
    case "pull-request":
      return <PullRequestPanel embedded full />;
    case "notes":
      return (
        <div className="flex h-full min-h-0 flex-col">
          <TeamNotesPanel key={worktree} worktree={worktree} expanded />
        </div>
      );
    case "browser":
      return <BrowserSection />;
    case "emulator":
      return <EmulatorSection />;
  }
}

/** The tree with the file beside it. */
function Files({ worktree, path }: { worktree: string; path: string | null }) {
  const tree = useWorkAreaStore((state) => state.tree);
  const file = useEditorStore((state) =>
    path
      ? (state.files[worktree]?.find((entry) => entry.path === path) ?? null)
      : null,
  );
  useEffect(() => {
    // The editor follows the tab, so saving and shortcuts act on what is seen.
    if (
      path &&
      activeFileOf(useEditorStore.getState(), worktree)?.path !== path
    )
      useEditorStore.getState().show(worktree, path);
  }, [worktree, path]);

  return (
    <div className="flex h-full min-h-0">
      <aside
        aria-label={copy.files.title}
        className={cn(
          "flex min-h-0 flex-col bg-sidebar",
          file ? "w-60 shrink-0" : "flex-1",
          file && !tree && "hidden",
        )}
      >
        <FilesPanel embedded />
      </aside>
      {file && (
        <div className="relative flex min-w-0 flex-1 flex-col">
          <Button
            variant="ghost"
            size="xs"
            aria-expanded={tree}
            className="m-1 self-start text-muted-foreground"
            onClick={() => useWorkAreaStore.getState().toggleTree()}
          >
            {tree ? copy.workArea.hideTree : copy.workArea.showTree}
          </Button>
          <div data-workspace-file-editor className="relative min-h-0 flex-1">
            <FileEditor worktreePath={worktree} file={file} />
          </div>
        </div>
      )}
    </div>
  );
}

/** The list of changes with the diff of the picked one beside it. */
function Changes({ worktree }: { worktree: string }) {
  const openFile = useEditorStore((state) => activeFileOf(state, worktree));
  const view = useChangesViewStore((state) => state.view);
  const changes = useChangesStore((state) => state.byWorktree[worktree]);
  const first = useMemo(
    () => changeSections(changes?.files ?? [])[0]?.entries[0]?.file,
    [changes?.files],
  );
  const current =
    openFile && !openFile.commit
      ? changes?.files.find((file) => file.path === openFile.path)
      : undefined;
  const shown: OpenFile | undefined =
    openFile &&
    (view === "commits"
      ? openFile.commit !== null
      : current && (openFile.view === "diff" || isImagePath(openFile.path)))
      ? openFile
      : undefined;
  const initial = current ?? first;

  useEffect(() => {
    if (view !== "changes" || shown || !initial) return;
    void useEditorStore.getState().open(worktree, initial.path, {
      preview: true,
      view: "diff",
      originalPath: initial.originalPath,
    });
  }, [view, worktree, initial, shown]);

  return (
    <div className="grid h-full min-h-0 grid-cols-[min(16rem,40%)_minmax(0,1fr)]">
      <aside className="min-h-0 border-r border-hairline bg-sidebar">
        <ChangesPanel embedded />
      </aside>
      {shown ? (
        <div className="relative min-h-0">
          <FileEditor worktreePath={worktree} file={shown} />
        </div>
      ) : (
        <p className="px-4 pt-3 text-ui text-muted-foreground">
          {view === "commits"
            ? copy.rightPanel.chooseCommitFile
            : changes?.status === "ready" && !first
              ? copy.changes.clean
              : null}
        </p>
      )}
    </div>
  );
}

function Terminal({ id }: { id: string }) {
  // Looking at it is having seen what its agent finished.
  const status = useTerminalStore(
    (state) =>
      state.sessions.find((session) => session.id === id)?.agentStatus ?? null,
  );
  useEffect(() => {
    if (status === "done") useTerminalStore.getState().markSeen(id);
  }, [id, status]);

  return (
    // The padding stays outside the element xterm measures.
    <div className="absolute inset-0 px-2 pb-1">
      <TerminalView terminalId={id} active />
    </div>
  );
}

function Empty({ worktree }: { worktree: string }) {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-2 px-6 text-center">
      <p className="text-ui text-muted-foreground">{copy.workArea.empty}</p>
      <div className="flex gap-2">
        <Button onClick={() => void startShellInSelectedWorktree()}>
          {copy.workArea.newTerminal}
        </Button>
        <Button
          variant="secondary"
          onClick={() => useWorkAreaStore.getState().show(worktree, "files")}
          data-worktree={worktree}
        >
          {copy.files.title}
        </Button>
      </div>
    </div>
  );
}

/** Drags the conversation's width. It stays when the window changes: the area takes the rest. */
function Splitter() {
  const width = useWorkAreaStore((state) => state.chatWidth);
  const drag = useRef<{ x: number; width: number; max: number } | null>(null);
  const measure = (handle: HTMLElement) => {
    const center = document.querySelector<HTMLElement>(
      "[data-workspace-center]",
    );
    const frame = handle.closest<HTMLElement>("[data-workspace-frame]");
    const shown = center?.getBoundingClientRect().width ?? width;
    const max = Math.max(
      CHAT_MIN_WIDTH,
      (frame?.clientWidth ?? shown + AREA_MIN_WIDTH) - AREA_MIN_WIDTH - 6,
    );
    return { width: shown, max };
  };
  const resize = (next: number, max: number, save: boolean) =>
    useWorkAreaStore.getState().resize(Math.min(max, next), save);

  return (
    <div
      role="separator"
      tabIndex={0}
      aria-label={copy.workArea.resize}
      aria-orientation="vertical"
      aria-controls="work-area"
      aria-valuemin={CHAT_MIN_WIDTH}
      aria-valuenow={width}
      aria-valuetext={`${width} px`}
      className="absolute inset-y-0 -left-1 z-10 w-2 touch-none cursor-col-resize rounded-full outline-none hover:bg-ring/35 focus-visible:bg-ring/50 @max-[936px]:hidden"
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { x: event.clientX, ...measure(event.currentTarget) };
      }}
      onPointerMove={(event) => {
        const start = drag.current;
        if (start)
          resize(start.width + event.clientX - start.x, start.max, false);
      }}
      onLostPointerCapture={() => {
        const start = drag.current;
        drag.current = null;
        if (start)
          resize(useWorkAreaStore.getState().chatWidth, start.max, true);
      }}
      onKeyDown={(event) => {
        const step = event.shiftKey ? 40 : 12;
        const way =
          event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
        if (!way) return;
        event.preventDefault();
        const now = measure(event.currentTarget);
        resize(now.width + way * step, now.max, true);
      }}
    />
  );
}
