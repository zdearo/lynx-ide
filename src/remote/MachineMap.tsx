import { useEffect, useRef, useState } from "react";
import {
  CornersOutIcon,
  DesktopIcon,
  MagnifyingGlassIcon,
  MinusIcon,
  PlusIcon,
} from "@phosphor-icons/react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";
import { useHostChats } from "@/remote/host-chats";
import { HostDot } from "@/remote/MachineBadge";
import type { Host } from "@/remote/remote-contract";
import { SidebarEntityIcon } from "@/sidebar-icons/SidebarEntityIcon";
import { machineCopy as copy } from "@/ui-copy/machines";
import { remoteCopy } from "@/ui-copy/remote";

// The drawing, in rem: this computer, the label on each line, then the machines.
const WIDTH = 44;
const ROW = 6.5;
const TOP = 3;
const FROM = 13;
const LABEL = 17;
const LABEL_WIDTH = 6;
const CARD = 27;
const MIN_ZOOM = 0.5;
const MAX_ZOOM = 2;

const STILL = { zoom: 1, x: 0, y: 0 };

const line = (status: Host["status"]) =>
  status === "connected"
    ? { tone: "text-live", dash: undefined }
    : status === "connecting" || status === "reconnecting"
      ? { tone: "text-muted-foreground", dash: undefined }
      : { tone: "text-muted-foreground", dash: "4 4" };

/** Every machine around this computer; drag to move, Ctrl/Cmd + wheel to zoom. */
export function MachineMap({
  hosts,
  open,
  onToggle,
}: {
  hosts: Host[];
  open: string | null;
  onToggle: (id: string) => void;
}) {
  const [query, setQuery] = useState("");
  const [view, setView] = useState(STILL);
  const [fit, setFit] = useState(1);
  const canvas = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; y: number }>(null);

  const needle = query.trim().toLowerCase();
  const shown = hosts.filter((host) =>
    `${host.label} ${host.alias}`.toLowerCase().includes(needle),
  );
  const height = TOP + Math.max(shown.length, 2) * ROW;
  const middle = TOP + (height - TOP) / 2;
  const row = (index: number) =>
    shown.length === 1 ? middle : TOP + index * ROW + ROW / 2;

  const zoomBy = (factor: number) =>
    setView((now) => ({
      ...now,
      zoom: Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, now.zoom * factor)),
    }));

  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const measure = () => {
      const rem = parseFloat(
        getComputedStyle(document.documentElement).fontSize,
      );
      if (element.clientWidth)
        setFit(Math.min(1, element.clientWidth / (WIDTH * rem)));
    };
    // Plain scrolling stays the page's; React's wheel listener cannot stop the zoom of the page.
    const wheel = (event: WheelEvent) => {
      if (!event.ctrlKey && !event.metaKey) return;
      event.preventDefault();
      zoomBy(event.deltaY < 0 ? 1.1 : 1 / 1.1);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    element.addEventListener("wheel", wheel, { passive: false });
    return () => {
      observer.disconnect();
      element.removeEventListener("wheel", wheel);
    };
  }, []);

  const connected = hosts.filter((host) => host.status === "connected").length;

  return (
    <div className="grid min-w-0 overflow-hidden rounded-lg bg-muted/40">
      <div className="p-3">
        <div className="relative w-64 max-w-full">
          <MagnifyingGlassIcon
            aria-hidden="true"
            className="pointer-events-none absolute top-1/2 left-2 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            type="search"
            aria-label={copy.find}
            placeholder={copy.find}
            className="pl-8"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        </div>
      </div>

      <div
        ref={canvas}
        className="relative cursor-grab touch-none overflow-hidden bg-background text-muted-foreground/25 active:cursor-grabbing"
        style={{
          height: `${height * fit}rem`,
          backgroundImage: "radial-gradient(currentColor 1px, transparent 1px)",
          backgroundSize: "1.75rem 1.75rem",
        }}
        onPointerDown={(event) => {
          if ((event.target as Element).closest("button")) return;
          event.currentTarget.setPointerCapture(event.pointerId);
          drag.current = {
            x: event.clientX - view.x,
            y: event.clientY - view.y,
          };
        }}
        onPointerMove={(event) => {
          const from = drag.current;
          if (!from) return;
          setView((now) => ({
            ...now,
            x: event.clientX - from.x,
            y: event.clientY - from.y,
          }));
        }}
        onPointerUp={() => (drag.current = null)}
        onPointerCancel={() => (drag.current = null)}
      >
        <div
          className="absolute top-0 left-1/2 origin-top text-foreground"
          style={{
            width: `${WIDTH}rem`,
            height: `${height}rem`,
            marginLeft: `-${WIDTH / 2}rem`,
            transform: `translate(${view.x}px, ${view.y}px) scale(${fit * view.zoom})`,
          }}
        >
          <span className="absolute top-3 left-4 text-meta text-muted-foreground">
            {copy.thisApp}
          </span>
          <span
            className="absolute top-3 text-meta text-muted-foreground"
            style={{ left: `${CARD}rem` }}
          >
            {copy.title}
          </span>
          <svg
            aria-hidden="true"
            className="absolute inset-0 size-full"
            viewBox={`0 0 ${WIDTH} ${height}`}
          >
            {shown.map((host, index) => {
              const y = row(index);
              const bend = (FROM + LABEL) / 2;
              const { tone, dash } = line(host.status);
              return (
                <path
                  key={host.id}
                  d={`M${FROM} ${middle}C${bend} ${middle} ${bend} ${y} ${LABEL} ${y}H${CARD}`}
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.5"
                  strokeDasharray={dash}
                  vectorEffect="non-scaling-stroke"
                  className={tone}
                />
              );
            })}
          </svg>
          <div
            className="absolute left-4 flex h-12 -translate-y-1/2 items-center gap-2 rounded-full bg-card px-4 text-ui font-medium"
            style={{ top: `${middle}rem`, width: `${FROM - 1}rem` }}
          >
            <DesktopIcon aria-hidden="true" />
            {copy.thisComputer}
          </div>
          {shown.map((host, index) => (
            <div key={host.id}>
              <span
                className={cn(
                  "absolute -translate-y-1/2 rounded-full bg-muted py-0.5 text-center text-meta",
                  line(host.status).tone,
                )}
                style={{
                  top: `${row(index)}rem`,
                  left: `${LABEL}rem`,
                  width: `${LABEL_WIDTH}rem`,
                }}
              >
                {copy.ssh.title}
              </span>
              <MapNode
                host={host}
                selected={host.id === open}
                top={row(index)}
                onClick={() => onToggle(host.id)}
              />
            </div>
          ))}
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2">
        <ul className="flex flex-wrap gap-4 text-meta text-muted-foreground">
          {(["connected", "connecting", "offline"] as const).map((phase) => (
            <li key={phase} className="flex items-center gap-1.5">
              <svg
                aria-hidden="true"
                className={cn("h-1 w-5", line(phase).tone)}
              >
                <line
                  x1="0"
                  y1="50%"
                  x2="100%"
                  y2="50%"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeDasharray={line(phase).dash}
                />
              </svg>
              {remoteCopy.hostPhase[phase]}
            </li>
          ))}
        </ul>
        <div className="flex gap-1">
          <TooltipIconButton
            label={copy.zoomOut}
            size="icon-sm"
            onClick={() => zoomBy(1 / 1.25)}
          >
            <MinusIcon aria-hidden="true" />
          </TooltipIconButton>
          <TooltipIconButton
            label={copy.zoomIn}
            size="icon-sm"
            onClick={() => zoomBy(1.25)}
          >
            <PlusIcon aria-hidden="true" />
          </TooltipIconButton>
          <TooltipIconButton
            label={copy.fit}
            size="icon-sm"
            onClick={() => setView(STILL)}
          >
            <CornersOutIcon aria-hidden="true" />
          </TooltipIconButton>
        </div>
      </div>

      <p role="status" className="px-4 pb-3 text-ui">
        {copy.summary(hosts.length, connected)}
      </p>
    </div>
  );
}

function MapNode({
  host,
  selected,
  top,
  onClick,
}: {
  host: Host;
  selected: boolean;
  top: number;
  onClick: () => void;
}) {
  const chats = useHostChats(host.id);
  const waiting = chats.filter((chat) => chat.waiting).length;
  const phase = host.status ?? "offline";
  return (
    <Button
      variant="ghost"
      aria-pressed={selected}
      className={cn(
        "absolute h-20 -translate-y-1/2 justify-start gap-3 rounded-lg bg-card px-3 font-normal active:not-aria-[haspopup]:-translate-y-1/2",
        selected && "bg-sidebar-accent",
      )}
      style={{
        top: `${top}rem`,
        left: `${CARD}rem`,
        width: `${WIDTH - CARD - 1}rem`,
      }}
      onClick={onClick}
    >
      <span className="relative grid size-9 shrink-0 place-items-center rounded-md bg-muted">
        <SidebarEntityIcon kind="host" id={host.id} />
        <span className="absolute -right-0.5 -bottom-0.5 flex">
          <HostDot phase={phase} />
        </span>
      </span>
      <span className="grid min-w-0 flex-1 text-left">
        <span title={host.label} className="truncate text-ui font-semibold">
          {host.label}
        </span>
        <span className="truncate text-meta text-muted-foreground">
          {copy.counts(chats.length - waiting, waiting) ||
            remoteCopy.hostPhase[phase]}
        </span>
      </span>
    </Button>
  );
}
