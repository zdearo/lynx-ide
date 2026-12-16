import {
  AndroidLogoIcon,
  CircleNotchIcon,
  PlugsIcon,
  PowerIcon,
} from "@phosphor-icons/react";
import {
  memo,
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react";
import { toast } from "sonner";

import type { EmulatorSession } from "@/emulator/emulator-api";
import { EmulatorSurface } from "@/emulator/EmulatorSurface";
import { useEmulatorStore } from "@/emulator/emulator-store";
import { useDocumentVisible } from "@/emulator/use-document-visible";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { TerminalWindowIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { TeamMediaCard } from "@/team/TeamMediaCard";
import type { TeamMember } from "@/team/team-fixtures";
import { emulatorCopy } from "@/ui-copy/emulator";

export interface TeamEmulatorNodeProps {
  session: EmulatorSession;
  selected: boolean;
  minimized: boolean;
  focused: boolean;
  /** Whether the interactive surface should be mounted. */
  renderSurface: boolean;
  active: boolean;
  visible: boolean;
  /** Live agent members linked to this device for full control. */
  linkedMembers?: readonly TeamMember[];
  onSelect: () => void;
  onToggleMinimized: () => void;
  onToggleFocus: () => void;
  onDragStart: (event: ReactPointerEvent<HTMLDivElement>) => void;
}

const text = emulatorCopy.emulator.node;

function statusDotClass(session: EmulatorSession): string {
  switch (session.state) {
    case "connected":
      return "bg-live";
    case "starting":
    case "booting":
      return "animate-pulse bg-agent motion-reduce:animate-none";
    case "error":
      return "bg-destructive";
    case "disconnected":
    case "suspended":
      return "border border-muted-foreground bg-transparent";
    case "stopping":
    case "stopped":
    default:
      return "border border-muted-foreground bg-transparent";
  }
}

function actionError(title: string, error: unknown): void {
  toast.error(title, { description: errorMessage(error) });
}

/** One Android emulator session on the Team map: shared media card shell plus the interactive surface. */
function TeamEmulatorNodeBase({
  session,
  selected,
  minimized,
  focused,
  renderSurface,
  active,
  visible,
  linkedMembers = [],
  onSelect,
  onToggleMinimized,
  onToggleFocus,
  onDragStart,
}: TeamEmulatorNodeProps) {
  const title =
    session.deviceName.trim() || session.title?.trim() || text.untitled;
  const stateLabel = text.state[session.state];
  const cardRef = useRef<HTMLDivElement>(null);
  const [inView, setInView] = useState(true);
  const documentVisible = useDocumentVisible();
  const managed = session.managed === true;
  const effectivelyVisible = visible && inView && documentVisible;

  // The card stays mounted while suspended, so this observer keeps detecting camera exit and re-entry.
  useEffect(() => {
    const card = cardRef.current;
    if (!card || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(
      (entries) => {
        const entry = entries[entries.length - 1];
        if (!entry) return;
        const next = entry.isIntersecting;
        setInView((previous) => (previous === next ? previous : next));
      },
      { threshold: 0 },
    );
    observer.observe(card);
    return () => observer.disconnect();
  }, []);

  // Visibility is the only trigger: backend suspension updates do not re-run this effect.
  useEffect(() => {
    void useEmulatorStore
      .getState()
      .setSessionVisible(session.id, effectivelyVisible);
  }, [effectivelyVisible, session.id]);

  const disconnect = () => {
    void useEmulatorStore
      .getState()
      .disconnectSession(session.id)
      .catch((error: unknown) =>
        actionError(text.messages.disconnectFailed, error),
      );
  };

  const stop = () => {
    void useEmulatorStore
      .getState()
      .stopSession(session.id)
      .catch((error: unknown) => actionError(text.messages.stopFailed, error));
  };

  const reconnect = () => {
    void useEmulatorStore
      .getState()
      .reconnectSession(session.id)
      .catch((error: unknown) =>
        actionError(text.messages.reconnectFailed, error),
      );
  };

  const resume = () => {
    void useEmulatorStore
      .getState()
      .resumeSession(session.id)
      .catch((error: unknown) =>
        actionError(text.messages.reconnectFailed, error),
      );
  };

  const disconnected = session.state === "disconnected";
  const suspended = session.state === "suspended";
  const failed = session.state === "error";
  const connecting =
    session.state === "starting" || session.state === "booting";
  const stopping = session.state === "stopping";
  const live = session.state === "connected";

  const extras = (
    <>
      <span
        role="status"
        data-emulator-status={session.state}
        title={session.error ?? stateLabel}
        className="flex min-w-0 max-w-28 shrink items-center gap-1 rounded-sm bg-muted px-1.5 py-px text-meta text-muted-foreground"
      >
        <span
          aria-hidden="true"
          className={cn(
            "size-1.5 shrink-0 rounded-full",
            statusDotClass(session),
          )}
        />
        <span className="min-w-0 truncate">{stateLabel}</span>
      </span>
      {linkedMembers.length > 0 && (
        <span
          data-emulator-linked={linkedMembers
            .map((member) => member.id)
            .join(",")}
          aria-label={text.access(
            linkedMembers.map((member) => member.role).join(", "),
          )}
          title={text.access(
            linkedMembers.map((member) => member.role).join(", "),
          )}
          className="flex shrink-0 items-center gap-1"
        >
          {linkedMembers.slice(0, 2).map((member) => (
            <span
              key={member.id}
              data-emulator-linked-member={member.id}
              className="flex max-w-20 items-center gap-1 rounded-sm bg-agent/15 px-1.5 py-px text-meta text-foreground"
            >
              {member.kind === "agent" && member.harness !== null ? (
                <AgentBrandIcon
                  harness={member.harness}
                  aria-hidden="true"
                  className="size-3 shrink-0"
                />
              ) : (
                <TerminalWindowIcon
                  aria-hidden="true"
                  className="size-3 shrink-0"
                />
              )}
              <span className="min-w-0 truncate">{member.role}</span>
            </span>
          ))}
          {linkedMembers.length > 2 && (
            <span className="rounded-sm bg-muted px-1.5 py-px text-meta text-muted-foreground tabular-nums">
              +{linkedMembers.length - 2}
            </span>
          )}
        </span>
      )}
      <TooltipIconButton
        label={text.disconnect}
        className="size-6 shrink-0"
        disabled={(!live && !suspended) || stopping}
        onPointerDown={(event) => event.stopPropagation()}
        onClick={(event) => {
          event.stopPropagation();
          disconnect();
        }}
      >
        <PlugsIcon aria-hidden="true" className="size-3.5" />
      </TooltipIconButton>
      <TooltipIconButton
        label={managed ? text.stop : text.stopExternal}
        className="size-6 shrink-0 hover:bg-destructive/15 hover:text-destructive"
        disabled={stopping}
        onPointerDown={(event) => event.stopPropagation()}
        onClick={(event) => {
          event.stopPropagation();
          stop();
        }}
      >
        <PowerIcon aria-hidden="true" className="size-3.5" />
      </TooltipIconButton>
    </>
  );

  const statePanel = (content: ReactNode) => (
    <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2 bg-muted/30 px-5 py-4 text-center">
      {content}
    </div>
  );

  let body: ReactNode;
  if (live) {
    body = renderSurface ? (
      <EmulatorSurface
        key={session.id}
        session={session}
        active={active}
        visible={effectivelyVisible}
        className="rounded-b-lg"
        onActivate={onSelect}
      />
    ) : (
      <div className="flex min-h-0 flex-1 items-center justify-center px-4 text-center text-meta text-muted-foreground">
        {text.hidden}
      </div>
    );
  } else if (disconnected) {
    body = statePanel(
      <>
        <p className="text-ui font-medium">{text.messages.disconnectedTitle}</p>
        <p className="max-w-64 text-meta text-muted-foreground">
          {text.messages.disconnectedBody}
        </p>
        <button
          type="button"
          className="mt-1 rounded-md border border-hairline bg-sidebar px-2.5 py-1 text-meta text-foreground hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
          onClick={reconnect}
        >
          {text.reconnect}
        </button>
      </>,
    );
  } else if (suspended) {
    body = statePanel(
      <>
        <p className="text-ui font-medium">{text.messages.suspendedTitle}</p>
        <p className="max-w-64 text-meta text-muted-foreground">
          {text.messages.suspendedBody}
        </p>
        <button
          type="button"
          className="mt-1 rounded-md border border-hairline bg-sidebar px-2.5 py-1 text-meta text-foreground hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
          onClick={resume}
        >
          {text.resume}
        </button>
      </>,
    );
  } else if (failed) {
    body = statePanel(
      <>
        <p className="text-ui font-medium">{text.messages.errorTitle}</p>
        {session.error && (
          <p className="max-w-64 wrap-anywhere text-meta text-destructive">
            {session.error}
          </p>
        )}
        <button
          type="button"
          className="mt-1 rounded-md border border-hairline bg-sidebar px-2.5 py-1 text-meta text-foreground hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
          onClick={reconnect}
        >
          {text.retry}
        </button>
      </>,
    );
  } else if (connecting) {
    body = statePanel(
      <>
        <CircleNotchIcon
          aria-hidden="true"
          className="size-5 animate-spin text-muted-foreground motion-reduce:animate-none"
        />
        <p className="text-ui font-medium">{text.messages.startingTitle}</p>
        <p className="max-w-64 text-meta text-muted-foreground">
          {text.messages.startingBody}
        </p>
      </>,
    );
  } else if (stopping) {
    body = statePanel(
      <>
        <CircleNotchIcon
          aria-hidden="true"
          className="size-5 animate-spin text-muted-foreground motion-reduce:animate-none"
        />
        <p className="text-ui font-medium">{text.messages.stopping}</p>
      </>,
    );
  } else {
    body = statePanel(
      <p className="text-meta text-muted-foreground">{stateLabel}</p>,
    );
  }

  return (
    <TeamMediaCard
      ariaLabel={text.label(title)}
      title={title}
      icon={
        <AndroidLogoIcon
          aria-hidden="true"
          weight="regular"
          className="size-3.5 shrink-0 text-muted-foreground"
        />
      }
      extras={extras}
      selected={selected}
      minimized={minimized}
      focused={focused}
      minimizeLabel={text.minimize(title)}
      restoreLabel={text.restore(title)}
      focusLabel={text.focus(title)}
      exitFocusLabel={text.exitFocus}
      rootData={{
        "data-emulator-node": session.id,
        "data-emulator-device": session.deviceId,
        "data-emulator-state": session.state,
      }}
      dragHandleData={{ "data-emulator-node-drag-handle": "" }}
      rootRef={cardRef}
      onSelect={onSelect}
      onToggleMinimized={onToggleMinimized}
      onToggleFocus={onToggleFocus}
      onDragStart={onDragStart}
    >
      {body}
    </TeamMediaCard>
  );
}

export const TeamEmulatorNode = memo(TeamEmulatorNodeBase);
