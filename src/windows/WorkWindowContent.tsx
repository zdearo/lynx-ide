import { lazy, Suspense, useMemo, useState, type ReactNode } from "react";

import { cn } from "@/lib/utils";
import { windowScopeCopy } from "@/ui-copy/window-scope";
import {
  workWindowContent,
  type WorkWindowPane,
} from "@/windows/work-window-content";
import type { WindowClaim } from "@/windows/window-types";

const DetachedTerminal = lazy(() =>
  import("@/windows/DetachedTerminal").then((module) => ({
    default: module.DetachedTerminal,
  })),
);
const DetachedBot = lazy(() =>
  import("@/windows/DetachedBot").then((module) => ({
    default: module.DetachedBot,
  })),
);

function paneLabel(
  pane: WorkWindowPane,
  model: ReturnType<typeof workWindowContent>,
): string {
  if (pane.kind === "workspace") return windowScopeCopy.workspaceTab;
  if (pane.kind === "terminal") {
    const index = model.terminalIds.indexOf(pane.id);
    return windowScopeCopy.terminal(index >= 0 ? index + 1 : 1);
  }
  const index = model.botIds.indexOf(pane.id);
  return windowScopeCopy.bot(index >= 0 ? index + 1 : 1);
}

/**
 * Every content a secondary window owns stays mounted: tabs only change which pane is visible,
 * so switching never remounts a terminal, a bot or the workspace.
 */
export function WorkWindowContent({
  claims,
  workspace,
}: {
  claims: readonly WindowClaim[];
  workspace?: ReactNode;
}) {
  const model = useMemo(() => workWindowContent(claims), [claims]);
  const keys = model.panes.map((pane) => pane.key);
  const [selected, setSelected] = useState<WorkWindowPane["key"] | null>(null);
  const activeKey: WorkWindowPane["key"] | null =
    selected !== null && keys.includes(selected) ? selected : (keys[0] ?? null);

  if (model.panes.length === 0) return <EmptyWindow />;

  return (
    <div className="flex h-full min-h-0 flex-col bg-background text-foreground">
      {model.panes.length > 1 && (
        <div
          role="tablist"
          aria-label={windowScopeCopy.paneTabs}
          className="flex shrink-0 items-center gap-1 overflow-x-auto border-b border-hairline bg-sidebar px-2 py-1"
        >
          {model.panes.map((pane) => {
            const active = pane.key === activeKey;
            return (
              <button
                key={pane.key}
                type="button"
                role="tab"
                aria-selected={active}
                tabIndex={active ? 0 : -1}
                data-window-pane-tab={pane.kind}
                onClick={() => setSelected(pane.key)}
                className={cn(
                  "shrink-0 rounded-md px-2 py-1 text-meta text-sidebar-foreground hover:bg-sidebar-accent/50",
                  active && "bg-card text-sidebar-accent-foreground",
                )}
              >
                {paneLabel(pane, model)}
              </button>
            );
          })}
        </div>
      )}
      <div className="relative min-h-0 flex-1">
        {model.panes.map((pane) => {
          const active = pane.key === activeKey;
          return (
            <div
              key={pane.key}
              data-window-pane={pane.kind}
              role="tabpanel"
              aria-hidden={!active}
              inert={!active}
              className={cn("absolute inset-0 min-h-0", !active && "invisible")}
            >
              {pane.kind === "workspace" ? (
                workspace
              ) : pane.kind === "terminal" ? (
                <Suspense fallback={null}>
                  <DetachedTerminal sessionId={pane.id} />
                </Suspense>
              ) : (
                <Suspense fallback={null}>
                  <DetachedBot botId={pane.id} />
                </Suspense>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}

export function EmptyWindow() {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-2 px-6 text-center">
      <p className="text-ui font-medium">{windowScopeCopy.emptyTitle}</p>
      <p className="max-w-sm text-meta text-muted-foreground">
        {windowScopeCopy.emptyBody}
      </p>
    </div>
  );
}
