import cytoscape from "cytoscape";
import { toast } from "sonner";
import { createStore } from "zustand";

import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { TeamNote } from "@/bindings";
import {
  useBrowserReveal,
  type BrowserRevealPending,
} from "@/browser/hub/browser-reveal";
import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type PointerEvent,
} from "react";
import { webglBudget } from "@/terminal/terminal-renderer";
import {
  createTerminalViewport,
  TerminalViewport,
} from "@/terminal/terminal-viewport";

import type { TeamMember } from "@/team/team-fixtures";
import {
  boxOf,
  cardTransform,
  centreOf,
  clampSize,
  clampTerminalSize,
  cornerOf,
  focusOf,
  fitView,
  handleAnchor,
  isInView,
  OPPOSITE_HANDLE,
  sizeOf,
  TERMINAL_DEFAULT_SIZE,
  type CardSize,
  type HandleName,
} from "@/team/team-canvas-model";
import {
  TOP_LEVEL,
  extraRowsAt,
  siblingOrderAt,
  teamLayout,
  type SiblingOrder,
  type TeamPosition,
} from "@/team/team-layout";
import { isValidConnection, pairKey, type TeamPair } from "@/team/team-pairs";
import { pushApart, type PushItem } from "@/team/team-push";
import { canOrchestrate, linkOf } from "@/team/team-hierarchy";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { TeamMapActions, TeamZoomControls } from "@/team/TeamMapControls";
import {
  browserLayoutSize,
  browserNodeId,
  browserNodeSize,
  browserTabIdOf,
  clampBrowserSize,
  openBrowserTab,
  placeBrowserNodes,
  resolveBrowserCorner,
  resolveBrowserTabId,
  saveBrowserNodeLayout,
  useBrowserMapStore,
  useBrowserMemberLinks,
  useWorkspaceBrowserTabs,
  type BrowserMemberLink,
  type BrowserNodeLayout,
  type BrowserObstacle,
} from "@/team/team-browser";
import { TeamBrowserNode } from "@/team/TeamBrowserNode";
import { TeamEmulatorNode } from "@/emulator/TeamEmulatorNode";
import {
  clampEmulatorSize,
  eligibleEmulatorMembers,
  emulatorLayoutSize,
  emulatorNodeId,
  emulatorNodeSize,
  emulatorSessionIdOf,
  isEmulatorSessionLinkable,
  placeEmulatorNodes,
  resolveEmulatorCorner,
  saveEmulatorNodeLayout,
  useEmulatorMapStore,
  useEmulatorMemberLinks,
  type EmulatorNodeLayout,
} from "@/emulator/team-emulator";
import {
  useEmulatorStore,
  useWorktreeEmulatorSessions,
} from "@/emulator/emulator-store";
import { TeamNodeCard } from "@/team/TeamNodeCard";
import { TeamNodeSearch, type TeamSearchTarget } from "@/team/TeamNodeSearch";
import { TeamNoteNode } from "@/team/TeamNoteNode";
import {
  NOTE_WIDTH,
  noteEdgesOf,
  noteNameOf,
  noteNodeId,
  noteSlotAt,
  notePortsOf,
  topRowLefts,
  TOP_ROW_Y,
  type NoteSlot,
} from "@/team/team-note-placement";
import {
  linkCandidates,
  linkedMemberIds,
  type NoteLink,
} from "@/team/team-note-links";
import { noteSegments, routeNoteLink } from "@/team/team-note-route";
import { waitEdgesOf } from "@/team/team-waits";
import { shouldFollowTerminalOpen, useTeamStore } from "@/team/team-store";
import {
  TEAM_CARD_MOTION_MS,
  useGlidedPositions,
} from "@/team/use-glided-positions";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { markPerformanceActivity } from "@/settings/performance-probe";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";

// Memoised at the use site: their props (or none) do not change when a card is resized, so a resize frame must not re-render their tooltips.
const MemoTeamMapActions = memo(TeamMapActions);
const MemoTeamZoomControls = memo(TeamZoomControls);
const MemoTeamNodeSearch = memo(TeamNodeSearch);
const MemoTeamNoteNode = memo(TeamNoteNode);

/**
 * Empty space around the team when the map fits the screen, in screen pixels: a side gap, and a top and a bottom one
 * that keep the team clear of the bars over the map's corners.
 */
const FIT_PADDING = { x: 18, y: 52 };
/** The largest zoom a fit takes: a small team stays at the size of a card, as in the reference. */
const FIT_MAX_ZOOM = 1.1;
/** Fallbacks for the context panel's width and margin, for when TerminalWorkspace has not set them on the surface. */
const CONTEXT_PANEL_WIDTH = 282;
const CONTEXT_PANEL_EDGE = 17;
const NO_BROWSER_LAYOUTS: Record<string, BrowserNodeLayout> = {};
const NO_EMULATOR_LAYOUTS: Record<string, EmulatorNodeLayout> = {};
const NO_LINKED_MEMBERS: TeamMember[] = [];
/** The map's dots: one every 22 px, offset by 11 px, fixed to the map. */
const DOT_GRID: CSSProperties = {
  backgroundImage:
    "radial-gradient(circle, color-mix(in oklab, var(--foreground) 9%, transparent) 1px, transparent 1.1px)",
  backgroundSize: "22px 22px",
  backgroundPosition: "11px 11px",
};
/** How far the pointer must move before a press on a card is a drag, in screen pixels. */
const DRAG_THRESHOLD = 4;
const TERMINAL_CAMERA_MS = 280;
const CARD_OPEN_EASING = "ease-in-out" as const;

function sameIds(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((id, index) => id === b[index]);
}

function reducedMotion(): boolean {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/** Keeps the canvas pan on physical pixel boundaries once a pan or zoom settles, so DOM media stays crisp. */
function snapPanToPhysicalPixels(cy: cytoscape.Core): void {
  const dpr = typeof window === "undefined" ? 1 : window.devicePixelRatio || 1;
  if (!Number.isFinite(dpr) || dpr <= 0) return;
  const zoom = cy.zoom();
  const pan = cy.pan();
  const x = Math.round(pan.x * dpr) / dpr;
  const y = Math.round(pan.y * dpr) / dpr;
  if (Math.abs(x - pan.x) < 1e-6 && Math.abs(y - pan.y) < 1e-6) return;
  cy.viewport({ zoom, pan: { x, y } });
}

/**
 * The room the context panel takes at the map's right edge: its width and its margin, as TerminalWorkspace sets them on
 * the surface. A fit reads them when it runs, never on a frame.
 */
function contextRoom(element: HTMLElement): number {
  const style = getComputedStyle(element);
  const width = parseFloat(style.getPropertyValue("--workspace-context-width"));
  const edge = parseFloat(style.getPropertyValue("--workspace-context-edge"));
  return (
    (Number.isFinite(width) ? width : CONTEXT_PANEL_WIDTH) +
    (Number.isFinite(edge) ? edge : CONTEXT_PANEL_EDGE)
  );
}

/** The part of the map a fit may use: the map, less the context panel's room when `reserve` asks for it. */
function fitArea(element: HTMLElement, reserve: boolean): CardSize {
  return {
    width: Math.max(
      element.clientWidth - (reserve ? contextRoom(element) : 0),
      100,
    ),
    height: element.clientHeight,
  };
}

/** Fits every card in the part of the map that `reserve` keeps clear of the context panel. */
function fitTeam(cy: cytoscape.Core, element: HTMLElement, reserve: boolean) {
  const boxes = cy
    .nodes()
    .map((node) =>
      boxOf(node.position(), { width: node.width(), height: node.height() }),
    );
  const view = fitView(boxes, fitArea(element, reserve), FIT_PADDING, {
    min: cy.minZoom(),
    max: FIT_MAX_ZOOM,
  });
  cy.viewport({ zoom: view.zoom, pan: view.pan });
}

/**
 * A card's size changed: it takes the new size at once, so its layout (and its terminal's) is final from the start, and
 * a scale from the old size plays over that box. The scale is composed with the card's own transform, which places it.
 */
function animateSize(
  card: HTMLElement | undefined,
  from: CardSize,
  to: CardSize,
) {
  if (!card || reducedMotion()) return;
  card.animate(
    [
      {
        transform: `scale(${from.width / to.width}, ${from.height / to.height})`,
      },
      { transform: "scale(1, 1)" },
    ],
    {
      duration: TEAM_CARD_MOTION_MS,
      easing: CARD_OPEN_EASING,
      composite: "accumulate",
    },
  );
}

/**
 * A CSS colour in the form Cytoscape reads. Cytoscape parses rgb and hex only, and the tokens are oklch, so the browser
 * paints the colour on a pixel and the pixel is read back as rgb. A browser that cannot paint it keeps the fallback.
 */
function cssColor(value: string, fallback: string): string {
  if (!CSS.supports("color", value)) return fallback;
  const probe = document.createElement("span");
  probe.style.color = value;
  document.body.append(probe);
  const css = getComputedStyle(probe).color;
  probe.remove();
  const context = document.createElement("canvas").getContext("2d");
  if (!css || !context) return fallback;
  const sentinel = "#010203";
  context.fillStyle = sentinel;
  context.fillStyle = css;
  if (context.fillStyle === sentinel) return fallback;
  context.fillRect(0, 0, 1, 1);
  const [r, g, b, a] = context.getImageData(0, 0, 1, 1).data;
  return a === 255
    ? `rgb(${r}, ${g}, ${b})`
    : `rgba(${r}, ${g}, ${b}, ${(a / 255).toFixed(3)})`;
}

/** The members on the top row, where the layout wants them: the cards the notes take their places among. */
function topRowCardsOf(
  positions: ReadonlyMap<string, TeamPosition>,
  widthOf: (id: string) => number,
): Map<string, { x: number; width: number }> {
  const cards = new Map<string, { x: number; width: number }>();
  for (const [id, corner] of positions) {
    if (corner.y === TOP_ROW_Y)
      cards.set(id, { x: corner.x, width: widthOf(id) });
  }
  return cards;
}

/** Updates the side ports and bends against the same card geometry the canvas uses. */
function routeNoteEdges(cy: cytoscape.Core) {
  const edges = cy.edges("[kind = 'note']");
  if (edges.empty()) return;
  const boxes = new Map(
    cy
      .nodes()
      .map((node) => [
        node.id(),
        boxOf(node.position(), { width: node.width(), height: node.height() }),
      ]),
  );
  cy.batch(() => {
    edges.forEach((edge) => {
      const source = edge.source();
      const target = edge.target();
      const note = boxes.get(source.id());
      const member = boxes.get(target.id());
      if (!note || !member) return;
      const ports = notePortsOf(source.position("x"), target.position("x"));
      const obstacles = [...boxes.values()].filter(
        (box) => box !== note && box !== member,
      );
      const path = routeNoteLink(note, member, obstacles);
      const segments =
        path && noteSegments(path, source.position(), target.position());
      const weights = segments ? segments.weights.join(" ") : "";
      const distances = segments ? segments.distances.join(" ") : "";
      const route = JSON.stringify([
        ports.note,
        Boolean(segments),
        weights,
        distances,
      ]);
      if (edge.scratch("noteRoute") === route) return;
      edge.scratch("noteRoute", route);
      if (!edge.hasClass(`note-${ports.note}`)) {
        edge.removeClass("note-left note-right member-left member-right");
        edge.addClass(`note-${ports.note} member-${ports.member}`);
      }
      if (!segments) {
        edge.style("display", "none");
      } else {
        edge.removeStyle("display");
        edge.style("curve-style", weights ? "segments" : "straight");
        if (weights) {
          edge.style("segment-weights", weights);
          edge.style("segment-distances", distances);
        }
      }
    });
  });
}

function canvasStyle(): cytoscape.StylesheetStyle[] {
  // The lines are a quiet grey; the selected member's line takes the accent.
  const line = cssColor(
    "color-mix(in oklab, var(--foreground) 23%, transparent)",
    "#454545",
  );
  const accent = cssColor(
    "color-mix(in oklab, var(--agent) 55%, var(--muted-foreground))",
    "#b89575",
  );
  const agentLine = cssColor("var(--agent)", "#b89575");
  const ink = cssColor("var(--foreground)", "#ffffff");
  return [
    // Cards are drawn over the canvas; a node here is only where a line starts and ends, so it is the card's size.
    {
      selector: "node",
      style: {
        // The size is the node's data, so a restyle (the theme changes) keeps the size the team draws it at.
        width: "data(w)",
        height: "data(h)",
        opacity: 0,
      },
    },
    {
      selector: "edge",
      style: {
        width: 1.4,
        "line-color": line,
        "curve-style": "taxi",
        "taxi-direction": "downward",
        "target-arrow-shape": "none",
        "source-arrow-shape": "none",
      },
    },
    {
      selector: "edge[kind = 'pair']",
      style: {
        "curve-style": "straight",
        "line-style": "dashed",
        "line-dash-pattern": [1, 6],
      },
    },
    // A note's link is a thin dotted line: it gives the member context, and it is not an orchestration line.
    {
      selector: "edge[kind = 'note']",
      style: {
        width: 1,
        "curve-style": "straight",
        "line-style": "dashed",
        "line-dash-pattern": [2, 3],
        "edge-distances": "node-position",
      },
    },
    {
      selector: "edge[kind = 'note'].note-left",
      style: { "source-endpoint": "-50% 0%" },
    },
    {
      selector: "edge[kind = 'note'].note-right",
      style: { "source-endpoint": "50% 0%" },
    },
    {
      selector: "edge[kind = 'note'].member-left",
      style: { "target-endpoint": "-50% 0%" },
    },
    {
      selector: "edge[kind = 'note'].member-right",
      style: { "target-endpoint": "50% 0%" },
    },
    // A browser belongs to a worker or is shared with members: a quiet dashed tie, solid for its owner.
    {
      selector: "edge[kind = 'browser']",
      style: {
        width: 1.1,
        "curve-style": "straight",
        "line-color": agentLine,
        "line-style": "dashed",
        "line-dash-pattern": [3, 4],
        "target-arrow-shape": "none",
        "source-arrow-shape": "none",
        opacity: 0.75,
      },
    },
    {
      selector: "edge[kind = 'browser'][linkKind = 'owner']",
      style: {
        width: 1.35,
        "line-style": "solid",
        opacity: 0.9,
      },
    },
    // An agent linked to an emulator has full control: a solid tie, removed to revoke.
    {
      selector: "edge[kind = 'emulator']",
      style: {
        width: 1.35,
        "curve-style": "straight",
        "line-color": agentLine,
        "line-style": "solid",
        "target-arrow-shape": "none",
        "source-arrow-shape": "none",
        opacity: 0.9,
      },
    },
    // A wait is a straight line with an arrow head: the hierarchy has none, and a note link is dashed and thin.
    {
      selector: "edge[kind = 'wait']",
      style: {
        width: 1.25,
        "curve-style": "straight",
        "line-color": ink,
        "target-arrow-shape": "triangle",
        "target-arrow-color": ink,
        "arrow-scale": 0.9,
      },
    },
    { selector: "edge.focus", style: { "line-color": accent, width: 1.7 } },
    { selector: "edge:selected", style: { "line-color": accent, width: 1.7 } },
  ];
}

/** The lines the team has: each member's line to its orchestrator, and each pair, between cards that are placed. */
function linesOf(
  members: readonly TeamMember[],
  placed: ReadonlyMap<string, TeamPosition>,
  pairs: readonly TeamPair[],
): cytoscape.ElementDefinition[] {
  const lines: cytoscape.ElementDefinition[] = [];
  for (const member of members) {
    if (
      member.parentId &&
      placed.has(member.parentId) &&
      placed.has(member.id)
    ) {
      lines.push({
        group: "edges",
        data: {
          id: `${member.parentId}-${member.id}`,
          source: member.parentId,
          target: member.id,
          kind: "tree",
        },
      });
    }
  }
  for (const pair of pairs) {
    if (placed.has(pair.from) && placed.has(pair.to)) {
      lines.push({
        group: "edges",
        data: {
          id: pairKey(pair.from, pair.to),
          source: pair.from,
          target: pair.to,
          kind: "pair",
        },
      });
    }
  }
  return lines;
}

// The link point sits exactly on its edge's line, so the resize strip beside it is the same on both sides.
const HANDLE_PLACE: Record<HandleName, string> = {
  top: "top-0 left-1/2 -translate-x-1/2 -translate-y-1/2",
  bottom: "bottom-0 left-1/2 -translate-x-1/2 translate-y-1/2",
  left: "top-1/2 left-0 -translate-x-1/2 -translate-y-1/2",
  right: "top-1/2 right-0 translate-x-1/2 -translate-y-1/2",
};

// The link points: a card's top and bottom ones show on it; the side ones show with the mouse over the card or focus in it.
const HANDLE_STYLE =
  "pointer-events-auto absolute size-2 cursor-crosshair rounded-full border border-muted-foreground/40 bg-card transition-opacity";
const HANDLE_HOVER =
  "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100";

/** A card's handle: it shows with the mouse over the card or focus inside it, and a press on it starts a line. */
function HandleDot({
  handle,
  onStart,
}: {
  handle: HandleName;
  onStart: (event: PointerEvent<HTMLDivElement>) => void;
}) {
  return (
    <div
      aria-hidden
      data-handle={handle}
      onPointerDown={onStart}
      className={cn(
        HANDLE_STYLE,
        HANDLE_PLACE[handle],
        (handle === "left" || handle === "right") && HANDLE_HOVER,
      )}
    />
  );
}

/** A connection point on an emulator card: a button with a name for assistive tech. */
function EmulatorHandleDot({
  handle,
  label,
  onStart,
}: {
  handle: HandleName;
  label: string;
  onStart: (event: PointerEvent<HTMLButtonElement>) => void;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      data-handle={handle}
      data-emulator-handle={handle}
      tabIndex={-1}
      onPointerDown={onStart}
      className={cn(HANDLE_STYLE, HANDLE_PLACE[handle], HANDLE_HOVER, "p-0")}
    />
  );
}

const RESIZE_PLACE: Record<"right" | "bottom" | "corner", string> = {
  right: "top-0 -right-1 h-full w-2 cursor-ew-resize",
  bottom: "-bottom-1 left-0 h-2 w-full cursor-ns-resize",
  corner: "-right-1.5 -bottom-1.5 size-4 cursor-nwse-resize",
};

/** A card's edge that resizes it: an invisible strip on its border, so the card keeps its look. */
function ResizeDot({
  edge,
  onStart,
}: {
  edge: "right" | "bottom" | "corner";
  onStart: (event: PointerEvent<HTMLDivElement>) => void;
}) {
  return (
    <div
      aria-hidden
      data-resize={edge}
      onPointerDown={onStart}
      className={cn("pointer-events-auto absolute", RESIZE_PLACE[edge])}
    />
  );
}

/**
 * The team as a canvas. Cytoscape draws the lines and takes the pan, the zoom and the hit tests on empty space. The
 * cards are DOM laid over it, moved by the same pan and zoom, so a card keeps its own buttons, menus and terminal. A
 * card whose terminal is open is drawn at the terminal's size, and the cards beside it are pushed aside.
 */
export function TeamCanvas({
  members,
  expanded,
  selectedId,
  extraRows,
  siblingOrder,
  pairs,
  selected,
  worktree,
  notes,
  noteLinks,
}: {
  members: readonly TeamMember[];
  expanded: readonly string[];
  selectedId: string | null;
  extraRows: Readonly<Record<string, number>>;
  siblingOrder: SiblingOrder;
  pairs: readonly TeamPair[];
  /** Whether this team is the one on the screen. A team kept hidden keeps its camera and does not fit or take keys. */
  selected: boolean;
  worktree: string;
  /** The team's notes, each drawn as a card on the map. They are apart from the members: they move no card. */
  notes: readonly TeamNote[];
  noteLinks: readonly NoteLink[];
}) {
  const surface = useRef<HTMLDivElement>(null);
  const cards = useRef(new Map<string, HTMLDivElement>());
  const ghost = useRef<HTMLDivElement>(null);
  // The line drawn from a handle to the pointer while a connection is made; read by the canvas's render.
  const linkDraw = useRef<{ anchor: TeamPosition; point: TeamPosition } | null>(
    null,
  );
  const linkLine = useRef<SVGLineElement>(null);
  // Where the ghost goes, read by the canvas's render: kept out of the render itself.
  const spotRef = useRef<TeamPosition | null>(null);
  const canvas = useRef<cytoscape.Core | null>(null);
  const [terminalViewport] = useState(createTerminalViewport);
  // The position that established the current drop preview. The held member follows the pointer directly.
  const [drag, setDrag] = useState<{
    id: string;
    position: TeamPosition;
  } | null>(null);
  // A drop is followed by a click on the same card, which must not select it.
  const dropped = useRef(false);
  // The card being resized and the size it has now; the store keeps the size it ends at.
  const [resizing, setResizing] = useState<{
    id: string;
    size: CardSize;
  } | null>(null);
  // The size each node was last drawn at: a change is animated by a scale of its card in the DOM.
  const sizesDrawn = useRef(new Map<string, CardSize>());
  // The size each card's scale last ended at, read before the paint by the layout effect that starts a change.
  const scaledSizes = useRef(new Map<string, CardSize>());
  // The open terminals, read by the render handler, which is set up once: every member in the expanded map.
  const openRef = useRef<readonly string[]>([]);
  // Only cards crossing the viewport boundary need to render during a pan.
  const [visibleCards] = useState(() =>
    createStore<ReadonlySet<string>>(() => new Set()),
  );
  // The map's area, measured as it changes: the newest open terminal keeps the screen's centre.
  const [area, setArea] = useState<CardSize | null>(null);
  // A camera animation changes the percentage every frame. Only the readout subscribes.
  const [zoomPercent] = useState(() => createStore(() => 100));
  const [searchFocus, setSearchFocus] = useState<{ id: string } | null>(null);
  const hasFramedMap = useRef(false);
  // Focus mode enlarges the existing card without touching the map's pan or zoom.
  const focusedTerminalId = useTeamStore((state) => state.focusedTerminalId);
  const focusedRef = useRef<string | null>(null);
  const browserFocusedRef = useRef<string | null>(null);
  const emulatorFocusedRef = useRef<string | null>(null);
  const knownBrowserTabIds = useRef<ReadonlySet<string>>(new Set());
  const consumedReveal = useRef<BrowserRevealPending | null>(null);
  const revealFrame = useRef<number | null>(null);
  const closedInFocus = useRef(false);
  const contextOpen = useRightPanelStore((state) => state.dockedOpen);
  const root = useRef<HTMLDivElement>(null);

  const browsers = useWorkspaceBrowserTabs(worktree);
  const browserLayouts = useBrowserMapStore(
    (state) => state.layouts[worktree] ?? NO_BROWSER_LAYOUTS,
  );
  const selectedBrowserId = useBrowserMapStore(
    (state) => state.selected[worktree] ?? null,
  );
  const focusedBrowserId = useBrowserMapStore(
    (state) => state.focused[worktree] ?? null,
  );
  const emulators = useWorktreeEmulatorSessions(worktree);
  const terminalSessions = useTerminalStore((state) => state.sessions);
  const emulatorLinks = useEmulatorMemberLinks(worktree, members);
  const emulatorLinkMembers = useMemo(() => {
    const bySession = new Map<string, TeamMember[]>();
    for (const link of emulatorLinks) {
      const list = bySession.get(link.sessionId) ?? [];
      list.push(link.member);
      bySession.set(link.sessionId, list);
    }
    return bySession;
  }, [emulatorLinks]);
  const linkableMemberIds = useMemo(
    () =>
      new Set(
        eligibleEmulatorMembers(members, worktree, terminalSessions).map(
          (member) => member.id,
        ),
      ),
    [members, worktree, terminalSessions],
  );
  const emulatorLayouts = useEmulatorMapStore(
    (state) => state.layouts[worktree] ?? NO_EMULATOR_LAYOUTS,
  );
  const selectedEmulatorId = useEmulatorMapStore(
    (state) => state.selected[worktree] ?? null,
  );
  const focusedEmulatorId = useEmulatorMapStore(
    (state) => state.focused[worktree] ?? null,
  );
  const pendingEmulatorReveal = useEmulatorStore(
    (state) => state.reveal[worktree] ?? null,
  );
  const [browserDrag, setBrowserDrag] = useState<{
    instanceId: string;
    position: TeamPosition;
  } | null>(null);
  const [browserResizing, setBrowserResizing] = useState<{
    instanceId: string;
    size: CardSize;
  } | null>(null);
  const [emulatorDrag, setEmulatorDrag] = useState<{
    sessionId: string;
    position: TeamPosition;
  } | null>(null);
  const [emulatorResizing, setEmulatorResizing] = useState<{
    sessionId: string;
    size: CardSize;
  } | null>(null);
  const pendingReveal = useBrowserReveal((state) => state.pending);
  const selectedNote = useTeamStore((state) => state.selectedNote);

  // The browser-to-worker ties follow the signed state, only when an owner or a share changes.
  const browserLinks = useBrowserMemberLinks(browsers, members);
  const browserLinkMembers = useMemo(() => {
    const links = new Map<
      string,
      {
        owner: BrowserMemberLink["member"] | null;
        shared: BrowserMemberLink["member"][];
      }
    >();
    for (const link of browserLinks) {
      const entry = links.get(link.browserId) ?? { owner: null, shared: [] };
      if (link.kind === "owner") entry.owner = link.member;
      else entry.shared.push(link.member);
      links.set(link.browserId, entry);
    }
    return links;
  }, [browserLinks]);

  const cardSizes = useTeamStore((state) => state.cardSizes);
  const terminalSizes = useTeamStore((state) => state.terminalSizes);
  const openIds = useTeamStore((state) => state.openIds);
  const openingPending = useTeamStore((state) => state.openingPending);
  // Only this worktree's open terminals can affect its camera.
  const openList = useMemo(() => {
    const own = new Set(members.map((member) => member.id));
    return openIds.filter((id) => own.has(id));
  }, [openIds, members]);
  const browserSizeOf = useCallback(
    (instanceId: string): CardSize =>
      browserNodeSize(
        browserLayouts[instanceId],
        browserResizing?.instanceId === instanceId
          ? browserResizing.size
          : null,
      ),
    [browserLayouts, browserResizing],
  );
  const emulatorSizeOf = useCallback(
    (sessionId: string): CardSize =>
      emulatorNodeSize(
        emulatorLayouts[sessionId],
        emulatorResizing?.sessionId === sessionId
          ? emulatorResizing.size
          : null,
      ),
    [emulatorLayouts, emulatorResizing],
  );
  const sizeNowOf = useCallback(
    (id: string): CardSize => {
      const browserId = browserTabIdOf(id);
      if (browserId !== null) return browserSizeOf(browserId);
      const emulatorId = emulatorSessionIdOf(id);
      if (emulatorId !== null) return emulatorSizeOf(emulatorId);
      if (resizing?.id === id) return resizing.size;
      return openIds.includes(id)
        ? sizeOf(terminalSizes, id, TERMINAL_DEFAULT_SIZE)
        : sizeOf(cardSizes, id);
    },
    [
      openIds,
      resizing,
      cardSizes,
      terminalSizes,
      browserSizeOf,
      emulatorSizeOf,
    ],
  );

  // The width of each open terminal: the layout centres the cards under an open node on its real centre.
  const openWidths = useMemo(
    () =>
      Object.fromEntries(
        openIds.map((id) => [
          id,
          sizeOf(terminalSizes, id, TERMINAL_DEFAULT_SIZE).width,
        ]),
      ),
    [openIds, terminalSizes],
  );

  const base = useMemo(
    () =>
      teamLayout(members, expanded, extraRows, siblingOrder, pairs, openWidths),
    [members, expanded, extraRows, siblingOrder, pairs, openWidths],
  );
  const focusCandidate = useTerminalStore((state) => {
    const active = state.activeByWorktree[worktree];
    const isOpenTerminal = (member: TeamMember) =>
      member.kind === "agent" &&
      openList.includes(member.id) &&
      base.has(member.id) &&
      state.sessions.some((session) => session.id === member.sessionId);
    const member =
      members.find(
        (entry) => entry.id === selectedId && isOpenTerminal(entry),
      ) ??
      members.find(
        (entry) =>
          entry.kind === "agent" &&
          entry.sessionId === active &&
          isOpenTerminal(entry),
      );
    return member?.kind === "agent" ? member : undefined;
  });
  // Do not keep focus mode when leaving the worktree, selecting another card, or closing this terminal.
  const focusedId =
    selected &&
    selectedId === focusedTerminalId &&
    focusCandidate?.id === focusedTerminalId
      ? focusedTerminalId
      : null;
  const selectedEmulator =
    selected &&
    selectedId === null &&
    selectedNote === null &&
    selectedBrowserId === null &&
    selectedEmulatorId !== null &&
    emulators.some((session) => session.id === selectedEmulatorId)
      ? selectedEmulatorId
      : null;
  const selectedBrowser =
    selected &&
    selectedId === null &&
    selectedNote === null &&
    selectedBrowserId !== null &&
    selectedEmulatorId === null &&
    browsers.some((browser) => browser.id === selectedBrowserId)
      ? selectedBrowserId
      : null;
  const browserFocusedId =
    selected &&
    focusedBrowserId !== null &&
    selectedBrowser === focusedBrowserId
      ? focusedBrowserId
      : null;
  const emulatorFocusedId =
    selected &&
    focusedEmulatorId !== null &&
    selectedEmulator === focusedEmulatorId
      ? focusedEmulatorId
      : null;
  const anyFocused =
    focusedId !== null ||
    browserFocusedId !== null ||
    emulatorFocusedId !== null;
  // A focus the map can no longer show is dropped, so the buttons that read it say focus again.
  useEffect(() => {
    if (selected && focusedTerminalId !== null && focusedId === null)
      useTeamStore.getState().focusTerminal(null);
  }, [selected, focusedTerminalId, focusedId]);
  useEffect(() => {
    if (!selected) useBrowserMapStore.getState().focus(worktree, null);
  }, [selected, worktree]);
  useEffect(() => {
    if (!selected) useEmulatorMapStore.getState().focus(worktree, null);
  }, [selected, worktree]);
  useEffect(() => {
    if (focusedEmulatorId !== null && selectedEmulator === null)
      useEmulatorMapStore.getState().focus(worktree, null);
  }, [focusedEmulatorId, selectedEmulator, worktree]);

  const returnToMap = useCallback(() => {
    const id = useTeamStore.getState().focusedTerminalId;
    useTeamStore.getState().focusTerminal(null);
    requestAnimationFrame(() =>
      root.current
        ?.querySelector<HTMLButtonElement>(
          `[data-team-id="${id}"] [data-team-focus-toggle]`,
        )
        ?.focus(),
    );
  }, []);

  const focusCandidateId = focusCandidate?.id;
  const focusSessionId = focusCandidate?.sessionId;
  const toggleFocus = useCallback(() => {
    if (!selected) return false;
    if (focusedId) {
      returnToMap();
      return true;
    }
    if (!focusCandidateId || !focusSessionId) return false;
    useTeamStore.getState().focusTerminal(focusCandidateId);
    return true;
  }, [focusCandidateId, focusSessionId, focusedId, returnToMap, selected]);
  const selectBrowser = useCallback(
    (instanceId: string | null) => {
      useBrowserMapStore.getState().select(worktree, instanceId);
      if (instanceId === null) return;
      useEmulatorMapStore.getState().select(worktree, null);
      useEmulatorMapStore.getState().focus(worktree, null);
      const team = useTeamStore.getState();
      if (team.selectedId !== null || team.selectedNote !== null)
        team.select(null);
      if (team.focusedTerminalId !== null) team.focusTerminal(null);
    },
    [worktree],
  );
  const selectEmulator = useCallback(
    (sessionId: string | null) => {
      useEmulatorMapStore.getState().select(worktree, sessionId);
      if (sessionId === null) return;
      useBrowserMapStore.getState().select(worktree, null);
      useBrowserMapStore.getState().focus(worktree, null);
      const team = useTeamStore.getState();
      if (team.selectedId !== null || team.selectedNote !== null)
        team.select(null);
      if (team.focusedTerminalId !== null) team.focusTerminal(null);
    },
    [worktree],
  );

  useEffect(() => {
    if (!selected) return;
    void useEmulatorStore.getState().loadLinks(worktree, true);
  }, [selected, worktree]);

  useLayoutEffect(() => {
    if (focusedRef.current && !openList.includes(focusedRef.current)) {
      closedInFocus.current = true;
    }
    if (focusedRef.current === focusedId) return;
    focusedRef.current = focusedId;
    if (focusedId) {
      // Stop any in-flight camera animation at the position the user is looking at.
      canvas.current?.stop();
      for (const animation of cards.current.get(focusedId)?.getAnimations() ??
        [])
        animation.cancel();
    }
    // On return, the normal card transform is restored before the next paint.
    canvas.current?.emit("render");
  }, [focusedId, openList]);

  useLayoutEffect(() => {
    const id =
      browserFocusedId === null ? null : browserNodeId(browserFocusedId);
    if (browserFocusedRef.current === id) return;
    browserFocusedRef.current = id;
    if (id) {
      canvas.current?.stop();
      for (const animation of cards.current.get(id)?.getAnimations() ?? [])
        animation.cancel();
    }
    canvas.current?.emit("render");
  }, [browserFocusedId]);

  useLayoutEffect(() => {
    const id =
      emulatorFocusedId === null ? null : emulatorNodeId(emulatorFocusedId);
    if (emulatorFocusedRef.current === id) return;
    emulatorFocusedRef.current = id;
    if (id) {
      canvas.current?.stop();
      for (const animation of cards.current.get(id)?.getAnimations() ?? [])
        animation.cancel();
    }
    canvas.current?.emit("render");
  }, [emulatorFocusedId]);

  useEffect(() => {
    if (!selected) return;
    useTeamStore.setState({ toggleTerminalFocus: toggleFocus });
    return () => {
      if (useTeamStore.getState().toggleTerminalFocus === toggleFocus) {
        useTeamStore.setState({ toggleTerminalFocus: null });
      }
    };
  }, [selected, toggleFocus]);

  // Preview and release resolve the same drop, even if pointerup beats the React commit.
  const dropAt = useCallback(
    (id: string, position: TeamPosition) => {
      const rows = extraRowsAt(members, base, id, position.y);
      const rowsNow =
        rows === (extraRows[id] ?? 0)
          ? extraRows
          : { ...extraRows, [id]: rows };
      const rowLayout =
        rowsNow === extraRows
          ? base
          : teamLayout(
              members,
              expanded,
              rowsNow,
              siblingOrder,
              pairs,
              openWidths,
            );
      const orderAt = (x: number) =>
        siblingOrderAt(members, rowLayout, id, x, siblingOrder, pairs);
      const order = orderAt(position.x);
      const parent =
        members.find((member) => member.id === id)?.parentId ?? TOP_LEVEL;
      const sameSlot = (at: TeamPosition) => {
        if (extraRowsAt(members, base, id, at.y) !== rows) return false;
        const next = orderAt(at.x);
        if (next === order) return true;
        // Reordering creates a new array even when the preview is still in the same slot.
        const before = order[parent];
        const after = next[parent];
        return (
          !!before &&
          !!after &&
          before.length === after.length &&
          before.every((key, i) => key === after[i])
        );
      };
      return { rows, rowsNow, rowLayout, order, sameSlot };
    },
    [members, base, extraRows, expanded, siblingOrder, pairs, openWidths],
  );
  const dragId = drag?.id ?? null;
  const targets = useMemo(() => {
    if (!drag || noteNameOf(drag.id) !== null) return base;
    const preview = dropAt(drag.id, drag.position);
    return preview.order === siblingOrder
      ? preview.rowLayout
      : teamLayout(
          members,
          expanded,
          preview.rowsNow,
          preview.order,
          pairs,
          openWidths,
        );
  }, [drag, dropAt, base, siblingOrder, members, expanded, pairs, openWidths]);
  // Where each note is on the top row: one of its places among the members, never a free position.
  const [noteSlots, setNoteSlots] = useState<readonly NoteSlot[]>([]);
  // Each note's height as drawn: an expanded note is taller, so the row under it moves down.
  const [noteHeights, setNoteHeights] = useState<Record<string, number>>({});

  // The layout pushed apart: an open terminal takes its room and the cards beside it make way. The held card is
  // placed first, then the open terminals in the order they were opened, then the rest. The push is computed from the
  // layout each time, so a card that closes lets its neighbours go back to their places.
  const teamPlaced = useMemo(() => {
    const priority = [
      ...(dragId ? [dragId] : []),
      ...openList,
      ...members.map((member) => member.id),
    ];
    const seen = new Set<string>();
    const items: PushItem[] = [];
    // With notes, the top row is packed with the grid's gap, so a note takes its place among the members.
    const noteIds = notes.map(({ name }) => noteNodeId(name));
    const lefts = noteIds.length
      ? topRowLefts(
          topRowCardsOf(targets, (id) => sizeNowOf(id).width),
          noteIds,
          noteSlots,
        )
      : new Map<string, number>();
    for (const id of priority) {
      const corner = targets.get(id);
      if (!corner || seen.has(id)) continue;
      seen.add(id);
      const x = lefts.get(id);
      items.push({
        id,
        corner: x === undefined ? corner : { x, y: corner.y },
        size: sizeNowOf(id),
      });
    }
    for (const id of noteIds) {
      const x = lefts.get(id);
      if (x === undefined) continue;
      items.push({
        id,
        corner: { x, y: TOP_ROW_Y },
        size: { width: NOTE_WIDTH, height: noteHeights[id] ?? 96 },
      });
    }
    return pushApart(items);
  }, [
    dragId,
    openList,
    members,
    targets,
    sizeNowOf,
    notes,
    noteSlots,
    noteHeights,
  ]);
  const teamObstacles = useMemo<BrowserObstacle[]>(() => {
    const list: BrowserObstacle[] = [];
    for (const [id, corner] of teamPlaced) {
      const size =
        noteNameOf(id) !== null
          ? { width: NOTE_WIDTH, height: noteHeights[id] ?? 96 }
          : sizeNowOf(id);
      list.push({ id, corner, size });
    }
    return list;
  }, [teamPlaced, noteHeights, sizeNowOf]);
  // Saved browser boxes keep fresh emulators away; the browser placement then avoids the actual emulator boxes,
  // so both kinds are obstacles for each other without a placement cycle.
  const browserSavedObstacles = useMemo<BrowserObstacle[]>(() => {
    const list: BrowserObstacle[] = [];
    for (const browser of browsers) {
      const layout = browserLayouts[browser.id];
      if (!layout) continue;
      list.push({
        id: browserNodeId(browser.id),
        corner: { x: layout.x, y: layout.y },
        size: browserNodeSize(layout),
      });
    }
    return list;
  }, [browsers, browserLayouts]);
  const emulatorPlaces = useMemo(
    () =>
      placeEmulatorNodes(
        emulators,
        emulatorLayouts,
        [...teamObstacles, ...browserSavedObstacles],
        emulatorDrag
          ? {
              instanceId: emulatorDrag.sessionId,
              position: emulatorDrag.position,
            }
          : null,
        emulatorResizing
          ? {
              instanceId: emulatorResizing.sessionId,
              size: emulatorResizing.size,
            }
          : null,
      ),
    [
      emulators,
      emulatorLayouts,
      teamObstacles,
      browserSavedObstacles,
      emulatorDrag,
      emulatorResizing,
    ],
  );
  const emulatorObstacles = useMemo<BrowserObstacle[]>(() => {
    const list: BrowserObstacle[] = [];
    for (const [sessionId, placement] of emulatorPlaces) {
      list.push({
        id: emulatorNodeId(sessionId),
        corner: placement.corner,
        size: placement.size,
      });
    }
    return list;
  }, [emulatorPlaces]);
  const browserPlaces = useMemo(
    () =>
      placeBrowserNodes(
        browsers,
        browserLayouts,
        [...teamObstacles, ...emulatorObstacles],
        browserDrag,
        browserResizing,
      ),
    [
      browsers,
      browserLayouts,
      teamObstacles,
      emulatorObstacles,
      browserDrag,
      browserResizing,
    ],
  );
  const placed = useMemo(() => {
    const merged = new Map(teamPlaced);
    for (const [instanceId, placement] of browserPlaces) {
      merged.set(browserNodeId(instanceId), placement.corner);
    }
    for (const [sessionId, placement] of emulatorPlaces) {
      merged.set(emulatorNodeId(sessionId), placement.corner);
    }
    return merged;
  }, [teamPlaced, browserPlaces, emulatorPlaces]);
  const browserLatest = useRef({
    teamObstacles,
    emulatorObstacles,
    browserPlaces,
    browserLayouts,
    browserSizeOf,
  });
  useEffect(() => {
    browserLatest.current = {
      teamObstacles,
      emulatorObstacles,
      browserPlaces,
      browserLayouts,
      browserSizeOf,
    };
  });
  const emulatorLatest = useRef({
    teamObstacles,
    browserPlaces,
    emulatorPlaces,
    emulatorLayouts,
    emulatorSizeOf,
  });
  useEffect(() => {
    emulatorLatest.current = {
      teamObstacles,
      browserPlaces,
      emulatorPlaces,
      emulatorLayouts,
      emulatorSizeOf,
    };
  });
  // Cytoscape and the card transforms share the same frame, without re-rendering the Team.
  const moveCards = useCallback(
    (positions: ReadonlyMap<string, TeamPosition>) => {
      const cy = canvas.current;
      if (!cy) return;
      cy.batch(() => {
        for (const [id, corner] of positions) {
          const node = cy.getElementById(id);
          if (node.empty()) continue;
          node.position(
            centreOf(corner, { width: node.width(), height: node.height() }),
          );
        }
        routeNoteEdges(cy);
      });
    },
    [],
  );
  const heldNode = useMemo(
    () =>
      drag
        ? noteNameOf(drag.id) === null
          ? { id: drag.id }
          : drag
        : browserDrag
          ? {
              id: browserNodeId(browserDrag.instanceId),
              position: browserDrag.position,
            }
          : emulatorDrag
            ? {
                id: emulatorNodeId(emulatorDrag.sessionId),
                position: emulatorDrag.position,
              }
            : null,
    [drag, browserDrag, emulatorDrag],
  );
  const shown = useGlidedPositions(placed, heldNode, moveCards);
  const focus = useMemo(
    () => focusOf(members, pairs, selectedId),
    [members, pairs, selectedId],
  );

  // Measure in canvas units, independent of zoom.
  const noteIds = JSON.stringify(notes.map((note) => noteNodeId(note.name)));
  const memberIds = JSON.stringify(
    members.filter((member) => base.has(member.id)).map((member) => member.id),
  );
  const browserIds = JSON.stringify(browsers.map((browser) => browser.id));
  const emulatorIds = JSON.stringify(emulators.map((session) => session.id));
  useEffect(() => {
    if (noteIds === "[]") return;
    const elements = [...cards.current].flatMap(([id, card]) => {
      const element = card.firstElementChild;
      return noteNameOf(id) !== null && element instanceof HTMLElement
        ? [{ id, element }]
        : [];
    });
    const measure = () => {
      const heights: Record<string, number> = {};
      for (const { id, element } of elements) {
        if (element.offsetHeight > 0) heights[id] = element.offsetHeight;
      }
      setNoteHeights((previous) => {
        const same =
          Object.keys(previous).length === Object.keys(heights).length &&
          Object.keys(heights).every((id) => heights[id] === previous[id]);
        return same ? previous : heights;
      });
    };
    const observer = new ResizeObserver(measure);
    for (const { element } of elements)
      observer.observe(element, { box: "border-box" });
    measure();
    return () => observer.disconnect();
  }, [noteIds]);

  // The notes as drawn: they glide along the top row like the cards, and a note held by the pointer stays under it.
  const notePlaces = useMemo(() => {
    const places = new Map<string, TeamPosition>();
    for (const { name } of notes) {
      const id = noteNodeId(name);
      const corner = placed.get(id);
      if (corner) places.set(id, corner);
    }
    return places;
  }, [placed, notes]);

  // Read by a pointer release, the camera and the sync, which outlive the render they started in.
  const latest = useRef({
    base,
    members,
    siblingOrder,
    dropAt,
    pairs,
    placed,
    sizeNowOf,
    selected,
    notes,
    noteSlots,
    emulators,
    linkableMemberIds,
  });
  useEffect(() => {
    latest.current = {
      base,
      members,
      siblingOrder,
      dropAt,
      pairs,
      placed,
      sizeNowOf,
      selected,
      notes,
      noteSlots,
      emulators,
      linkableMemberIds,
    };
  });
  useEffect(() => {
    openRef.current = openList;
  }, [openList]);

  // Built once. Its handlers read the store, so they never go stale.
  useEffect(() => {
    const element = surface.current;
    if (!element) return;
    const cy = cytoscape({
      container: element,
      style: canvasStyle(),
      minZoom: 0.2,
      maxZoom: 1.5,
      boxSelectionEnabled: false,
      autoungrabify: true,
    });
    canvas.current = cy;
    // The tokens change with the theme: the colours are read again when it does.
    const restyle = () => cy.style(canvasStyle());
    const theme = new MutationObserver(restyle);
    theme.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class", "data-theme", "style"],
    });
    const scheme = window.matchMedia("(prefers-color-scheme: dark)");
    scheme.addEventListener("change", restyle);
    // The map's size, read when it changes: the render reads it every frame, and a read after the writes would relayout.
    const bounds = { width: element.clientWidth, height: element.clientHeight };
    const observer = new ResizeObserver(() => {
      bounds.width = element.clientWidth;
      bounds.height = element.clientHeight;
      // The canvas reads its container's size first: its own size may still be the old one.
      cy.resize();
      // A map that was resized with a card now off the screen fits again, so the team stays in view.
      const offScreen = cy.nodes().some((node) => {
        const box = node.renderedBoundingBox();
        return (
          box.x1 < 0 ||
          box.y1 < 0 ||
          box.x2 > bounds.width ||
          box.y2 > bounds.height
        );
      });
      if (
        offScreen &&
        latest.current.selected &&
        !focusedRef.current &&
        !browserFocusedRef.current &&
        !emulatorFocusedRef.current
      )
        fitTeam(cy, element, true);
      const box = element.getBoundingClientRect();
      setArea({ width: box.width, height: box.height });
    });
    observer.observe(element);

    // Each card follows the canvas: its corner in the canvas's units, scaled and moved by the same zoom and pan.
    const place = () => {
      const zoom = cy.zoom();
      const pan = cy.pan();
      // The canvas sizes each card, so a resize or an animation moves its contents along.
      for (const [id, card] of cards.current) {
        if (
          focusedRef.current === id ||
          browserFocusedRef.current === id ||
          emulatorFocusedRef.current === id
        )
          continue;
        const node = cy.getElementById(id);
        if (node.empty()) continue;
        const { x, y } = node.position();
        const size = { width: node.width(), height: node.height() };
        // Only the sizes that changed are written: a frame of a glide writes the same ones again.
        const width = `${size.width}px`;
        const height = `${size.height}px`;
        if (card.style.width !== width) card.style.width = width;
        if (card.style.height !== height) card.style.height = height;
        const transform = cardTransform(cornerOf({ x, y }, size), zoom, pan);
        if (card.style.transform !== transform)
          card.style.transform = transform;
      }
      // The screen tells chat cards what to draw and the WebGL budget which terminals were seen most recently.
      const seen = new Set<string>();
      for (const id of openRef.current) {
        if (
          focusedRef.current ||
          browserFocusedRef.current ||
          emulatorFocusedRef.current
        ) {
          if (focusedRef.current === id) seen.add(id);
          continue;
        }
        const node = cy.getElementById(id);
        if (
          node.nonempty() &&
          isInView(
            boxOf(node.position(), {
              width: node.width(),
              height: node.height(),
            }),
            zoom,
            pan,
            bounds,
          )
        ) {
          seen.add(id);
        }
      }
      const previous = visibleCards.getState();
      const unchanged =
        seen.size === previous.size &&
        [...seen].every((id) => previous.has(id));
      if (!unchanged) {
        visibleCards.setState(seen, true);
        const now = performance.now();
        for (const id of new Set([...previous, ...seen])) {
          const member = latest.current.members.find(
            (candidate) => candidate.id === id,
          );
          const sessionId = member?.kind === "agent" ? member.sessionId : null;
          if (sessionId) webglBudget.markSeen(sessionId, now);
        }
      }
      const spotNow = spotRef.current;
      if (ghost.current && spotNow) {
        ghost.current.style.transform = cardTransform(spotNow, zoom, pan);
      }
      const line = linkLine.current;
      const draw = linkDraw.current;
      if (line) {
        if (draw) {
          const screenOf = (at: TeamPosition) => ({
            x: at.x * zoom + pan.x,
            y: at.y * zoom + pan.y,
          });
          const a = screenOf(draw.anchor);
          const b = screenOf(draw.point);
          line.setAttribute("x1", String(a.x));
          line.setAttribute("y1", String(a.y));
          line.setAttribute("x2", String(b.x));
          line.setAttribute("y2", String(b.y));
          line.style.display = "";
        } else {
          line.style.display = "none";
        }
      }
    };
    let panSnapTimer: number | null = null;
    const schedulePanSnap = () => {
      if (panSnapTimer !== null) window.clearTimeout(panSnapTimer);
      panSnapTimer = window.setTimeout(() => {
        panSnapTimer = null;
        snapPanToPhysicalPixels(cy);
      }, 120);
    };
    const viewportChanged = () => {
      terminalViewport.update({ ...cy.pan(), zoom: cy.zoom() });
      schedulePanSnap();
    };
    viewportChanged();
    cy.on("viewport", viewportChanged);
    cy.on("render", place);
    cy.on("dragpan", () => markPerformanceActivity("teamPan"));
    cy.on("tap", (event) => {
      if (event.target === cy) {
        selectBrowser(null);
        selectEmulator(null);
        useTeamStore.getState().select(null);
      }
    });
    cy.on("zoom", () => zoomPercent.setState(Math.round(cy.zoom() * 100)));

    return () => {
      canvas.current = null;
      if (panSnapTimer !== null) window.clearTimeout(panSnapTimer);
      theme.disconnect();
      scheme.removeEventListener("change", restyle);
      observer.disconnect();
      cy.destroy();
      terminalViewport.reset();
    };
  }, [
    terminalViewport,
    selectBrowser,
    selectEmulator,
    zoomPercent,
    visibleCards,
  ]);

  // The fit button fits the team on the screen. A team kept hidden must not take it from the one that is shown.
  useEffect(() => {
    if (!selected) return;
    const fit = () => {
      const cy = canvas.current;
      const element = surface.current;
      if (
        cy &&
        element &&
        !focusedRef.current &&
        !browserFocusedRef.current &&
        !emulatorFocusedRef.current
      )
        fitTeam(cy, element, useRightPanelStore.getState().dockedOpen);
    };
    const centerMember = (id: string) => {
      selectBrowser(null);
      setSearchFocus({ id });
    };
    useTeamStore.setState({ fitMap: fit, centerMember });
    return () => {
      if (useTeamStore.getState().fitMap === fit) {
        useTeamStore.setState({ fitMap: null, centerMember: null });
      }
    };
  }, [selected, selectBrowser]);

  // Focus leaves a team that is hidden: the keys go to the team on the screen, not to a card's terminal out of sight.
  useEffect(() => {
    const focused = document.activeElement;
    if (
      !selected &&
      focused instanceof HTMLElement &&
      root.current?.contains(focused)
    ) {
      focused.blur();
    }
  }, [selected]);

  // Zoom keeps the middle of the free part of the map where it is.
  const zoomBy = useCallback((factor: number) => {
    const cy = canvas.current;
    const element = surface.current;
    if (!cy || !element) return;
    const area = fitArea(element, useRightPanelStore.getState().dockedOpen);
    cy.zoom({
      level: Math.min(cy.maxZoom(), Math.max(cy.minZoom(), cy.zoom() * factor)),
      renderedPosition: { x: area.width / 2, y: area.height / 2 },
    });
  }, []);

  // Deliberately opening an existing terminal centres it. Opening a newly created card leaves an established
  // camera alone. Closing a terminal or restoring several fits the whole map.
  const openedBefore = useRef<readonly string[]>([]);
  useEffect(() => {
    // A batch is still opening terminals: the camera waits for all of them, and the last change counts.
    if (openingPending > 0) return;
    const cy = canvas.current;
    const element = surface.current;
    const before = openedBefore.current;
    openedBefore.current = openList;
    const restoreFocusedMap = closedInFocus.current;
    closedInFocus.current = false;
    if (!cy || !element || sameIds(before, openList)) return;
    // A team kept hidden keeps its camera: it is centred when it is shown, not while it is out of sight.
    if (
      !latest.current.selected ||
      focusedRef.current ||
      browserFocusedRef.current ||
      emulatorFocusedRef.current ||
      restoreFocusedMap
    )
      return;
    const bounds = fitArea(element, true);
    const { placed: places, sizeNowOf: sizeAt } = latest.current;
    const duration = reducedMotion() ? 0 : TERMINAL_CAMERA_MS;
    const motion = { duration, easing: CARD_OPEN_EASING, queue: false };
    const viewTo = (zoom: number, pan: { x: number; y: number }) => {
      cy.stop();
      if (duration === 0) cy.viewport({ zoom, pan });
      else cy.animate({ zoom, pan }, motion);
    };
    const added = openList.filter((id) => !before.includes(id));
    const reopened =
      openList.length === before.length ? openList.at(-1) : undefined;
    const targets = added.length > 0 ? added : reopened ? [reopened] : [];
    const toFrame = hasFramedMap.current
      ? targets.filter(shouldFollowTerminalOpen)
      : targets;
    if (toFrame.length === 0 && openList.length >= before.length) return;
    const newest = toFrame.length === 1 ? toFrame[0] : undefined;
    const corner = newest === undefined ? undefined : places.get(newest);
    if (newest !== undefined && corner) {
      // The terminal is centred and fitted on the screen. A small one keeps the zoom of 1: fitting never zooms in.
      const size = sizeAt(newest);
      const view = fitView(
        [boxOf(centreOf(corner, size), size)],
        bounds,
        FIT_PADDING,
        {
          min: cy.minZoom(),
          max: 1,
        },
      );
      viewTo(view.zoom, view.pan);
      return;
    }
    const boxes = [...places].map(([id, at]) => {
      const size = sizeAt(id);
      return boxOf(centreOf(at, size), size);
    });
    const view = fitView(boxes, bounds, FIT_PADDING, {
      min: cy.minZoom(),
      max: FIT_MAX_ZOOM,
    });
    viewTo(view.zoom, view.pan);
  }, [openList, openingPending]);

  // The newest open terminal keeps the centre of the screen when the map's area changes.
  useEffect(() => {
    const cy = canvas.current;
    const element = surface.current;
    const newest = openRef.current.at(-1);
    if (
      !cy ||
      !element ||
      !area ||
      newest === undefined ||
      !latest.current.selected ||
      focusedRef.current ||
      browserFocusedRef.current ||
      emulatorFocusedRef.current
    )
      return;
    const node = cy.getElementById(newest);
    if (node.empty()) return;
    const view = fitView(
      [boxOf(node.position(), { width: node.width(), height: node.height() })],
      fitArea(element, true),
      FIT_PADDING,
      { min: cy.minZoom(), max: 1 },
    );
    cy.viewport({ zoom: view.zoom, pan: view.pan });
  }, [area]);

  // A card's size scale starts before the paint: the first frame of a size change is drawn at the old size, not the new.
  // Its own effect, so the nodes' sync below keeps its order and its dependencies.
  useLayoutEffect(() => {
    for (const id of scaledSizes.current.keys()) {
      if (!cards.current.has(id)) scaledSizes.current.delete(id);
    }
    for (const [id, card] of cards.current) {
      const size = sizeNowOf(id);
      const from = scaledSizes.current.get(id);
      scaledSizes.current.set(id, size);
      const browserId = browserTabIdOf(id);
      const browserLive =
        browserId !== null && browserResizing?.instanceId === browserId;
      const emulatorId = emulatorSessionIdOf(id);
      const emulatorLive =
        emulatorId !== null && emulatorResizing?.sessionId === emulatorId;
      if (
        from &&
        (from.width !== size.width || from.height !== size.height) &&
        resizing?.id !== id &&
        !browserLive &&
        !emulatorLive &&
        focusedRef.current !== id &&
        browserFocusedRef.current !== id &&
        emulatorFocusedRef.current !== id
      ) {
        animateSize(card, from, size);
      }
    }
  }, [members, sizeNowOf, resizing, browserResizing, emulatorResizing]);

  // Sync membership and size after layout changes. The glide only updates positions.
  useEffect(() => {
    const cy = canvas.current;
    if (!cy) return;
    const drawnAt = new Map<string, TeamPosition>();
    for (const member of members) {
      const corner = placed.get(member.id);
      if (corner && base.has(member.id)) {
        drawnAt.set(member.id, shown.current.get(member.id) ?? corner);
      }
    }
    cy.batch(() => {
      for (const [id, corner] of drawnAt) {
        const size = sizeNowOf(id);
        const node = cy.getElementById(id);
        if (node.empty()) {
          cy.add({
            group: "nodes",
            data: { id, w: size.width, h: size.height },
            position: centreOf(corner, size),
          });
          sizesDrawn.current.set(id, size);
          continue;
        }
        node.position(centreOf(corner, size));
        const drawn = sizesDrawn.current.get(id);
        if (
          !drawn ||
          drawn.width !== size.width ||
          drawn.height !== size.height
        ) {
          sizesDrawn.current.set(id, size);
          node.data({ w: size.width, h: size.height });
        }
      }
      cy.nodes().forEach((node) => {
        // Notes and browsers are nodes of their own, kept by their own sync.
        if (
          drawnAt.has(node.id()) ||
          noteNameOf(node.id()) !== null ||
          browserTabIdOf(node.id()) !== null ||
          emulatorSessionIdOf(node.id()) !== null
        )
          return;
        sizesDrawn.current.delete(node.id());
        node.remove();
      });
    });
    cy.emit("render");
  }, [members, shown, placed, base, sizeNowOf]);

  useEffect(() => {
    const cy = canvas.current;
    if (!cy) return;
    cy.batch(() => {
      for (const [id, target] of notePlaces) {
        const corner = shown.current.get(id) ?? target;
        const size = {
          width: NOTE_WIDTH,
          height: noteHeights[id] ?? 96,
        };
        const centre = centreOf(corner, size);
        const node = cy.getElementById(id);
        if (node.empty()) {
          cy.add({
            group: "nodes",
            data: { id, w: size.width, h: size.height },
            position: centre,
          });
        } else {
          node.data({ w: size.width, h: size.height });
          node.position(centre);
        }
      }
      cy.nodes().forEach((node) => {
        if (noteNameOf(node.id()) !== null && !notePlaces.has(node.id()))
          node.remove();
      });
    });
    cy.emit("render");
  }, [notePlaces, noteHeights, shown]);

  useEffect(() => {
    const cy = canvas.current;
    if (!cy) return;
    cy.batch(() => {
      for (const [instanceId, placement] of browserPlaces) {
        const id = browserNodeId(instanceId);
        const corner = shown.current.get(id) ?? placement.corner;
        const size = placement.size;
        const centre = centreOf(corner, size);
        const node = cy.getElementById(id);
        if (node.empty()) {
          cy.add({
            group: "nodes",
            data: { id, w: size.width, h: size.height },
            position: centre,
          });
          sizesDrawn.current.set(id, size);
        } else {
          node.data({ w: size.width, h: size.height });
          node.position(centre);
        }
      }
      cy.nodes().forEach((node) => {
        const tabId = browserTabIdOf(node.id());
        if (tabId !== null && !browserPlaces.has(tabId)) {
          sizesDrawn.current.delete(node.id());
          node.remove();
        }
      });
    });
    cy.emit("render");
  }, [browserPlaces, shown]);

  useEffect(() => {
    const cy = canvas.current;
    if (!cy) return;
    cy.batch(() => {
      for (const [sessionId, placement] of emulatorPlaces) {
        const id = emulatorNodeId(sessionId);
        const corner = shown.current.get(id) ?? placement.corner;
        const size = placement.size;
        const centre = centreOf(corner, size);
        const node = cy.getElementById(id);
        if (node.empty()) {
          cy.add({
            group: "nodes",
            data: { id, w: size.width, h: size.height },
            position: centre,
          });
          sizesDrawn.current.set(id, size);
        } else {
          node.data({ w: size.width, h: size.height });
          node.position(centre);
        }
      }
      cy.nodes().forEach((node) => {
        const sessionId = emulatorSessionIdOf(node.id());
        if (sessionId !== null && !emulatorPlaces.has(sessionId)) {
          sizesDrawn.current.delete(node.id());
          node.remove();
        }
      });
    });
    cy.emit("render");
  }, [emulatorPlaces, shown]);

  // The lines between the cards. They change with the team's lines, not with a glide: a line is drawn again only then.
  useEffect(() => {
    const cy = canvas.current;
    if (!cy) return;
    cy.batch(() => {
      cy.edges().remove();
      cy.add(linesOf(members, base, pairs));
      const browserEdges = browserLinks.flatMap((link) => {
        const browserId = browserNodeId(link.browserId);
        if (
          cy.getElementById(browserId).empty() ||
          cy.getElementById(link.member.id).empty()
        ) {
          return [];
        }
        return [
          {
            group: "edges" as const,
            data: {
              id: `browser:${link.browserId}:${link.member.id}`,
              source: browserId,
              target: link.member.id,
              kind: "browser",
              linkKind: link.kind,
            },
            selectable: false,
            grabbable: false,
          },
        ];
      });
      if (browserEdges.length > 0) cy.add(browserEdges);
      const emulatorEdges = emulatorLinks.flatMap((link) => {
        const emulatorId = emulatorNodeId(link.sessionId);
        if (
          cy.getElementById(emulatorId).empty() ||
          cy.getElementById(link.member.id).empty()
        ) {
          return [];
        }
        return [
          {
            group: "edges" as const,
            data: {
              id: `emulator:${link.sessionId}:${link.member.id}`,
              source: emulatorId,
              target: link.member.id,
              kind: "emulator",
            },
            grabbable: false,
          },
        ];
      });
      if (emulatorEdges.length > 0) cy.add(emulatorEdges);
      // The notes' links are drawn after the team's own lines; they are not counted as them.
      cy.add(
        noteEdgesOf(noteLinks, worktree, (id) =>
          cy.getElementById(id).nonempty(),
        ).map((edge) => ({
          group: "edges" as const,
          data: { ...edge, kind: "note" },
        })),
      );
      // A step's wait is an arrow from the task it waits for; the hierarchy and the pairs are not changed by it.
      cy.add(
        waitEdgesOf(members, (id) => cy.getElementById(id).nonempty()).map(
          (edge) => ({
            group: "edges" as const,
            data: {
              id: edge.id,
              source: edge.from,
              target: edge.to,
              kind: "wait",
            },
          }),
        ),
      );
    });
    // The lines the canvas draws, for the tests: the canvas draws them itself, so they are not in the DOM.
    cy.container()?.setAttribute(
      "data-team-lines",
      String(cy.edges("[kind = 'tree'], [kind = 'pair']").length),
    );
  }, [
    members,
    base,
    pairs,
    noteLinks,
    notes,
    worktree,
    browserLinks,
    emulatorLinks,
  ]);

  // Route after structural changes; moving cards are rerouted by the glide.
  useEffect(() => {
    const cy = canvas.current;
    if (cy) routeNoteEdges(cy);
  }, [
    members,
    placed,
    base,
    sizeNowOf,
    notePlaces,
    noteHeights,
    pairs,
    noteLinks,
    notes,
    worktree,
  ]);

  // The lines of the selected member's line of work take the accent; nothing else is faded.
  useEffect(() => {
    const cy = canvas.current;
    if (!cy) return;
    cy.edges().forEach((edge) => {
      const inFocus =
        focus !== null &&
        focus.has(edge.source().id()) &&
        focus.has(edge.target().id());
      edge.toggleClass("focus", inFocus);
    });
  }, [focus, members, base, pairs, browserLinks]);

  // Fit the map only when it is first shown. Adding or removing closed cards and notes must not move an
  // existing camera; the explicit Fit to screen control is always available.
  useEffect(() => {
    const cy = canvas.current;
    const element = surface.current;
    if (
      !selected ||
      !cy ||
      !element ||
      hasFramedMap.current ||
      cy.nodes().empty()
    )
      return;
    hasFramedMap.current = true;
    if (openRef.current.length === 0) fitTeam(cy, element, true);
  }, [memberIds, noteIds, browserIds, emulatorIds, selected]);

  // Search is deliberate navigation, not a reason to refit the entire map.
  useEffect(() => {
    const cy = canvas.current;
    const element = surface.current;
    if (
      !latest.current.selected ||
      !cy ||
      !element ||
      !searchFocus ||
      focusedRef.current ||
      browserFocusedRef.current ||
      emulatorFocusedRef.current
    )
      return;
    const node = cy.getElementById(searchFocus.id);
    if (node.empty()) return;
    const view = fitView(
      [boxOf(node.position(), { width: node.width(), height: node.height() })],
      fitArea(element, true),
      FIT_PADDING,
      { min: cy.minZoom(), max: Math.max(0.82, Math.min(cy.zoom(), 1.2)) },
    );
    cy.stop();
    cy.viewport({ zoom: view.zoom, pan: view.pan });
  }, [searchFocus]);

  const pickSearchResult = useCallback(
    async (target: TeamSearchTarget) => {
      const store = useTeamStore.getState();
      if ("member" in target) {
        if (
          !(await store.revealMember(target.member)) ||
          !latest.current.selected
        )
          return;
        selectBrowser(null);
        selectEmulator(null);
        store.select(target.member);
        setSearchFocus({ id: target.member });
      } else if ("note" in target) {
        selectBrowser(null);
        selectEmulator(null);
        store.selectNote({ worktree, name: target.note });
        setSearchFocus({ id: noteNodeId(target.note) });
      } else if ("browser" in target) {
        const tabId = target.browser;
        const layout = browserLatest.current.browserLayouts[tabId];
        if (layout?.minimized) {
          saveBrowserNodeLayout(worktree, tabId, {
            ...layout,
            minimized: false,
          });
        }
        selectBrowser(tabId);
        setSearchFocus({ id: browserNodeId(tabId) });
      } else {
        const sessionId = target.emulator;
        const layout = emulatorLatest.current.emulatorLayouts[sessionId];
        if (layout?.minimized) {
          saveEmulatorNodeLayout(worktree, sessionId, {
            ...layout,
            minimized: false,
          });
        }
        selectEmulator(sessionId);
        setSearchFocus({ id: emulatorNodeId(sessionId) });
      }
    },
    [worktree, selectBrowser, selectEmulator],
  );
  const pickSearch = useCallback(
    (target: TeamSearchTarget) => void pickSearchResult(target),
    [pickSearchResult],
  );
  const fitMap = useCallback(() => useTeamStore.getState().fitMap?.(), []);

  useEffect(() => {
    if (!pendingReveal || pendingReveal.worktreePath !== worktree || !selected)
      return;
    const explicitTabId = pendingReveal.tabId;
    if (
      explicitTabId !== undefined &&
      !browsers.some((browser) => browser.id === explicitTabId)
    ) {
      if (knownBrowserTabIds.current.has(explicitTabId)) {
        consumedReveal.current = pendingReveal;
        useBrowserReveal.getState().clear(pendingReveal.instanceId);
      }
      return;
    }
    const source =
      explicitTabId === undefined
        ? browsers.find(
            (browser) => browser.instanceId === pendingReveal.instanceId,
          )
        : undefined;
    if (explicitTabId === undefined && !source) return;
    const tabId =
      explicitTabId ?? (source ? resolveBrowserTabId(source.instance) : null);
    if (tabId === null || !browsers.some((browser) => browser.id === tabId))
      return;
    if (consumedReveal.current !== pendingReveal) {
      consumedReveal.current = pendingReveal;
      useBrowserReveal.getState().clear(pendingReveal.instanceId);
      const layout = browserLatest.current.browserLayouts[tabId];
      if (layout?.minimized) {
        saveBrowserNodeLayout(worktree, tabId, {
          ...layout,
          minimized: false,
        });
      }
      const team = useTeamStore.getState();
      if (team.selectedId !== null || team.selectedNote !== null)
        team.select(null);
      if (team.focusedTerminalId !== null) team.focusTerminal(null);
      useBrowserMapStore.getState().focus(worktree, null);
      useBrowserMapStore.getState().select(worktree, tabId);
      void openBrowserTab(pendingReveal.instanceId, tabId);
    }
    if (revealFrame.current !== null) cancelAnimationFrame(revealFrame.current);
    revealFrame.current = requestAnimationFrame(() => {
      revealFrame.current = null;
      if (useBrowserMapStore.getState().selected[worktree] !== tabId) return;
      setSearchFocus({ id: browserNodeId(tabId) });
    });
  }, [pendingReveal, worktree, selected, browsers]);
  useEffect(() => {
    knownBrowserTabIds.current = new Set(browsers.map((browser) => browser.id));
  }, [browsers]);

  useEffect(() => {
    if (!pendingEmulatorReveal || !selected) return;
    if (!emulators.some((session) => session.id === pendingEmulatorReveal))
      return;
    useEmulatorStore.getState().clearReveal(worktree, pendingEmulatorReveal);
    const layout =
      emulatorLatest.current.emulatorLayouts[pendingEmulatorReveal];
    if (layout?.minimized) {
      saveEmulatorNodeLayout(worktree, pendingEmulatorReveal, {
        ...layout,
        minimized: false,
      });
    }
    const revealId = pendingEmulatorReveal;
    selectEmulator(revealId);
    if (revealFrame.current !== null) cancelAnimationFrame(revealFrame.current);
    revealFrame.current = requestAnimationFrame(() => {
      revealFrame.current = null;
      if (useEmulatorMapStore.getState().selected[worktree] !== revealId)
        return;
      setSearchFocus({ id: emulatorNodeId(revealId) });
    });
  }, [pendingEmulatorReveal, worktree, selected, emulators, selectEmulator]);
  useEffect(
    () => () => {
      if (revealFrame.current !== null) {
        cancelAnimationFrame(revealFrame.current);
        revealFrame.current = null;
      }
    },
    [],
  );

  // The pointer's place in canvas units: the screen point, minus the canvas's pan, divided by its zoom.
  const onCanvas = (clientX: number, clientY: number): TeamPosition => {
    const box = surface.current?.getBoundingClientRect();
    const cy = canvas.current;
    const zoom = cy?.zoom() ?? 1;
    const pan = cy?.pan() ?? { x: 0, y: 0 };
    return {
      x: (clientX - (box?.left ?? 0) - pan.x) / zoom,
      y: (clientY - (box?.top ?? 0) - pan.y) / zoom,
    };
  };

  const setBrowserMinimized = (instanceId: string, minimized: boolean) => {
    const existing = browserLatest.current.browserLayouts[instanceId];
    const placement = browserLatest.current.browserPlaces.get(instanceId);
    const expanded = browserLayoutSize(existing);
    const corner =
      placement?.corner ??
      (existing ? { x: existing.x, y: existing.y } : { x: 0, y: 0 });
    const saved: BrowserNodeLayout = {
      x: Math.round(corner.x),
      y: Math.round(corner.y),
      width: expanded.width,
      height: expanded.height,
      minimized,
    };
    saveBrowserNodeLayout(worktree, instanceId, saved);
    if (minimized && browserFocusedId === instanceId)
      useBrowserMapStore.getState().focus(worktree, null);
  };

  const startBrowserDrag = (
    instanceId: string,
    event: PointerEvent<HTMLDivElement>,
  ) => {
    if (event.button !== 0) return;
    if (browserFocusedRef.current === browserNodeId(instanceId)) return;
    if (
      event.target instanceof Element &&
      event.target.closest(
        "button, input, textarea, select, [contenteditable='true'], [data-browser-tab-strip]",
      ) !== null
    ) {
      return;
    }
    dropped.current = false;
    selectBrowser(instanceId);
    const nodeId = browserNodeId(instanceId);
    const placement = browserLatest.current.browserPlaces.get(instanceId);
    const corner = shown.current.get(nodeId) ?? placement?.corner;
    if (!corner) return;
    const size = browserLatest.current.browserSizeOf(instanceId);
    const origin = { x: event.clientX, y: event.clientY };
    const start = onCanvas(event.clientX, event.clientY);
    const offset = { x: start.x - corner.x, y: start.y - corner.y };
    let moving = false;
    let last = corner;
    const move = (moment: globalThis.PointerEvent) => {
      if (
        !moving &&
        Math.hypot(moment.clientX - origin.x, moment.clientY - origin.y) <
          DRAG_THRESHOLD
      ) {
        return;
      }
      moving = true;
      window.getSelection()?.removeAllRanges();
      const at = onCanvas(moment.clientX, moment.clientY);
      const desired = {
        x: at.x - offset.x,
        y: at.y - offset.y,
      };
      const boxes: BrowserObstacle[] = [
        ...browserLatest.current.teamObstacles,
        ...browserLatest.current.emulatorObstacles,
      ];
      for (const [otherId, other] of browserLatest.current.browserPlaces) {
        if (otherId === instanceId) continue;
        boxes.push({
          id: browserNodeId(otherId),
          corner: other.corner,
          size: other.size,
        });
      }
      const resolved = resolveBrowserCorner(desired, size, boxes);
      last = resolved;
      setBrowserDrag({ instanceId, position: resolved });
    };
    const release = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
      if (!moving) return;
      dropped.current = true;
      const existing = browserLatest.current.browserLayouts[instanceId];
      const expanded = browserLayoutSize(existing);
      const saved: BrowserNodeLayout = {
        x: Math.round(last.x),
        y: Math.round(last.y),
        width: expanded.width,
        height: expanded.height,
        minimized: existing?.minimized === true,
      };
      saveBrowserNodeLayout(worktree, instanceId, saved);
      setBrowserDrag(null);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
  };

  const startBrowserResize = (
    instanceId: string,
    edge: "right" | "bottom" | "corner",
    event: PointerEvent<HTMLDivElement>,
  ) => {
    event.stopPropagation();
    if (event.button !== 0) return;
    const first = browserSizeOf(instanceId);
    const cy = canvas.current;
    cy?.stop(true);
    const zoom = cy?.zoom() ?? 1;
    const origin = { x: event.clientX, y: event.clientY };
    let last = first;
    let pendingFrame = 0;
    const move = (moment: globalThis.PointerEvent) => {
      const dx = (moment.clientX - origin.x) / zoom;
      const dy = (moment.clientY - origin.y) / zoom;
      last = clampBrowserSize({
        width: edge === "bottom" ? first.width : first.width + dx,
        height: edge === "right" ? first.height : first.height + dy,
      });
      if (pendingFrame) return;
      pendingFrame = requestAnimationFrame(() => {
        pendingFrame = 0;
        setBrowserResizing({ instanceId, size: last });
      });
    };
    const release = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
      if (pendingFrame) cancelAnimationFrame(pendingFrame);
      pendingFrame = 0;
      const existing = browserLatest.current.browserLayouts[instanceId];
      const placement = browserLatest.current.browserPlaces.get(instanceId);
      const boxes: BrowserObstacle[] = [
        ...browserLatest.current.teamObstacles,
        ...browserLatest.current.emulatorObstacles,
      ];
      for (const [otherId, other] of browserLatest.current.browserPlaces) {
        if (otherId === instanceId) continue;
        boxes.push({
          id: browserNodeId(otherId),
          corner: other.corner,
          size: other.size,
        });
      }
      const baseCorner =
        placement?.corner ??
        (existing ? { x: existing.x, y: existing.y } : { x: 0, y: 0 });
      const corner = resolveBrowserCorner(baseCorner, last, boxes);
      const saved: BrowserNodeLayout = {
        x: Math.round(corner.x),
        y: Math.round(corner.y),
        width: last.width,
        height: last.height,
        minimized: false,
      };
      saveBrowserNodeLayout(worktree, instanceId, saved);
      setBrowserResizing(null);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
  };

  const setEmulatorMinimized = (sessionId: string, minimized: boolean) => {
    const existing = emulatorLatest.current.emulatorLayouts[sessionId];
    const placement = emulatorLatest.current.emulatorPlaces.get(sessionId);
    const expanded = emulatorLayoutSize(existing);
    const corner =
      placement?.corner ??
      (existing ? { x: existing.x, y: existing.y } : { x: 0, y: 0 });
    const saved: EmulatorNodeLayout = {
      x: Math.round(corner.x),
      y: Math.round(corner.y),
      width: expanded.width,
      height: expanded.height,
      minimized,
    };
    saveEmulatorNodeLayout(worktree, sessionId, saved);
    if (minimized && emulatorFocusedId === sessionId)
      useEmulatorMapStore.getState().focus(worktree, null);
    if (!minimized) selectEmulator(sessionId);
  };

  const emulatorDragObstacles = (sessionId: string): BrowserObstacle[] => {
    const boxes: BrowserObstacle[] = [...emulatorLatest.current.teamObstacles];
    for (const [otherId, other] of emulatorLatest.current.browserPlaces) {
      boxes.push({
        id: browserNodeId(otherId),
        corner: other.corner,
        size: other.size,
      });
    }
    for (const [otherId, other] of emulatorLatest.current.emulatorPlaces) {
      if (otherId === sessionId) continue;
      boxes.push({
        id: emulatorNodeId(otherId),
        corner: other.corner,
        size: other.size,
      });
    }
    return boxes;
  };

  const startEmulatorDrag = (
    sessionId: string,
    event: PointerEvent<HTMLDivElement>,
  ) => {
    if (event.button !== 0) return;
    if (emulatorFocusedRef.current === emulatorNodeId(sessionId)) return;
    if (
      event.target instanceof Element &&
      event.target.closest(
        "button, input, textarea, select, [contenteditable='true']",
      ) !== null
    ) {
      return;
    }
    dropped.current = false;
    selectEmulator(sessionId);
    const nodeId = emulatorNodeId(sessionId);
    const placement = emulatorLatest.current.emulatorPlaces.get(sessionId);
    const corner = shown.current.get(nodeId) ?? placement?.corner;
    if (!corner) return;
    const size = emulatorLatest.current.emulatorSizeOf(sessionId);
    const origin = { x: event.clientX, y: event.clientY };
    const start = onCanvas(event.clientX, event.clientY);
    const offset = { x: start.x - corner.x, y: start.y - corner.y };
    let moving = false;
    let last = corner;
    const move = (moment: globalThis.PointerEvent) => {
      if (
        !moving &&
        Math.hypot(moment.clientX - origin.x, moment.clientY - origin.y) <
          DRAG_THRESHOLD
      ) {
        return;
      }
      moving = true;
      window.getSelection()?.removeAllRanges();
      const at = onCanvas(moment.clientX, moment.clientY);
      const desired = { x: at.x - offset.x, y: at.y - offset.y };
      const resolved = resolveEmulatorCorner(
        desired,
        size,
        emulatorDragObstacles(sessionId),
      );
      last = resolved;
      setEmulatorDrag({ sessionId, position: resolved });
    };
    const release = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
      if (!moving) return;
      dropped.current = true;
      const existing = emulatorLatest.current.emulatorLayouts[sessionId];
      const expanded = emulatorLayoutSize(existing);
      const saved: EmulatorNodeLayout = {
        x: Math.round(last.x),
        y: Math.round(last.y),
        width: expanded.width,
        height: expanded.height,
        minimized: existing?.minimized === true,
      };
      saveEmulatorNodeLayout(worktree, sessionId, saved);
      setEmulatorDrag(null);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
  };

  const startEmulatorResize = (
    sessionId: string,
    edge: "right" | "bottom" | "corner",
    event: PointerEvent<HTMLDivElement>,
  ) => {
    event.stopPropagation();
    if (event.button !== 0) return;
    const first = emulatorSizeOf(sessionId);
    const cy = canvas.current;
    cy?.stop(true);
    const zoom = cy?.zoom() ?? 1;
    const origin = { x: event.clientX, y: event.clientY };
    let last = first;
    let pendingFrame = 0;
    const move = (moment: globalThis.PointerEvent) => {
      const dx = (moment.clientX - origin.x) / zoom;
      const dy = (moment.clientY - origin.y) / zoom;
      last = clampEmulatorSize({
        width: edge === "bottom" ? first.width : first.width + dx,
        height: edge === "right" ? first.height : first.height + dy,
      });
      if (pendingFrame) return;
      pendingFrame = requestAnimationFrame(() => {
        pendingFrame = 0;
        setEmulatorResizing({ sessionId, size: last });
      });
    };
    const release = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
      if (pendingFrame) cancelAnimationFrame(pendingFrame);
      pendingFrame = 0;
      const existing = emulatorLatest.current.emulatorLayouts[sessionId];
      const placement = emulatorLatest.current.emulatorPlaces.get(sessionId);
      const baseCorner =
        placement?.corner ??
        (existing ? { x: existing.x, y: existing.y } : { x: 0, y: 0 });
      const corner = resolveEmulatorCorner(
        baseCorner,
        last,
        emulatorDragObstacles(sessionId),
      );
      const saved: EmulatorNodeLayout = {
        x: Math.round(corner.x),
        y: Math.round(corner.y),
        width: last.width,
        height: last.height,
        minimized: false,
      };
      saveEmulatorNodeLayout(worktree, sessionId, saved);
      setEmulatorResizing(null);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
  };

  // A press on a card is a drag once the pointer has moved past the threshold; a press on a button is not.
  const startDrag = (id: string, event: PointerEvent<HTMLDivElement>) => {
    // Each press starts afresh: a drop that no click followed must not swallow the next click.
    dropped.current = false;
    if (event.button !== 0) return;
    if ((event.target as Element).closest("button, textarea")) return;
    const isNote = noteNameOf(id) !== null;
    // The pointer's offset is taken from where the card is drawn now.
    const corner = shown.current.get(id) ?? latest.current.placed.get(id);
    if (!corner) return;
    const origin = { x: event.clientX, y: event.clientY };
    const start = onCanvas(event.clientX, event.clientY);
    const offset = { x: start.x - corner.x, y: start.y - corner.y };
    // Pointer events can outrun a React commit. Compare with the last requested slot.
    let slot: ReturnType<typeof dropAt> | null = null;
    let layout = latest.current.dropAt;
    let lastPosition: TeamPosition | null = null;
    let moving = false;
    const move = (moment: globalThis.PointerEvent) => {
      if (
        !moving &&
        Math.hypot(moment.clientX - origin.x, moment.clientY - origin.y) <
          DRAG_THRESHOLD
      ) {
        return;
      }
      moving = true;
      // A drag is not text: a selection the press began is dropped.
      window.getSelection()?.removeAllRanges();
      const at = onCanvas(moment.clientX, moment.clientY);
      const left = at.x - offset.x;
      if (isNote) {
        const now = latest.current;
        const next = noteSlotAt(
          topRowCardsOf(now.base, (other) => now.sizeNowOf(other).width),
          now.notes.map(({ name }) => noteNodeId(name)),
          now.noteSlots,
          id,
          left,
        );
        if (next !== now.noteSlots) setNoteSlots(next);
        setDrag({ id, position: { x: left, y: TOP_ROW_Y } });
      } else {
        const position = { x: left, y: at.y - offset.y };
        lastPosition = position;
        // Keep the node and the glide's starting corner together, even between React commits.
        shown.current.set(id, position);
        moveCards(new Map([[id, position]]));
        const current = latest.current.dropAt;
        if (current !== layout || !slot?.sameSlot(position)) {
          layout = current;
          slot = current(id, position);
          setDrag({ id, position });
        }
      }
    };
    const release = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
      if (!moving) return;
      dropped.current = true;
      const held = latest.current;
      if (lastPosition && held.base.has(id)) {
        const drop = held.dropAt(id, lastPosition);
        const store = useTeamStore.getState();
        store.setExtraRows(id, drop.rows);
        if (drop.order !== held.siblingOrder) store.setSiblingOrder(drop.order);
      }
      setDrag(null);
    };
    // On the window, not the card: a fast pointer that leaves the card still moves it, and no capture retargets the click.
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
  };

  // A press on a card's right side, bottom or corner resizes it: the size follows the pointer in canvas units, and
  // the store keeps the size it ends at. An open terminal's size is its own, and so is a card's.
  const startResize = (
    id: string,
    edge: "right" | "bottom" | "corner",
    event: PointerEvent<HTMLDivElement>,
  ) => {
    event.stopPropagation();
    if (event.button !== 0) return;
    const terminal = useTeamStore.getState().openIds.includes(id);
    const clamp = terminal ? clampTerminalSize : clampSize;
    const first = sizeNowOf(id);
    const cy = canvas.current;
    // Opening can still be moving the camera when the user grabs the resize handle.
    cy?.stop(true);
    const zoom = cy?.zoom() ?? 1;
    const origin = { x: event.clientX, y: event.clientY };
    let last = first;
    // One commit per frame with the latest size: a pointermove per commit re-rendered the whole canvas.
    let pendingFrame = 0;
    const move = (moment: globalThis.PointerEvent) => {
      const dx = (moment.clientX - origin.x) / zoom;
      const dy = (moment.clientY - origin.y) / zoom;
      last = clamp({
        width: edge === "bottom" ? first.width : first.width + dx,
        height: edge === "right" ? first.height : first.height + dy,
      });
      if (pendingFrame) return;
      pendingFrame = requestAnimationFrame(() => {
        pendingFrame = 0;
        setResizing({ id, size: last });
      });
    };
    const release = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
      if (pendingFrame) cancelAnimationFrame(pendingFrame);
      pendingFrame = 0;
      const store = useTeamStore.getState();
      if (terminal) store.setTerminalSize(id, last);
      else store.setCardSize(id, last);
      // The terminal sends its final size now that the pointer has let go.
      setResizing(null);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
  };

  const setEmulatorLink = useCallback(
    (sessionId: string, memberId: string, connected: boolean) => {
      void useEmulatorStore
        .getState()
        .setLink(worktree, sessionId, memberId, connected)
        .catch((error: unknown) => {
          toast.error(
            connected
              ? copy.emulator.node.messages.linkFailed
              : copy.emulator.node.messages.unlinkFailed,
            { description: errorMessage(error) },
          );
        });
    },
    [worktree],
  );

  // A connection the team accepts: a line between two handles means what linkOf says it means, and the team keeps it
  // only when the rule for that kind of line allows it.
  const connectCards = (connection: {
    source: string;
    target: string;
    sourceHandle: string;
    targetHandle: string;
  }) => {
    if (
      browserTabIdOf(connection.source) !== null ||
      browserTabIdOf(connection.target) !== null
    ) {
      return;
    }
    const { members: now, pairs: linked } = latest.current;
    const store = useTeamStore.getState();
    const note = noteNameOf(connection.source);
    if (note !== null || noteNameOf(connection.target) !== null) {
      if (
        note !== null &&
        store.notes.some(
          (item) => item.worktree === worktree && item.name === note,
        ) &&
        linkCandidates(
          now,
          worktree,
          linkedMemberIds(store.noteLinks, worktree, note),
        ).some(
          (member) => member.id === connection.target && !isPlainShell(member),
        )
      ) {
        void store.linkNote(worktree, note, connection.target);
      }
      return;
    }
    const sourceEmulator = emulatorSessionIdOf(connection.source);
    const targetEmulator = emulatorSessionIdOf(connection.target);
    if (sourceEmulator !== null || targetEmulator !== null) {
      if (sourceEmulator !== null && targetEmulator !== null) return;
      const sessionId = sourceEmulator ?? targetEmulator;
      const memberId =
        sourceEmulator !== null ? connection.target : connection.source;
      if (sessionId === null) return;
      const session = latest.current.emulators.find(
        (candidate) => candidate.id === sessionId,
      );
      if (!session || !isEmulatorSessionLinkable(session)) return;
      if (
        !latest.current.linkableMemberIds.has(memberId) ||
        !now.some((member) => member.id === memberId)
      ) {
        return;
      }
      setEmulatorLink(sessionId, memberId, true);
      return;
    }
    const link = linkOf(connection);
    if (!link) return;
    const allowed =
      link.kind === "orchestrates"
        ? canOrchestrate(now, link.parent, link.child)
        : isValidConnection(
            { source: link.from, target: link.to },
            now,
            linked,
          );
    if (!allowed) return;
    if (link.kind === "orchestrates") store.setParent(link.child, link.parent);
    else store.setLinked(link.from, link.to, true);
  };

  // A press on a handle draws a line from it to the pointer; the card it is let go on takes the line.
  const startLink = (
    from: string,
    handle: HandleName,
    event: PointerEvent<HTMLElement>,
  ) => {
    // The press is for the handle, not the card: no drag starts.
    event.stopPropagation();
    const cy = canvas.current;
    if (event.button !== 0 || !cy) return;
    const node = cy.getElementById(from);
    if (node.empty()) return;
    const size = { width: node.width(), height: node.height() };
    const anchor = handleAnchor(cornerOf(node.position(), size), handle, size);
    const drawTo = (clientX: number, clientY: number) => {
      linkDraw.current = { anchor, point: onCanvas(clientX, clientY) };
      cy.emit("render");
    };
    const cancel = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", cancel);
      linkDraw.current = null;
      cy.emit("render");
    };
    const move = (moment: globalThis.PointerEvent) =>
      drawTo(moment.clientX, moment.clientY);
    const release = (moment: globalThis.PointerEvent) => {
      cancel();
      // A release on the target's handle counts as well as on its body: the handles sit beside the card, in its wrapper.
      const to = document
        .elementFromPoint(moment.clientX, moment.clientY)
        ?.closest<HTMLElement>("[data-owner]")?.dataset.owner;
      if (to && to !== from) {
        connectCards({
          source: from,
          target: to,
          sourceHandle: handle,
          targetHandle: OPPOSITE_HANDLE[handle],
        });
      }
    };
    drawTo(event.clientX, event.clientY);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", cancel);
  };

  // Delete (or Backspace) removes the picked lines: a tree line takes its member off its orchestrator, a pair is
  // unpaired. Typing in a field is left alone.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Delete" && event.key !== "Backspace") return;
      // A team kept hidden has picked lines of its own; the keys are for the team on the screen.
      if (!latest.current.selected) return;
      if (
        (event.target as HTMLElement).closest(
          "input, textarea, [contenteditable='true'], [data-browser-node], [data-emulator-node]",
        )
      ) {
        return;
      }
      const cy = canvas.current;
      const picked = cy?.edges(":selected[kind != 'wait'][kind != 'browser']");
      if (!cy || !picked || picked.empty()) return;
      const store = useTeamStore.getState();
      picked.forEach((edge) => {
        if (edge.data("kind") === "tree") {
          store.setParent(edge.target().id(), null);
        } else if (edge.data("kind") === "note") {
          const name = noteNameOf(edge.source().id());
          if (name !== null)
            void store.unlinkNote(worktree, name, edge.target().id());
        } else if (edge.data("kind") === "emulator") {
          const sessionId = emulatorSessionIdOf(edge.source().id());
          if (sessionId !== null)
            setEmulatorLink(sessionId, edge.target().id(), false);
        } else {
          store.setLinked(edge.source().id(), edge.target().id(), false);
        }
      });
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [worktree, setEmulatorLink]);

  // Where the held card would land: its place once the others have made room. The ghost is placed by the canvas's
  // own render, so it follows the zoom and the pan without a new render.
  const draggingNote = dragId !== null && noteNameOf(dragId) !== null;
  const spot =
    dragId && (draggingNote || targets !== base)
      ? placed.get(dragId)
      : undefined;
  const ghostSize =
    draggingNote && dragId
      ? { width: NOTE_WIDTH, height: noteHeights[dragId] ?? 96 }
      : sizeNowOf(dragId ?? "");
  useEffect(() => {
    spotRef.current = spot ?? null;
    canvas.current?.emit("render");
  }, [spot]);

  return (
    <div
      ref={root}
      role="group"
      inert={!selected}
      aria-hidden={!selected || undefined}
      className={cn("relative size-full", !selected && "invisible")}
      style={DOT_GRID}
      aria-label={copy.team.mapLabel}
      onKeyDownCapture={(event) => {
        const target = event.target instanceof Element ? event.target : null;
        // Escape and Shift+Escape inside xterm keep their existing terminal meaning.
        if (
          focusedId &&
          event.key === "Escape" &&
          !event.shiftKey &&
          target &&
          event.currentTarget.contains(target) &&
          !target.closest(".xterm, [role='menu'], [role='dialog']")
        ) {
          event.preventDefault();
          event.stopPropagation();
          returnToMap();
          return;
        }
        if (
          browserFocusedId &&
          event.key === "Escape" &&
          target &&
          event.currentTarget.contains(target) &&
          (event.shiftKey
            ? !target.closest("[role='menu'], [role='dialog']")
            : !target.closest(
                "[data-browser-instance-pane], [role='menu'], [role='dialog'], [role='listbox']",
              ))
        ) {
          event.preventDefault();
          event.stopPropagation();
          useBrowserMapStore.getState().focus(worktree, null);
          return;
        }
        if (
          emulatorFocusedId &&
          event.key === "Escape" &&
          target &&
          event.currentTarget.contains(target) &&
          (event.shiftKey
            ? !target.closest("[role='menu'], [role='dialog']")
            : !target.closest(
                "[data-emulator-surface], [role='toolbar'], [role='menu'], [role='dialog'], [role='listbox']",
              ))
        ) {
          event.preventDefault();
          event.stopPropagation();
          useEmulatorMapStore.getState().focus(worktree, null);
          return;
        }
        if (
          !anyFocused &&
          selectedBrowserId !== null &&
          event.key === "Escape" &&
          target &&
          event.currentTarget.contains(target) &&
          !target.closest(
            "input, textarea, [contenteditable='true'], [data-browser-node], [data-emulator-node], [role='menu'], [role='dialog'], [role='listbox']",
          )
        ) {
          selectBrowser(null);
        }
        if (
          !anyFocused &&
          selectedEmulatorId !== null &&
          event.key === "Escape" &&
          target &&
          event.currentTarget.contains(target) &&
          !target.closest(
            "input, textarea, [contenteditable='true'], [data-browser-node], [data-emulator-node], [role='menu'], [role='dialog'], [role='listbox']",
          )
        ) {
          selectEmulator(null);
        }
      }}
    >
      {/* Cytoscape sets the position of its own container, so the box that sizes it is this one. */}
      <div
        inert={anyFocused}
        className={cn("absolute inset-0", anyFocused && "invisible")}
      >
        <div ref={surface} className="size-full" />
      </div>
      {/* HTML focus and scrolling inside a card must not move the overlay independently of Cytoscape. */}
      <div className="pointer-events-none absolute inset-0 overflow-hidden supports-[overflow:clip]:overflow-clip">
        {spot && (
          <div
            ref={ghost}
            aria-hidden
            className="absolute top-0 left-0 origin-top-left rounded-lg border-2 border-dashed border-ring/70 bg-ring/10"
            style={{ width: ghostSize.width, height: ghostSize.height }}
          />
        )}
        <svg
          aria-hidden
          className="pointer-events-none absolute inset-0 size-full overflow-visible"
        >
          <line
            ref={linkLine}
            className="stroke-ring"
            strokeWidth={1.5}
            strokeDasharray="4 4"
            style={{ display: "none" }}
          />
        </svg>
        {members.flatMap((member) => {
          if (!base.has(member.id)) return [];
          const open = openIds.includes(member.id);
          const terminalFocused = focusedId === member.id;
          const hiddenInFocus = anyFocused && !terminalFocused;
          return [
            <div
              key={member.id}
              data-owner={member.id}
              data-terminal-focus={terminalFocused || undefined}
              inert={hiddenInFocus}
              ref={(element) => {
                if (element) cards.current.set(member.id, element);
                else cards.current.delete(member.id);
              }}
              onPointerDown={(event) => {
                if (!terminalFocused) startDrag(member.id, event);
              }}
              onClickCapture={(event) => {
                // The click that ends a drag is not a pick.
                if (!dropped.current) {
                  selectBrowser(null);
                  selectEmulator(null);
                  return;
                }
                dropped.current = false;
                event.stopPropagation();
              }}
              // The card's size from its first render: a card shown again starts at its size, not at its natural one.
              style={
                terminalFocused
                  ? {
                      left: 16,
                      top: 54,
                      width: contextOpen
                        ? "max(100px, calc(100% - var(--workspace-context-width, 282px) - var(--workspace-context-edge, 17px) - 32px))"
                        : "calc(100% - 32px)",
                      height: "calc(100% - 70px)",
                      transform: "none",
                    }
                  : {
                      width: sizeNowOf(member.id).width,
                      height: sizeNowOf(member.id).height,
                    }
              }
              className={cn(
                "group pointer-events-auto absolute top-0 left-0 origin-top-left",
                terminalFocused &&
                  "z-10 [&_[data-handle]]:hidden [&_[data-resize]]:hidden",
                hiddenInFocus && "invisible",
              )}
            >
              <TerminalViewport.Provider value={terminalViewport}>
                <TeamNodeCard
                  member={member}
                  hasChildren={members.some(
                    (other) => other.parentId === member.id,
                  )}
                  expanded={expanded.includes(member.id)}
                  selected={member.id === selectedId}
                  open={open}
                  canOpen={!open}
                  active={selected && !hiddenInFocus}
                  visibleCards={visibleCards}
                  resizeLive={resizing?.id === member.id}
                  focused={terminalFocused}
                />
              </TerminalViewport.Provider>
              {/* Only an open node has a size of its own to change. */}
              {open && (
                <>
                  <ResizeDot
                    edge="right"
                    onStart={(event) => startResize(member.id, "right", event)}
                  />
                  <ResizeDot
                    edge="bottom"
                    onStart={(event) => startResize(member.id, "bottom", event)}
                  />
                  <ResizeDot
                    edge="corner"
                    onStart={(event) => startResize(member.id, "corner", event)}
                  />
                </>
              )}
              {member.kind === "agent" && (
                <HandleDot
                  handle="top"
                  onStart={(event) => startLink(member.id, "top", event)}
                />
              )}
              {member.orchestrator && (
                <HandleDot
                  handle="bottom"
                  onStart={(event) => startLink(member.id, "bottom", event)}
                />
              )}
              <HandleDot
                handle="left"
                onStart={(event) => startLink(member.id, "left", event)}
              />
              <HandleDot
                handle="right"
                onStart={(event) => startLink(member.id, "right", event)}
              />
            </div>,
          ];
        })}
        {notes.map((note) => {
          const id = noteNodeId(note.name);
          const linked = linkedMemberIds(noteLinks, worktree, note.name);
          const candidates = linkCandidates(members, worktree, linked).filter(
            (member) => !isPlainShell(member),
          );
          return (
            <div
              key={id}
              data-owner={id}
              inert={anyFocused}
              ref={(element) => {
                if (element) cards.current.set(id, element);
                else cards.current.delete(id);
              }}
              onPointerDown={(event) => startDrag(id, event)}
              onClick={(event) => {
                if (dropped.current) {
                  dropped.current = false;
                  return;
                }
                const target = event.target as Element;
                if (
                  !event.currentTarget.contains(target) ||
                  target.closest("button, textarea")
                )
                  return;
                selectBrowser(null);
                selectEmulator(null);
                useTeamStore
                  .getState()
                  .selectNote({ worktree, name: note.name });
              }}
              style={{ width: NOTE_WIDTH }}
              className={cn(
                "group pointer-events-auto absolute top-0 left-0 origin-top-left",
                anyFocused && "invisible",
              )}
            >
              <MemoTeamNoteNode note={note} />
              {candidates.length > 0 ? (
                <DropdownMenu modal={false}>
                  <DropdownMenuTrigger asChild>
                    <button
                      type="button"
                      aria-label={copy.team.note.link}
                      data-handle="left"
                      className={cn(HANDLE_STYLE, HANDLE_PLACE.left)}
                      onPointerDown={(event) => {
                        event.preventDefault();
                        event.currentTarget.focus();
                        startLink(id, "left", event);
                      }}
                    />
                  </DropdownMenuTrigger>
                  <DropdownMenuContent side="left">
                    {candidates.map((member) => (
                      <DropdownMenuItem
                        key={member.id}
                        onSelect={() =>
                          void useTeamStore
                            .getState()
                            .linkNote(worktree, note.name, member.id)
                        }
                      >
                        {member.role}
                      </DropdownMenuItem>
                    ))}
                  </DropdownMenuContent>
                </DropdownMenu>
              ) : linked.length > 0 ? (
                <span
                  aria-hidden
                  className={cn(
                    HANDLE_STYLE,
                    HANDLE_PLACE.left,
                    "pointer-events-none",
                  )}
                />
              ) : null}
            </div>
          );
        })}
        {browsers.flatMap((browser) => {
          const id = browserNodeId(browser.id);
          const placement = browserPlaces.get(browser.id);
          if (!placement) return [];
          const layout = browserLayouts[browser.id];
          const minimized = layout?.minimized === true;
          const focused = browserFocusedId === browser.id;
          const hiddenInFocus = anyFocused && !focused;
          const linked = browserLinkMembers.get(browser.id);
          const renderPane =
            selected &&
            focusedId === null &&
            emulatorFocusedId === null &&
            !minimized &&
            (browserFocusedId === null || focused);
          return [
            <div
              key={id}
              data-owner={id}
              data-browser-node-shell={browser.id}
              data-browser-instance-shell={browser.instanceId}
              inert={hiddenInFocus}
              ref={(element) => {
                if (element) cards.current.set(id, element);
                else cards.current.delete(id);
              }}
              style={
                focused
                  ? {
                      left: 16,
                      top: 54,
                      width: contextOpen
                        ? "max(100px, calc(100% - var(--workspace-context-width, 282px) - var(--workspace-context-edge, 17px) - 32px))"
                        : "calc(100% - 32px)",
                      height: "calc(100% - 70px)",
                      transform: "none",
                    }
                  : {
                      width: placement.size.width,
                      height: placement.size.height,
                    }
              }
              className={cn(
                "group pointer-events-auto absolute top-0 left-0 origin-top-left",
                focused && "z-10 [&_[data-resize]]:hidden",
                hiddenInFocus && "invisible",
                selectedBrowser === browser.id && !focused && "z-[1]",
              )}
            >
              <TeamBrowserNode
                instance={browser.instance}
                tab={browser.tab}
                ownerMember={linked?.owner ?? null}
                sharedMembers={linked?.shared ?? NO_LINKED_MEMBERS}
                selected={selectedBrowser === browser.id}
                minimized={minimized}
                focused={focused}
                renderPane={renderPane}
                active={
                  renderPane && (selectedBrowser === browser.id || focused)
                }
                visible={renderPane}
                onSelect={() => selectBrowser(browser.id)}
                onToggleMinimized={() =>
                  setBrowserMinimized(browser.id, !minimized)
                }
                onToggleFocus={() => {
                  selectBrowser(browser.id);
                  useBrowserMapStore
                    .getState()
                    .focus(worktree, focused ? null : browser.id);
                }}
                onDragStart={(event) => startBrowserDrag(browser.id, event)}
                onActivate={() => selectBrowser(browser.id)}
              />
              {!minimized && !focused && (
                <>
                  <ResizeDot
                    edge="right"
                    onStart={(event) =>
                      startBrowserResize(browser.id, "right", event)
                    }
                  />
                  <ResizeDot
                    edge="bottom"
                    onStart={(event) =>
                      startBrowserResize(browser.id, "bottom", event)
                    }
                  />
                  <ResizeDot
                    edge="corner"
                    onStart={(event) =>
                      startBrowserResize(browser.id, "corner", event)
                    }
                  />
                </>
              )}
            </div>,
          ];
        })}
        {emulators.flatMap((session) => {
          const id = emulatorNodeId(session.id);
          const placement = emulatorPlaces.get(session.id);
          if (!placement) return [];
          const layout = emulatorLayouts[session.id];
          const minimized = layout?.minimized === true;
          const focused = emulatorFocusedId === session.id;
          const hiddenInFocus = anyFocused && !focused;
          const title =
            session.deviceName.trim() ||
            session.title?.trim() ||
            copy.emulator.node.untitled;
          const linked = emulatorLinkMembers.get(session.id);
          // Every emulator card on the shown worktree keeps its screen mounted, so two devices can run side by side.
          const surfaceVisible =
            selected &&
            focusedId === null &&
            browserFocusedId === null &&
            !minimized &&
            (emulatorFocusedId === null || focused);
          const renderSurface = surfaceVisible;
          const active =
            surfaceVisible && (selectedEmulator === session.id || focused);
          return [
            <div
              key={id}
              data-owner={id}
              data-emulator-node-shell={session.id}
              data-emulator-device-shell={session.deviceId}
              inert={hiddenInFocus}
              ref={(element) => {
                if (element) cards.current.set(id, element);
                else cards.current.delete(id);
              }}
              style={
                focused
                  ? {
                      left: 16,
                      top: 54,
                      width: contextOpen
                        ? "max(100px, calc(100% - var(--workspace-context-width, 282px) - var(--workspace-context-edge, 17px) - 32px))"
                        : "calc(100% - 32px)",
                      height: "calc(100% - 70px)",
                      transform: "none",
                    }
                  : {
                      width: placement.size.width,
                      height: placement.size.height,
                    }
              }
              className={cn(
                "group pointer-events-auto absolute top-0 left-0 origin-top-left",
                focused && "z-10 [&_[data-resize]]:hidden",
                hiddenInFocus && "invisible",
                selectedEmulator === session.id && !focused && "z-[1]",
              )}
            >
              <TeamEmulatorNode
                session={session}
                selected={selectedEmulator === session.id}
                minimized={minimized}
                focused={focused}
                renderSurface={renderSurface}
                active={active}
                visible={renderSurface}
                linkedMembers={linked ?? NO_LINKED_MEMBERS}
                onSelect={() => selectEmulator(session.id)}
                onToggleMinimized={() =>
                  setEmulatorMinimized(session.id, !minimized)
                }
                onToggleFocus={() => {
                  selectEmulator(session.id);
                  useEmulatorMapStore
                    .getState()
                    .focus(worktree, focused ? null : session.id);
                }}
                onDragStart={(event) => startEmulatorDrag(session.id, event)}
              />
              {!minimized && !focused && (
                <>
                  <ResizeDot
                    edge="right"
                    onStart={(event) =>
                      startEmulatorResize(session.id, "right", event)
                    }
                  />
                  <ResizeDot
                    edge="bottom"
                    onStart={(event) =>
                      startEmulatorResize(session.id, "bottom", event)
                    }
                  />
                  <ResizeDot
                    edge="corner"
                    onStart={(event) =>
                      startEmulatorResize(session.id, "corner", event)
                    }
                  />
                  {(["top", "right", "bottom", "left"] as const).map(
                    (handle) => (
                      <EmulatorHandleDot
                        key={handle}
                        handle={handle}
                        label={copy.emulator.node.connect(title)}
                        onStart={(event) => startLink(id, handle, event)}
                      />
                    ),
                  )}
                </>
              )}
            </div>,
          ];
        })}
      </div>
      {selected && !anyFocused && (
        <>
          <MemoTeamMapActions worktree={worktree} />
          <MemoTeamNodeSearch
            members={members}
            notes={notes}
            browsers={browsers}
            emulators={emulators}
            onPick={pickSearch}
          />
          <MemoTeamZoomControls
            percent={zoomPercent}
            onZoom={zoomBy}
            onFit={fitMap}
          />
        </>
      )}
    </div>
  );
}

/** A standalone PTY cannot use note context. Existing links remain visible until removed. */
function isPlainShell(member: TeamMember): boolean {
  return (
    member.kind === "agent" &&
    member.harness === null &&
    member.sessionId !== null
  );
}
