import { CornersInIcon, CornersOutIcon } from "@phosphor-icons/react";
import { memo, useEffect, useRef } from "react";
import { useStore, type StoreApi } from "zustand";

import { BotAvatar } from "@/bots/BotAvatar";
import { useBotsStore } from "@/bots/bots-store";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import {
  CaretRightIcon,
  TerminalWindowIcon,
  XIcon,
} from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { ContextMenu, ContextMenuTrigger } from "@/components/ui/context-menu";
import { useNow } from "@/hooks/use-now";
import { cn } from "@/lib/utils";
import { isMacPlatform, shortcutLabel } from "@/platform-shortcuts";
import type { TeamMember } from "@/team/team-fixtures";
import { hasTask } from "@/team/team-hierarchy";
import { runningLabelOf } from "@/team/team-live";
import { TeamMemberContextMenu } from "@/team/TeamMemberMenu";
import { TeamNodeBody } from "@/team/TeamNodeBody";
import { TeamStatusIcon } from "@/team/TeamStatus";
import { botOf, engineOf, openMember, useTeamStore } from "@/team/team-store";
import { teamMemberWindowClaim } from "@/team/team-window-claim";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";
import { WindowClaimOwnerBadge } from "@/windows/WindowMenu";

/**
 * One member on the map. A click picks it, a double click (or Enter) opens its terminal in the card, and the right
 * click (or the menu key) opens the member's actions. In terminal mode a card carries a button for its terminal.
 * An expanded card shows its terminal in place of its summary.
 */
function TeamNodeCardBase({
  member,
  hasChildren,
  expanded,
  open,
  selected,
  canOpen,
  active,
  visibleCards,
  resizeLive,
  focused,
}: {
  member: TeamMember;
  hasChildren: boolean;
  /** Whether its own members are listed under it. */
  expanded: boolean;
  /** Whether its terminal is open in the card. */
  open: boolean;
  selected: boolean;
  /** Whether the card offers its terminal: a card whose terminal is not open on the map. */
  canOpen: boolean;
  /** Only the selected Team (and the card in focus mode) can attach terminal views. */
  active: boolean;
  /** Whether the card is on screen and can attach a pending terminal. */
  visibleCards: StoreApi<ReadonlySet<string>>;
  /** Whether the node is being dragged to a new size. */
  resizeLive: boolean;
  /** Whether its terminal fills the map (focus mode). */
  focused: boolean;
}) {
  const onScreen = useStore(visibleCards, (ids) => ids.has(member.id));
  const rootRef = useRef<HTMLDivElement>(null);
  // The actions read the store, so the card needs nothing but its own state: a memoised card keeps its place.
  const onOpen = () => {
    useTeamStore.getState().select(member.id);
    openMember(member.id);
  };
  const onClose = () => useTeamStore.getState().closeTerminal(member.id);
  // Only a terminal with a live session can fill the map.
  const canFocus = useTerminalStore(
    (state) =>
      member.kind === "agent" &&
      member.sessionId !== null &&
      state.sessions.some((session) => session.id === member.sessionId),
  );
  // A double click on the header of an open node gives its terminal the focus: it neither opens nor closes the node.
  const onFocusTerminal = () => {
    useTeamStore.getState().select(member.id);
    if (member.kind === "agent" && member.sessionId) {
      useTerminalStore.getState().requestFocus(member.sessionId);
    }
  };
  // Closing the terminal leaves the focus on the card, which stays where it is.
  const close = () => {
    onClose();
    rootRef.current?.focus({ preventScroll: true });
  };
  // Only the selected card can take focus when opening a batch of terminals.
  useEffect(() => {
    if (
      active &&
      selected &&
      open &&
      !rootRef.current?.contains(document.activeElement)
    ) {
      rootRef.current?.focus({ preventScroll: true });
    }
  }, [active, selected, open]);
  const status = copy.team.status[member.status];
  const bots = useBotsStore((state) => state.bots);
  const bot = botOf(member, bots);
  const now = useNow();
  const running = useTerminalStore((state) =>
    runningLabelOf(member, state.sessions, now),
  );

  const title = (
    <div className="flex h-5 items-center gap-1.5">
      {hasChildren && (
        <TooltipIconButton
          label={
            expanded
              ? copy.team.collapse(member.role)
              : copy.team.expand(member.role)
          }
          aria-expanded={expanded}
          className="size-5 shrink-0"
          onClick={(event) => {
            event.stopPropagation();
            void useTeamStore.getState().toggle(member.id);
          }}
        >
          <CaretRightIcon
            className={cn("transition-transform", expanded && "rotate-90")}
          />
        </TooltipIconButton>
      )}
      {member.kind === "bot" ? (
        <BotAvatar
          seed={member.botId}
          name={member.role}
          color={bot?.color ?? "graphite"}
          size="xs"
        />
      ) : !member.harness && member.sessionId ? (
        <TerminalWindowIcon aria-hidden className="size-4 shrink-0" />
      ) : (
        <AgentBrandIcon harness={member.harness} className="size-4 shrink-0" />
      )}
      <span className="min-w-0 flex-1 truncate font-semibold">
        {member.role}
      </span>
      <WindowClaimOwnerBadge claim={teamMemberWindowClaim(member)} />
      {/* Capped at 60% of the row: a long model name is cut, and the role keeps the rest. */}
      <span className="min-w-0 max-w-[60%] truncate text-meta text-muted-foreground">
        {engineOf(member, bots)}
      </span>
    </div>
  );

  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <div
          role="group"
          aria-label={copy.team.rowLabel(member.role, status, running)}
          ref={rootRef}
          data-team-id={member.id}
          data-selected={selected ? "true" : undefined}
          tabIndex={0}
          onClick={(event) => {
            // Working in the terminal makes it active without replacing the tools in the side panel.
            const inTerminal =
              event.target instanceof Element &&
              event.target.closest("[data-terminal-font-family]") !== null;
            useTeamStore
              .getState()
              .select(member.id, { revealContext: !inTerminal });
          }}
          // An open node's body is the terminal: a double click there selects a word, and does nothing to the node.
          onDoubleClick={open ? undefined : onOpen}
          onKeyDownCapture={(event) => {
            // Shift+Escape closes the terminal from anywhere in the card, the terminal included: it is taken before the
            // terminal reads the key.
            if (open && event.key === "Escape" && event.shiftKey) {
              event.preventDefault();
              event.stopPropagation();
              close();
            }
          }}
          onKeyDown={(event) => {
            // Escape belongs to the agent inside its terminal; anywhere else it closes the terminal.
            if (
              open &&
              event.key === "Escape" &&
              !(event.target as Element).closest(".xterm")
            ) {
              event.preventDefault();
              // Stopped here, so the pick stays on the card: Escape only closes the terminal.
              event.stopPropagation();
              close();
              return;
            }
            // Keys from the chevron belong to it, not to the card.
            if (event.target !== event.currentTarget) return;
            if (event.key === "Enter") {
              useTeamStore.getState().select(member.id);
              onOpen();
            } else if (
              event.key === "ContextMenu" ||
              (event.shiftKey && event.key === "F10")
            ) {
              // Browsers do not send a context-menu event for these keys everywhere, so open it here, at the card's centre.
              event.preventDefault();
              const box = event.currentTarget.getBoundingClientRect();
              event.currentTarget.dispatchEvent(
                new MouseEvent("contextmenu", {
                  bubbles: true,
                  cancelable: true,
                  clientX: box.left + box.width / 2,
                  clientY: box.top + box.height / 2,
                }),
              );
            } else if (
              event.altKey &&
              member.parentId !== null &&
              (event.key === "ArrowDown" || event.key === "ArrowUp")
            ) {
              // Alt+Down moves the card one row down, Alt+Up one row up; it never leaves the row under its parent.
              event.preventDefault();
              const store = useTeamStore.getState();
              store.setExtraRows(
                member.id,
                (store.extraRows[member.id] ?? 0) +
                  (event.key === "ArrowDown" ? 1 : -1),
              );
            }
          }}
          className={cn(
            "group flex size-full flex-col gap-2 overflow-hidden rounded-lg border bg-card p-2.5 text-ui text-card-foreground shadow-[0_3px_9px_rgb(0_0_0/0.2)] outline-none focus-visible:ring-2 focus-visible:ring-ring/60",
            selected
              ? "border-agent/60 bg-agent/[0.07] ring-1 ring-agent/15"
              : "border-border hover:border-muted-foreground/50",
            open && "gap-0 p-0",
          )}
        >
          {open ? (
            <>
              <div
                className="flex h-9 shrink-0 items-center gap-2 border-b px-3"
                onDoubleClick={(event) => {
                  event.stopPropagation();
                  onFocusTerminal();
                }}
              >
                {title}
                {canFocus && (
                  <TooltipIconButton
                    label={
                      focused ? copy.team.exitFocus : copy.team.focusTerminal
                    }
                    data-team-focus-toggle
                    shortcut={shortcutLabel("toggleTerminalFocus")}
                    aria-keyshortcuts={
                      isMacPlatform() ? "Meta+Shift+F" : "Control+Shift+F"
                    }
                    className="ml-auto shrink-0"
                    onClick={(event) => {
                      event.stopPropagation();
                      useTeamStore
                        .getState()
                        .focusTerminal(focused ? null : member.id);
                    }}
                  >
                    {focused ? <CornersInIcon /> : <CornersOutIcon />}
                  </TooltipIconButton>
                )}
                <TooltipIconButton
                  label={
                    member.kind === "bot"
                      ? copy.team.closeChat
                      : copy.team.closeTerminal
                  }
                  className={cn("shrink-0", !canFocus && "ml-auto")}
                  onClick={close}
                >
                  <XIcon />
                </TooltipIconButton>
              </div>
              {/* A press in the body is for the terminal or the chat, not a drag of the card. */}
              <div
                className="flex min-h-0 flex-1 flex-col"
                onPointerDown={(event) => event.stopPropagation()}
              >
                <TeamNodeBody
                  member={member}
                  active={active}
                  onScreen={onScreen}
                  resizeLive={resizeLive}
                />
              </div>
            </>
          ) : (
            <>
              {title}

              <p className="line-clamp-2 text-nested text-muted-foreground">
                {hasTask(member) ? member.task : copy.team.noTask}
              </p>

              {/* Status on the left, the time and the diff on the right, as in the reference: no tags. */}
              <div className="mt-auto flex h-6 items-center gap-1.5 text-meta text-muted-foreground">
                <TeamStatusIcon status={member.status} />
                <span className="min-w-0 truncate">{status}</span>
                {member.status === "needsYou" && (
                  <span className="shrink-0 rounded-sm bg-muted px-1.5 text-attention">
                    {copy.team.needsYouBadge}
                  </span>
                )}
                <span className="ml-auto flex shrink-0 items-center gap-1.5 font-mono tabular-nums">
                  {(member.added > 0 || member.removed > 0) && (
                    <>
                      <span className="text-diff-added">+{member.added}</span>
                      <span className="text-diff-removed">
                        −{member.removed}
                      </span>
                    </>
                  )}
                  {running !== null && <span>{running}</span>}
                </span>
                {canOpen && (
                  <TooltipIconButton
                    label={copy.team.openTerminal}
                    className="size-6 shrink-0 text-muted-foreground"
                    onClick={(event) => {
                      event.stopPropagation();
                      onOpen();
                    }}
                  >
                    <TerminalWindowIcon />
                  </TooltipIconButton>
                )}
              </div>
            </>
          )}
        </div>
      </ContextMenuTrigger>
      <TeamMemberContextMenu member={member} hasChildren={hasChildren} />
    </ContextMenu>
  );
}

/** One member's card. Memoised: a glide re-renders the canvas on every frame, but a card only when its own props change. */
export const TeamNodeCard = memo(TeamNodeCardBase);
