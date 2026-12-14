/**
 * In-memory browser backend for the development mock: logical instances/tabs, live pages,
 * history, control, restoration and synthetic surface frames. Development only.
 */
import type {
  BrowserInstanceInfo,
  BrowserPageInfo,
  BrowserRegistrySnapshot,
  BrowserState,
  BrowserStatus,
  BrowserTabInfo,
  BrowserTabState,
  BrowserThumbnail,
  Holder,
  PageOwner,
  SurfaceInput,
} from "@/bindings";

type Args = Record<string, unknown>;

type MockErrorKind = "browser" | "browserEngineMissing" | "invalidBot";

interface MockError {
  kind: MockErrorKind;
  message: string;
}

interface HistoryEntry {
  url: string;
  title: string;
}

interface RecordingState {
  status: "recording" | "draft";
  markdown: string;
}

interface LivePage {
  id: number;
  owner: PageOwner;
  tabId: string | null;
  url: string;
  title: string;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  error: string | null;
  detached: boolean;
  agent: string | null;
  holder: Holder;
  touched: boolean;
  zoomPercent: number;
  muted: boolean;
  recording: RecordingState | null;
  history: HistoryEntry[];
  historyIndex: number;
}

interface InstanceRow {
  id: string;
  owner: PageOwner;
  title: string;
  profileId: string;
  selectedTabId: string | null;
  agentTabId: string | null;
  createdAt: number;
  updatedAt: number;
}

interface TabRow {
  id: string;
  instanceId: string;
  position: number;
  title: string;
  url: string;
  createdAt: number;
  updatedAt: number;
}

interface SyntheticFrame {
  width: number;
  height: number;
  pixels: Uint8Array;
}

interface SurfacePointer {
  x: number;
  y: number;
  leave: boolean;
}

interface SurfaceState {
  width: number;
  height: number;
  fps: number;
  visible: boolean;
  sequence: number;
  pending: SyntheticFrame | null;
  committed: SyntheticFrame | null;
  pointer: SurfacePointer | null;
  buttons: number;
  focused: boolean;
  lastText: string;
  lastKey: string;
  lastEdit: string;
  lastUsed: number;
}

export interface MockBrowserRegistryOptions {
  full: boolean;
  emit: (event: string, payload: unknown) => void;
  ensureEngine: () => void;
  thumbnailPng: string;
}

const DEFAULT_PROFILE_ID = "default";
const DEFAULT_TAB_TITLE = "New tab";
const MAX_TITLE_CHARS = 200;
const MAX_PROFILE_ID_CHARS = 64;
const MAX_TEXT_BYTES = 64 * 1024;
const MAX_SURFACE_WIDTH = 4096;
const MAX_SURFACE_HEIGHT = 2560;
const MIN_FPS = 1;
const MAX_FPS = 60;
const MAX_FRAME_WIDTH = 160;
const MAX_FRAME_HEIGHT = 100;

const MOCK_BROWSER_WORKTREE = "/home/dev/lynx-ide-worktrees/feat-auth";
const MOCK_MAIN_WORKTREE = "/home/dev/lynx-ide";
const MOCK_BOT_ID = "lead";

const HANDLED = new Set([
  "browser_open",
  "browser_state",
  "browser_navigate",
  "browser_back",
  "browser_forward",
  "browser_reload",
  "browser_stop",
  "browser_pages",
  "browser_thumbnails",
  "browser_page_new",
  "browser_page_show",
  "browser_page_close",
  "browser_place",
  "browser_hide",
  "browser_page_state",
  "browser_page_detach",
  "browser_page_attach",
  "browser_page_assign_agent",
  "browser_page_take_control",
  "browser_page_hand_back",
  "browser_page_recording_state",
  "browser_page_recording_start",
  "browser_page_recording_stop",
  "browser_page_recording_discard",
  "browser_page_share",
  "browser_page_recording_save_skill",
  "browser_registry_snapshot",
  "browser_instances_list",
  "browser_instance_get",
  "browser_instance_create",
  "browser_instance_rename",
  "browser_instance_delete",
  "browser_instance_duplicate",
  "browser_instance_select",
  "browser_tabs_list",
  "browser_tab_get",
  "browser_tab_state",
  "browser_tab_create",
  "browser_tab_open",
  "browser_tab_select",
  "browser_tab_rename",
  "browser_tab_delete",
  "browser_tab_move",
  "browser_tab_split",
  "browser_tab_duplicate",
  "browser_page_navigate",
  "browser_page_back",
  "browser_page_forward",
  "browser_page_reload",
  "browser_page_stop",
  "browser_page_find",
  "browser_page_stop_find",
  "browser_page_set_zoom",
  "browser_page_set_muted",
  "browser_surface_view",
  "browser_surface_frame",
  "browser_surface_input",
  "browser_close",
]);

function fail(kind: MockErrorKind, message: string): never {
  throw { kind, message } satisfies MockError;
}

function clone<T>(value: T): T {
  return structuredClone(value);
}

function clampInt(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  return Math.max(min, Math.min(max, Math.round(value)));
}

function finite(value: unknown): number {
  const number = Number(value);
  return Number.isFinite(number) ? number : 0;
}

function isControlCode(code: number): boolean {
  return code <= 0x1f || (code >= 0x7f && code <= 0x9f);
}

function hasControlText(text: string): boolean {
  for (let index = 0; index < text.length; index += 1) {
    if (isControlCode(text.charCodeAt(index))) return true;
  }
  return false;
}

function hasWhitespaceText(text: string): boolean {
  for (let index = 0; index < text.length; index += 1) {
    const code = text.charCodeAt(index);
    if (
      code <= 0x20 ||
      code === 0x7f ||
      code === 0xa0 ||
      code === 0x1680 ||
      (code >= 0x2000 && code <= 0x200a) ||
      code === 0x2028 ||
      code === 0x2029 ||
      code === 0x202f ||
      code === 0x205f ||
      code === 0x3000 ||
      code === 0xfeff
    ) {
      return true;
    }
  }
  return false;
}

function replaceControlText(text: string): string {
  let output = "";
  for (const character of text) {
    const code = character.codePointAt(0) ?? 0;
    output += isControlCode(code) ? " " : character;
  }
  return output;
}

function normalizeAddress(raw: string): string {
  const value = raw.trim();
  if (value === "" || hasWhitespaceText(value)) {
    fail("browser", "enter an http or https address");
  }
  if (value === "about:blank") return value;
  let candidate: string;
  if (value.includes("://")) {
    candidate = value;
  } else {
    const authority = value.split(/[/?#]/, 1)[0] ?? value;
    const host = authority.includes(":")
      ? authority.slice(0, authority.lastIndexOf(":"))
      : authority;
    if (host === "localhost" || host === "127.0.0.1" || host === "[::1]") {
      candidate = `http://${value}`;
    } else if (value.includes(".")) {
      candidate = `https://${value}`;
    } else {
      fail("browser", "enter an http or https address");
    }
  }
  let parsed: URL;
  try {
    parsed = new URL(candidate);
  } catch {
    fail("browser", "enter an http or https address");
  }
  if (
    (parsed.protocol !== "http:" && parsed.protocol !== "https:") ||
    parsed.hostname === ""
  ) {
    fail("browser", "enter an http or https address");
  }
  return parsed.href;
}

function validateOwner(input: unknown): PageOwner {
  if (typeof input !== "object" || input === null) {
    fail(
      "browser",
      "a browser owner needs a non-empty worktree path or bot id",
    );
  }
  const owner = input as Record<string, unknown>;
  if (owner.kind === "personal") return { kind: "personal" };
  if (
    owner.kind === "workspace" &&
    typeof owner.worktreePath === "string" &&
    owner.worktreePath.trim() !== ""
  ) {
    return { kind: "workspace", worktreePath: owner.worktreePath };
  }
  if (
    owner.kind === "bot" &&
    typeof owner.id === "string" &&
    owner.id.trim() !== ""
  ) {
    return { kind: "bot", id: owner.id };
  }
  fail("browser", "a browser owner needs a non-empty worktree path or bot id");
}

function ownerKey(owner: PageOwner): string {
  switch (owner.kind) {
    case "personal":
      return "personal";
    case "workspace":
      return `workspace:${owner.worktreePath}`;
    case "bot":
      return `bot:${owner.id}`;
  }
}

function sameOwner(left: PageOwner, right: PageOwner): boolean {
  return ownerKey(left) === ownerKey(right);
}

function normalizeTitle(raw: string): string {
  const title = raw.trim();
  if (
    title === "" ||
    [...title].length > MAX_TITLE_CHARS ||
    hasControlText(title)
  ) {
    fail(
      "browser",
      "a browser title must be one line of at most 200 characters",
    );
  }
  return title;
}

function displayTitle(raw: string): string {
  return [...replaceControlText(raw).trim()]
    .slice(0, MAX_TITLE_CHARS)
    .join("")
    .trim();
}

function normalizeProfileId(raw: string | null | undefined): string {
  if (raw === null || raw === undefined) return DEFAULT_PROFILE_ID;
  const value = raw.trim();
  if (value === "") return DEFAULT_PROFILE_ID;
  if (
    value === "." ||
    value === ".." ||
    [...value].length > MAX_PROFILE_ID_CHARS ||
    !/^[a-z0-9._-]+$/.test(value)
  ) {
    fail(
      "browser",
      "a browser profile id is lowercase letters, digits, dots, dashes and underscores, up to 64 characters",
    );
  }
  return value;
}

function defaultInstanceTitle(owner: PageOwner): string {
  switch (owner.kind) {
    case "personal":
      return "Personal";
    case "workspace": {
      const name = owner.worktreePath
        .split(/[\\/]/)
        .filter((part) => part !== "")
        .at(-1);
      return name ?? "Project";
    }
    case "bot":
      return owner.id;
  }
}

function refreshHistoryFlags(page: LivePage): void {
  page.canGoBack = page.historyIndex > 0;
  page.canGoForward = page.historyIndex < page.history.length - 1;
}

function hashText(text: string): number {
  let hash = 2166136261;
  for (let index = 0; index < text.length; index += 1) {
    hash ^= text.charCodeAt(index);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
}

function syntheticFrame(page: LivePage, surface: SurfaceState): SyntheticFrame {
  const viewWidth = Math.max(1, surface.width);
  const viewHeight = Math.max(1, surface.height);
  const scale = Math.min(
    1,
    MAX_FRAME_WIDTH / viewWidth,
    MAX_FRAME_HEIGHT / viewHeight,
  );
  const width = Math.max(1, Math.round(viewWidth * scale));
  const height = Math.max(1, Math.round(viewHeight * scale));
  const pixels = new Uint8Array(width * height * 4);
  const seed = hashText(
    `${page.id}|${page.owner.kind}|${page.url}|${page.title}|${page.holder}|${page.agent ?? ""}|${page.zoomPercent}|${page.muted ? 1 : 0}|${surface.lastUsed}|${surface.focused ? 1 : 0}|${surface.lastText}|${surface.lastKey}|${surface.lastEdit}`,
  );
  const baseR = 28 + (seed & 0x1f);
  const baseG = 32 + ((seed >>> 5) & 0x1f);
  const baseB = 48 + ((seed >>> 10) & 0x1f);
  const accent =
    page.error !== null
      ? ([224, 96, 96] as const)
      : page.holder === "person"
        ? ([224, 148, 72] as const)
        : page.loading
          ? ([86, 156, 232] as const)
          : ([96, 168, 172] as const);

  const fillRect = (
    x: number,
    y: number,
    rectWidth: number,
    rectHeight: number,
    red: number,
    green: number,
    blue: number,
  ) => {
    const left = Math.max(0, Math.min(width, Math.round(x)));
    const top = Math.max(0, Math.min(height, Math.round(y)));
    const right = Math.max(left, Math.min(width, Math.round(x + rectWidth)));
    const bottom = Math.max(top, Math.min(height, Math.round(y + rectHeight)));
    const r = Math.max(0, Math.min(255, Math.round(red)));
    const g = Math.max(0, Math.min(255, Math.round(green)));
    const b = Math.max(0, Math.min(255, Math.round(blue)));
    for (let row = top; row < bottom; row += 1) {
      let offset = (row * width + left) * 4;
      for (let column = left; column < right; column += 1) {
        pixels[offset] = r;
        pixels[offset + 1] = g;
        pixels[offset + 2] = b;
        pixels[offset + 3] = 255;
        offset += 4;
      }
    }
  };

  for (let row = 0; row < height; row += 1) {
    const shade = Math.round((row / Math.max(1, height)) * 10);
    let offset = row * width * 4;
    for (let column = 0; column < width; column += 1) {
      const leftShade = column < width * 0.08 ? 6 : 0;
      pixels[offset] = baseR + shade + leftShade;
      pixels[offset + 1] = baseG + shade + leftShade;
      pixels[offset + 2] = baseB + shade + leftShade;
      pixels[offset + 3] = 255;
      offset += 4;
    }
  }

  const headerHeight = Math.max(8, Math.floor(height * 0.14));
  const sidebarWidth = Math.max(8, Math.floor(width * 0.22));
  fillRect(0, 0, width, headerHeight, baseR + 24, baseG + 28, baseB + 36);
  fillRect(
    0,
    headerHeight,
    sidebarWidth,
    height - headerHeight,
    baseR + 12,
    baseG + 16,
    baseB + 22,
  );
  fillRect(
    0,
    0,
    Math.max(2, Math.floor(width * 0.012)),
    height,
    accent[0],
    accent[1],
    accent[2],
  );
  fillRect(
    0,
    height - Math.max(4, Math.floor(height * 0.05)),
    width,
    Math.max(4, Math.floor(height * 0.05)),
    baseR + 8,
    baseG + 12,
    baseB + 18,
  );

  const contentLeft = sidebarWidth + Math.max(6, Math.floor(width * 0.05));
  const contentRight = width - Math.max(6, Math.floor(width * 0.05));
  const cardCount = page.error !== null ? 1 : 2 + (seed % 3);
  const top = headerHeight + Math.max(6, Math.floor(height * 0.07));
  const available = Math.max(
    1,
    height - top - Math.max(8, Math.floor(height * 0.1)),
  );
  const gap = Math.max(4, Math.floor(height * 0.04));
  const cardHeight = Math.max(
    8,
    Math.floor((available - gap * (cardCount - 1)) / cardCount),
  );
  for (let index = 0; index < cardCount; index += 1) {
    const y = top + index * (cardHeight + gap);
    fillRect(
      contentLeft,
      y,
      Math.max(8, contentRight - contentLeft),
      cardHeight,
      baseR + 26,
      baseG + 30,
      baseB + 40,
    );
    fillRect(
      contentLeft + 6,
      y + 5,
      Math.max(4, Math.floor((contentRight - contentLeft) * 0.45)),
      Math.max(2, Math.floor(cardHeight * 0.16)),
      170,
      184,
      204,
    );
    fillRect(
      contentLeft + 6,
      y + 9 + Math.max(4, Math.floor(cardHeight * 0.28)),
      Math.max(4, Math.floor((contentRight - contentLeft) * 0.68)),
      Math.max(1, Math.floor(cardHeight * 0.1)),
      116,
      132,
      156,
    );
  }

  if (surface.pointer !== null && !surface.pointer.leave) {
    const px = clampInt((surface.pointer.x / viewWidth) * width, 0, width - 1);
    const py = clampInt(
      (surface.pointer.y / viewHeight) * height,
      0,
      height - 1,
    );
    const size = surface.buttons !== 0 ? 5 : 3;
    fillRect(px - size, py - size, size * 2 + 1, size * 2 + 1, 255, 255, 255);
    fillRect(
      px - size + 1,
      py - size + 1,
      size * 2 - 1,
      size * 2 - 1,
      accent[0],
      accent[1],
      accent[2],
    );
    fillRect(px - 1, py - 1, 2, 2, 20, 20, 24);
  }

  return { width, height, pixels };
}

function encodeFrame(sequence: number, frame: SyntheticFrame): Uint8Array {
  const bytes = new Uint8Array(12 + frame.pixels.length);
  const header = new DataView(bytes.buffer);
  header.setUint32(0, sequence >>> 0, true);
  header.setUint32(4, frame.width >>> 0, true);
  header.setUint32(8, frame.height >>> 0, true);
  bytes.set(frame.pixels, 12);
  return bytes;
}

function mouseButtonBit(button: string): number {
  switch (button) {
    case "left":
      return 1;
    case "middle":
      return 2;
    case "right":
      return 4;
    default:
      return 0;
  }
}

export class MockBrowserRegistry {
  private readonly options: MockBrowserRegistryOptions;
  private readonly instances = new Map<string, InstanceRow>();
  private instanceOrder: string[] = [];
  private readonly tabs = new Map<string, TabRow>();
  private readonly tabOrder = new Map<string, string[]>();
  private readonly tabPages = new Map<string, number>();
  private readonly pages = new Map<number, LivePage>();
  private readonly pageTabs = new Map<number, string>();
  private readonly agentPages = new Map<string, number>();
  private readonly thumbnails = new Map<number, string>();
  private readonly surfaces = new Map<number, SurfaceState>();
  private nextPageId = 1;
  private shownPage: number | null = null;
  private engineStatus: BrowserStatus = "stopped";
  private engineError: string | null = null;
  private quiet = true;
  private publishedInstancesJson = "";
  private publishedPagesJson = "";
  private readonly publishedStates = new Map<string, string>();
  private readonly publishedTabStates = new Map<string, string>();

  constructor(options: MockBrowserRegistryOptions) {
    this.options = options;
    if (options.full) this.seed();
    this.quiet = false;
    this.syncPublished();
  }

  handles(command: string): boolean {
    return HANDLED.has(command);
  }

  handle(command: string, args: Args): unknown {
    switch (command) {
      case "browser_open":
        return this.open(
          args.url === null || args.url === undefined ? null : String(args.url),
        );
      case "browser_state":
        return this.state();
      case "browser_navigate":
        this.navigate(String(args.url ?? args.input ?? ""));
        return null;
      case "browser_back":
        this.commandShown("back");
        return null;
      case "browser_forward":
        this.commandShown("forward");
        return null;
      case "browser_reload":
        this.commandShown("reload", Boolean(args.ignoreCache));
        return null;
      case "browser_stop":
        this.commandShown("stop");
        return null;
      case "browser_pages":
        return this.pagesList();
      case "browser_thumbnails":
        return this.thumbnailsList();
      case "browser_page_new":
        return this.newPage(
          String(args.worktreePath),
          args.url === null || args.url === undefined ? null : String(args.url),
        );
      case "browser_page_show":
        return this.showPage(Number(args.page));
      case "browser_page_close":
        this.closePage(Number(args.page));
        return null;
      case "browser_place":
      case "browser_hide":
        return null;
      case "browser_page_state":
        return this.pageState(Number(args.page));
      case "browser_page_detach":
        this.detachPage(Number(args.page));
        return null;
      case "browser_page_attach":
        this.attachPage(Number(args.page));
        return null;
      case "browser_page_assign_agent":
        this.assignAgentPage(Number(args.page));
        return null;
      case "browser_page_take_control":
        this.takeControl(Number(args.page));
        return null;
      case "browser_page_hand_back":
        this.handBack(Number(args.page));
        return null;
      case "browser_page_recording_state":
        return this.recordingState(Number(args.page));
      case "browser_page_recording_start":
        this.startRecording(Number(args.page));
        return null;
      case "browser_page_recording_stop":
        this.stopRecording(Number(args.page));
        return null;
      case "browser_page_recording_discard":
        this.discardRecording(Number(args.page));
        return null;
      case "browser_page_share":
        this.sharePage(Number(args.page));
        return null;
      case "browser_page_recording_save_skill":
        return this.saveRecordingSkill(args);
      case "browser_registry_snapshot":
        return this.registrySnapshot();
      case "browser_instances_list":
        return this.instanceList();
      case "browser_instance_get":
        return this.instanceGet(String(args.instanceId));
      case "browser_instance_create":
        return this.instanceCreate(
          args.owner as PageOwner,
          args.title === null || args.title === undefined
            ? null
            : String(args.title),
          args.profileId === null || args.profileId === undefined
            ? null
            : String(args.profileId),
          args.url === null || args.url === undefined ? null : String(args.url),
        );
      case "browser_instance_rename":
        return this.instanceRename(String(args.instanceId), String(args.title));
      case "browser_instance_delete":
        this.instanceDelete(String(args.instanceId));
        return null;
      case "browser_instance_duplicate":
        return this.instanceDuplicate(String(args.instanceId));
      case "browser_instance_select":
        return this.instanceSelect(
          String(args.instanceId),
          args.tabId === null || args.tabId === undefined
            ? null
            : String(args.tabId),
        );
      case "browser_tabs_list":
        return this.tabList(String(args.instanceId));
      case "browser_tab_get":
        return this.tabGet(String(args.tabId));
      case "browser_tab_state":
        return this.tabState(String(args.tabId));
      case "browser_tab_create":
        return this.tabCreate(
          String(args.instanceId),
          args.url === null || args.url === undefined ? null : String(args.url),
          args.activate === true,
        );
      case "browser_tab_open":
        return this.openTab(String(args.tabId), Boolean(args.show));
      case "browser_tab_select":
        return this.tabSelect(String(args.tabId));
      case "browser_tab_rename":
        return this.tabRename(String(args.tabId), String(args.title));
      case "browser_tab_delete":
        this.tabDelete(String(args.tabId));
        return null;
      case "browser_tab_move":
        return this.tabMove(
          String(args.tabId),
          String(args.targetInstanceId),
          args.position === null || args.position === undefined
            ? null
            : Number(args.position),
        );
      case "browser_tab_split":
        return this.tabSplit(
          String(args.tabId),
          args.title === null || args.title === undefined
            ? null
            : String(args.title),
          args.profileId === null || args.profileId === undefined
            ? null
            : String(args.profileId),
        );
      case "browser_tab_duplicate":
        return this.tabDuplicate(String(args.tabId));
      case "browser_page_navigate":
        this.pageNavigate(Number(args.page), String(args.url));
        return null;
      case "browser_page_back":
        this.pageBack(Number(args.page));
        return null;
      case "browser_page_forward":
        this.pageForward(Number(args.page));
        return null;
      case "browser_page_reload":
        this.pageReload(Number(args.page), Boolean(args.ignoreCache));
        return null;
      case "browser_page_stop":
        this.pageStop(Number(args.page));
        return null;
      case "browser_page_find":
        this.pageFind(Number(args.page), String(args.text ?? ""));
        return null;
      case "browser_page_stop_find":
        this.pageStopFind(Number(args.page));
        return null;
      case "browser_page_set_zoom":
        this.pageSetZoom(Number(args.page), args.percent);
        return null;
      case "browser_page_set_muted":
        this.pageSetMuted(Number(args.page), args.muted === true);
        return null;
      case "browser_surface_view":
        this.surfaceView(
          Number(args.page),
          finite(args.width),
          finite(args.height),
          args.visible === true,
          finite(args.fps),
        );
        return null;
      case "browser_surface_frame":
        return this.surfaceFrame(Number(args.page), Number(args.after));
      case "browser_surface_input":
        this.surfaceInput(Number(args.page), args.input as SurfaceInput);
        return null;
      case "browser_close":
        this.closeEngine();
        return null;
      default:
        return null;
    }
  }

  /** A background page for a remote preview, without the legacy shown page. */
  createBackgroundPage(
    owner: PageOwner,
    url: string,
    title: string,
  ): BrowserPageInfo {
    return this.newBackgroundPage(owner, url, title);
  }

  /** Starts the legacy engine and reports the shown page, for `__lynxMock`. */
  agentUsesBrowser(summary: string, agent: string): number {
    this.engineStatus = "running";
    this.engineError = null;
    this.quiet = false;
    this.emitStateChanges(true);
    const featOwner: PageOwner = {
      kind: "workspace",
      worktreePath: MOCK_BROWSER_WORKTREE,
    };
    const page =
      this.agentPages.get(ownerKey(featOwner)) ?? this.shownPage ?? 0;
    this.emit("browser-agent-activity", {
      tool: "browser_navigate",
      summary,
      agent,
      page,
    });
    return page;
  }

  private emit(event: string, payload: unknown): void {
    this.options.emit(event, payload);
  }

  private now(): number {
    return Math.floor(Date.now() / 1000);
  }

  private ensureEngine(): void {
    this.options.ensureEngine();
    this.engineStatus = "running";
    this.engineError = null;
  }

  private seed(): void {
    const now = this.now();
    const thumbnail = this.options.thumbnailPng;

    const featOwner: PageOwner = {
      kind: "workspace",
      worktreePath: MOCK_BROWSER_WORKTREE,
    };
    const feat = this.addSeedInstance(
      featOwner,
      "feat-auth",
      DEFAULT_PROFILE_ID,
      now - 600,
      now - 40,
    );
    const dashboard = this.addSeedTab(
      feat,
      "http://localhost:5173/",
      "Dashboard · Vite",
      0,
      now - 600,
    );
    const pullRequest = this.addSeedTab(
      feat,
      "https://github.com/zdearo/lynx-ide/pull/4",
      "Pull request #4 · lynx-ide",
      1,
      now - 590,
    );
    const apiTokens = this.addSeedTab(
      feat,
      "https://docs.example.com/api/tokens",
      "API tokens · Docs",
      2,
      now - 580,
    );
    feat.selectedTabId = dashboard.id;
    feat.agentTabId = apiTokens.id;
    const page1 = this.addSeedPage(
      feat,
      dashboard,
      "http://localhost:5173/",
      "Dashboard · Vite",
      { loading: false, holder: "agent" },
    );
    const page2 = this.addSeedPage(
      feat,
      pullRequest,
      "https://github.com/zdearo/lynx-ide/pull/4",
      "Pull request #4 · lynx-ide",
      { loading: true, holder: "agent" },
    );
    const page3 = this.addSeedPage(
      feat,
      apiTokens,
      "https://docs.example.com/api/tokens",
      "API tokens · Docs",
      { loading: false, holder: "agent", agent: "claude" },
    );
    this.agentPages.set(ownerKey(featOwner), page3.id);
    this.shownPage = page1.id;
    this.thumbnails.set(page1.id, thumbnail);
    this.thumbnails.set(page2.id, thumbnail);
    this.thumbnails.set(page3.id, thumbnail);

    const mainOwner: PageOwner = {
      kind: "workspace",
      worktreePath: MOCK_MAIN_WORKTREE,
    };
    const main = this.addSeedInstance(
      mainOwner,
      "lynx-ide",
      DEFAULT_PROFILE_ID,
      now - 420,
      now - 120,
    );
    const previewTab = this.addSeedTab(
      main,
      "http://localhost:3000/",
      "Lynx preview",
      0,
      now - 420,
    );
    main.selectedTabId = previewTab.id;
    const previewPage = this.addSeedPage(
      main,
      previewTab,
      "http://localhost:3000/",
      "Lynx preview",
      { loading: false, holder: "agent" },
    );
    this.thumbnails.set(previewPage.id, thumbnail);

    const botOwner: PageOwner = { kind: "bot", id: MOCK_BOT_ID };
    const bot = this.addSeedInstance(
      botOwner,
      "Lead",
      DEFAULT_PROFILE_ID,
      now - 300,
      now - 250,
    );
    const botTab = this.addSeedTab(
      bot,
      "https://github.com/zdearo/lynx-ide",
      "lynx-ide · GitHub",
      0,
      now - 300,
    );
    bot.selectedTabId = botTab.id;

    const personalOwner: PageOwner = { kind: "personal" };
    const personal = this.addSeedInstance(
      personalOwner,
      "News",
      DEFAULT_PROFILE_ID,
      now - 200,
      now - 180,
    );
    const personalTab = this.addSeedTab(
      personal,
      "https://news.ycombinator.com/",
      "Hacker News",
      0,
      now - 200,
    );
    personal.selectedTabId = personalTab.id;
  }

  private addSeedInstance(
    owner: PageOwner,
    title: string,
    profileId: string,
    createdAt: number,
    updatedAt: number,
  ): InstanceRow {
    const id = crypto.randomUUID();
    const instance: InstanceRow = {
      id,
      owner: clone(owner),
      title,
      profileId,
      selectedTabId: null,
      agentTabId: null,
      createdAt,
      updatedAt,
    };
    this.instances.set(id, instance);
    this.instanceOrder.push(id);
    this.tabOrder.set(id, []);
    return instance;
  }

  private addSeedTab(
    instance: InstanceRow,
    url: string,
    title: string,
    position: number,
    at: number,
  ): TabRow {
    const tab: TabRow = {
      id: crypto.randomUUID(),
      instanceId: instance.id,
      position,
      title,
      url,
      createdAt: at,
      updatedAt: at,
    };
    this.tabs.set(tab.id, tab);
    this.tabOrder.get(instance.id)?.push(tab.id);
    return tab;
  }

  private addSeedPage(
    instance: InstanceRow,
    tab: TabRow,
    url: string,
    title: string,
    options: {
      loading: boolean;
      holder: Holder;
      agent?: string | null;
    },
  ): LivePage {
    const page: LivePage = {
      id: this.nextPageId++,
      owner: clone(instance.owner),
      tabId: tab.id,
      url,
      title,
      loading: options.loading,
      canGoBack: false,
      canGoForward: false,
      error: null,
      detached: false,
      agent: options.agent ?? null,
      holder: options.holder,
      touched: false,
      zoomPercent: 100,
      muted: false,
      recording: null,
      history: [{ url, title }],
      historyIndex: 0,
    };
    this.pages.set(page.id, page);
    this.tabPages.set(tab.id, page.id);
    this.pageTabs.set(page.id, tab.id);
    this.tabOrder.get(instance.id)?.sort((left, right) => {
      const leftTab = this.tabs.get(left);
      const rightTab = this.tabs.get(right);
      return (leftTab?.position ?? 0) - (rightTab?.position ?? 0);
    });
    return page;
  }

  private syncPublished(): void {
    this.publishedInstancesJson = JSON.stringify(this.instanceInfos());
    this.publishedPagesJson = JSON.stringify(this.pageInfos());
    this.publishedStates.clear();
    for (const key of this.describedKeys()) {
      this.publishedStates.set(String(key), JSON.stringify(this.describe(key)));
    }
    this.publishedTabStates.clear();
    for (const tabId of this.allTabIds()) {
      const state = this.tabStateOf(tabId);
      if (state) {
        this.publishedTabStates.set(tabId, JSON.stringify(state));
      }
    }
  }

  private publish(): void {
    if (this.quiet) return;
    this.emitStateChanges(false);
    const pages = this.pageInfos();
    const pagesJson = JSON.stringify(pages);
    if (pagesJson !== this.publishedPagesJson) {
      this.publishedPagesJson = pagesJson;
      this.emit("browser-pages-changed", { pages: clone(pages) });
    }
    const instances = this.instanceInfos();
    const instancesJson = JSON.stringify(instances);
    const instancesChanged = instancesJson !== this.publishedInstancesJson;
    if (instancesChanged) this.publishedInstancesJson = instancesJson;
    const states: BrowserTabState[] = [];
    for (const tabId of this.allTabIds()) {
      const state = this.tabStateOf(tabId);
      if (state) states.push(state);
    }
    const current = new Set(states.map((state) => state.tabId));
    const changed: BrowserTabState[] = [];
    for (const state of states) {
      const json = JSON.stringify(state);
      if (this.publishedTabStates.get(state.tabId) !== json) {
        this.publishedTabStates.set(state.tabId, json);
        changed.push(state);
      }
    }
    for (const tabId of [...this.publishedTabStates.keys()]) {
      if (!current.has(tabId)) this.publishedTabStates.delete(tabId);
    }
    if (instancesChanged) {
      this.emit("browser-registry-changed", { instances: clone(instances) });
    }
    for (const state of changed) {
      this.emit("browser-tab-state-changed", { state: clone(state) });
    }
  }

  private emitStateChanges(force: boolean): void {
    for (const key of this.describedKeys()) {
      const state = this.describe(key);
      const json = JSON.stringify(state);
      const id = String(key);
      if (force || this.publishedStates.get(id) !== json) {
        this.publishedStates.set(id, json);
        this.emit("browser-state-changed", { state: clone(state) });
      }
    }
  }

  private describedKeys(): Array<number | null> {
    const keys: Array<number | null> = [this.shownPage];
    for (const page of this.pages.values()) {
      if (page.detached && !keys.includes(page.id)) keys.push(page.id);
    }
    return keys;
  }

  private describe(pageId: number | null): BrowserState {
    const page = pageId === null ? undefined : this.pages.get(pageId);
    return {
      status: this.engineStatus,
      url: page?.url ?? "",
      title: page?.title ?? "",
      loading: page?.loading ?? false,
      canGoBack: page?.canGoBack ?? false,
      canGoForward: page?.canGoForward ?? false,
      error: this.engineError ?? page?.error ?? null,
      detached: page?.detached ?? false,
      page: pageId,
    };
  }

  private pageInfo(page: LivePage): BrowserPageInfo {
    const personal = page.owner.kind === "personal";
    return {
      id: page.id,
      owner: clone(page.owner),
      url: page.url,
      title: page.title,
      loading: page.loading,
      agent: page.agent,
      detached: page.detached,
      agentPage:
        !personal && this.agentPages.get(ownerKey(page.owner)) === page.id,
      holder: page.holder,
    };
  }

  private pageInfos(): BrowserPageInfo[] {
    return [...this.pages.keys()]
      .sort((left, right) => left - right)
      .map((id) => this.pageInfo(this.pages.get(id) as LivePage));
  }

  private pageState(pageId: number): BrowserState {
    if (!this.pages.has(pageId)) {
      fail("browser", `page not found: ${pageId}`);
    }
    return clone(this.describe(pageId));
  }

  private state(): BrowserState {
    return clone(this.describe(this.shownPage));
  }

  private pagesList(): BrowserPageInfo[] {
    return clone(this.pageInfos());
  }

  private thumbnailsList(): BrowserThumbnail[] {
    return [...this.thumbnails.entries()]
      .sort(([left], [right]) => left - right)
      .map(([page, png]) => ({ page, png }));
  }

  private livePageOfTab(tabId: string): LivePage | undefined {
    const pageId = this.tabPages.get(tabId);
    return pageId === undefined ? undefined : this.pages.get(pageId);
  }

  private tabInfoOf(tab: TabRow): BrowserTabInfo {
    const instance = this.findInstance(tab.instanceId);
    const page = this.livePageOfTab(tab.id);
    const personal = instance.owner.kind === "personal";
    return {
      id: tab.id,
      instanceId: tab.instanceId,
      position: tab.position,
      title: tab.title,
      url: tab.url,
      page: page?.id ?? null,
      selected: instance.selectedTabId === tab.id,
      agentPage:
        !personal &&
        page !== undefined &&
        this.agentPages.get(ownerKey(instance.owner)) === page.id,
      createdAt: tab.createdAt,
      updatedAt: tab.updatedAt,
    };
  }

  private instanceInfoOf(instance: InstanceRow): BrowserInstanceInfo {
    const tabs = (this.tabOrder.get(instance.id) ?? [])
      .map((tabId) => this.tabs.get(tabId))
      .filter((tab): tab is TabRow => tab !== undefined)
      .map((tab) => this.tabInfoOf(tab));
    return {
      id: instance.id,
      owner: clone(instance.owner),
      title: instance.title,
      profileId: instance.profileId,
      selectedTabId: instance.selectedTabId,
      agentTabId:
        instance.owner.kind === "personal" ? null : instance.agentTabId,
      tabs,
      createdAt: instance.createdAt,
      updatedAt: instance.updatedAt,
    };
  }

  private instanceInfos(): BrowserInstanceInfo[] {
    return this.instanceOrder
      .map((id) => this.instances.get(id))
      .filter((instance): instance is InstanceRow => instance !== undefined)
      .map((instance) => this.instanceInfoOf(instance));
  }

  private allTabIds(): string[] {
    const ids: string[] = [];
    for (const instanceId of this.instanceOrder) {
      ids.push(...(this.tabOrder.get(instanceId) ?? []));
    }
    return ids;
  }

  private tabStateOf(tabId: string): BrowserTabState | null {
    const tab = this.tabs.get(tabId);
    if (!tab) return null;
    const instance = this.instances.get(tab.instanceId);
    if (!instance) return null;
    const page = this.livePageOfTab(tab.id);
    const personal = instance.owner.kind === "personal";
    if (page) {
      return {
        tabId: tab.id,
        instanceId: tab.instanceId,
        owner: clone(instance.owner),
        page: page.id,
        url: page.url === "" ? tab.url : page.url,
        title: page.title === "" ? tab.title : page.title,
        loading: page.loading,
        canGoBack: page.canGoBack,
        canGoForward: page.canGoForward,
        error: page.error,
        detached: page.detached,
        agent: page.agent,
        holder: page.holder,
        agentPage:
          !personal &&
          this.agentPages.get(ownerKey(instance.owner)) === page.id,
        open: true,
        zoomPercent: page.zoomPercent,
        muted: page.muted,
      };
    }
    return {
      tabId: tab.id,
      instanceId: tab.instanceId,
      owner: clone(instance.owner),
      page: null,
      url: tab.url,
      title: tab.title,
      loading: false,
      canGoBack: false,
      canGoForward: false,
      error: null,
      detached: false,
      agent: null,
      holder: null,
      agentPage: false,
      open: false,
      zoomPercent: 100,
      muted: false,
    };
  }

  private findInstance(instanceId: string): InstanceRow {
    const instance = this.instances.get(instanceId);
    if (!instance) {
      fail("browser", `the browser instance ${instanceId} was not found`);
    }
    return instance;
  }

  private findTab(tabId: string): TabRow {
    const tab = this.tabs.get(tabId);
    if (!tab) {
      fail("browser", `the browser tab ${tabId} was not found`);
    }
    return tab;
  }

  private requireLivePage(pageId: number): LivePage {
    const page = this.pages.get(pageId);
    if (!page) fail("browser", "the browser is not running");
    return page;
  }

  private requireLegacyPage(pageId: number): LivePage {
    const page = this.pages.get(pageId);
    if (!page) fail("browser", `page not found: ${pageId}`);
    return page;
  }

  private renumber(instanceId: string): void {
    const order = this.tabOrder.get(instanceId);
    if (!order) return;
    for (let position = 0; position < order.length; position += 1) {
      const tab = this.tabs.get(order[position]);
      if (tab) tab.position = position;
    }
  }

  private repairSelection(instanceId: string): void {
    const instance = this.instances.get(instanceId);
    if (!instance) return;
    const order = this.tabOrder.get(instanceId) ?? [];
    if (
      instance.selectedTabId !== null &&
      this.tabs.get(instance.selectedTabId)?.instanceId === instanceId
    ) {
      return;
    }
    instance.selectedTabId = order[0] ?? null;
  }

  private insertTabRow(
    instance: InstanceRow,
    url: string,
    title: string,
    position: number | null,
    now: number,
  ): TabRow {
    const tab: TabRow = {
      id: crypto.randomUUID(),
      instanceId: instance.id,
      position: 0,
      title,
      url,
      createdAt: now,
      updatedAt: now,
    };
    this.tabs.set(tab.id, tab);
    const order = this.tabOrder.get(instance.id) ?? [];
    const index =
      position === null
        ? order.length
        : Math.max(0, Math.min(order.length, Math.trunc(position)));
    order.splice(index, 0, tab.id);
    this.tabOrder.set(instance.id, order);
    this.renumber(instance.id);
    instance.updatedAt = now;
    if (instance.selectedTabId === null) instance.selectedTabId = tab.id;
    return this.tabs.get(tab.id) as TabRow;
  }

  private selectTabRow(
    instanceId: string,
    tabId: string | null,
    now: number,
  ): TabRow {
    const instance = this.findInstance(instanceId);
    let chosen: string | null;
    if (tabId !== null) {
      const tab = this.tabs.get(tabId);
      if (!tab) fail("browser", `the browser tab ${tabId} was not found`);
      if (tab.instanceId !== instanceId) {
        fail("browser", "that browser tab is not in this instance");
      }
      chosen = tab.id;
    } else {
      const order = this.tabOrder.get(instanceId) ?? [];
      chosen =
        instance.selectedTabId !== null &&
        order.includes(instance.selectedTabId)
          ? instance.selectedTabId
          : (order[0] ?? null);
      if (chosen === null) {
        fail("browser", `the browser instance ${instanceId} was not found`);
      }
    }
    instance.selectedTabId = chosen;
    instance.updatedAt = now;
    return this.tabs.get(chosen) as TabRow;
  }

  private assignAgentTabRow(
    owner: PageOwner,
    tabId: string,
    now: number,
  ): void {
    if (owner.kind === "personal") {
      fail(
        "browser",
        "personal browser pages are private and cannot be assigned to an agent",
      );
    }
    const tab = this.findTab(tabId);
    const instance = this.findInstance(tab.instanceId);
    if (!sameOwner(instance.owner, owner)) {
      fail(
        "browser",
        "browser tabs can only move between instances of the same owner",
      );
    }
    for (const other of this.instances.values()) {
      if (
        other.id !== instance.id &&
        sameOwner(other.owner, owner) &&
        other.agentTabId !== null
      ) {
        other.agentTabId = null;
        other.updatedAt = now;
      }
    }
    instance.agentTabId = tabId;
    instance.updatedAt = now;
  }

  private createLivePage(
    instance: InstanceRow,
    tab: TabRow,
    url: string,
    title: string,
    options: {
      loading?: boolean;
      error?: string | null;
      detached?: boolean;
      agent?: string | null;
      holder?: Holder;
      touched?: boolean;
      recording?: RecordingState | null;
      history?: HistoryEntry[];
      historyIndex?: number;
    } = {},
  ): LivePage {
    const history = options.history ?? [{ url, title }];
    const historyIndex = Math.max(
      0,
      Math.min(history.length - 1, options.historyIndex ?? 0),
    );
    const page: LivePage = {
      id: this.nextPageId++,
      owner: clone(instance.owner),
      tabId: tab.id,
      url,
      title,
      loading: options.loading ?? false,
      canGoBack: false,
      canGoForward: false,
      error: options.error ?? null,
      detached: options.detached ?? false,
      agent: options.agent ?? null,
      holder:
        options.holder ??
        (instance.owner.kind === "personal" ? "person" : "agent"),
      touched: options.touched ?? false,
      zoomPercent: 100,
      muted: false,
      recording: options.recording ?? null,
      history,
      historyIndex,
    };
    refreshHistoryFlags(page);
    this.pages.set(page.id, page);
    this.tabPages.set(tab.id, page.id);
    this.pageTabs.set(page.id, tab.id);
    if (this.options.thumbnailPng !== "") {
      this.thumbnails.set(page.id, this.options.thumbnailPng);
      if (!this.quiet) {
        this.emit("browser-thumbnail-changed", {
          page: page.id,
          png: this.options.thumbnailPng,
        });
      }
    }
    return page;
  }

  private dropLivePage(pageId: number): void {
    const page = this.pages.get(pageId);
    if (!page) return;
    if (page.tabId !== null) this.tabPages.delete(page.tabId);
    this.pageTabs.delete(pageId);
    this.pages.delete(pageId);
    this.thumbnails.delete(pageId);
    this.surfaces.delete(pageId);
    for (const [key, mapped] of [...this.agentPages.entries()]) {
      if (mapped === pageId) this.agentPages.delete(key);
    }
    if (this.shownPage === pageId) this.shownPage = null;
  }

  private dropTabRow(tabId: string, now: number): TabRow | null {
    const tab = this.tabs.get(tabId);
    if (!tab) return null;
    this.tabs.delete(tabId);
    const instance = this.instances.get(tab.instanceId);
    if (instance) {
      const order = this.tabOrder.get(instance.id) ?? [];
      const index = order.indexOf(tabId);
      if (index !== -1) order.splice(index, 1);
      this.renumber(instance.id);
      if (instance.selectedTabId === tabId) {
        instance.selectedTabId = order[0] ?? null;
      }
      if (instance.agentTabId === tabId) instance.agentTabId = null;
      instance.updatedAt = now;
    }
    return tab;
  }

  private syncPageToTab(page: LivePage, now: number): void {
    if (page.tabId === null) return;
    const tab = this.tabs.get(page.tabId);
    if (!tab) return;
    let changed = false;
    if (tab.url !== page.url) {
      tab.url = page.url;
      changed = true;
    }
    const title = displayTitle(page.title);
    if (title !== "" && tab.title !== title) {
      tab.title = title;
      changed = true;
    }
    if (changed) {
      tab.updatedAt = now;
      const instance = this.instances.get(tab.instanceId);
      if (instance) instance.updatedAt = now;
    }
  }

  private publishSurfaceFrame(page: LivePage): void {
    const surface = this.surfaces.get(page.id);
    if (surface && surface.visible) {
      surface.pending = syntheticFrame(page, surface);
      surface.lastUsed = Date.now();
    }
  }

  private applyNavigation(
    page: LivePage,
    url: string,
    options: { title?: string; touched?: boolean; push?: boolean } = {},
  ): void {
    const now = this.now();
    const title = displayTitle(
      options.title ?? (url === "about:blank" ? "" : url),
    );
    const push = options.push !== false;
    if (push && page.url !== url) {
      page.history = page.history.slice(0, page.historyIndex + 1);
      page.history.push({ url, title });
      page.historyIndex = page.history.length - 1;
    } else if (page.historyIndex >= 0 && page.history[page.historyIndex]) {
      page.history[page.historyIndex] = {
        url,
        title: title === "" ? page.history[page.historyIndex].title : title,
      };
    }
    page.url = url;
    page.title = title;
    page.loading = false;
    page.error = null;
    if (options.touched !== false) page.touched = true;
    refreshHistoryFlags(page);
    this.syncPageToTab(page, now);
    this.publishSurfaceFrame(page);
  }

  private showPageInternal(page: LivePage): void {
    const now = this.now();
    this.shownPage = page.id;
    if (page.tabId !== null) {
      const tab = this.tabs.get(page.tabId);
      if (tab) {
        const instance = this.instances.get(tab.instanceId);
        if (instance && instance.selectedTabId !== tab.id) {
          instance.selectedTabId = tab.id;
          instance.updatedAt = now;
        }
      }
    }
  }

  private hydrateTab(tabId: string): LivePage {
    const existing = this.livePageOfTab(tabId);
    if (existing) return existing;
    this.findTab(tabId);
    this.ensureEngine();
    const tab = this.findTab(tabId);
    const instance = this.findInstance(tab.instanceId);
    const title =
      tab.title === DEFAULT_TAB_TITLE &&
      tab.url !== "" &&
      tab.url !== "about:blank"
        ? tab.url
        : tab.title;
    const page = this.createLivePage(instance, tab, tab.url, title);
    if (title !== tab.title) {
      tab.title = displayTitle(title);
      tab.updatedAt = this.now();
    }
    return page;
  }

  private prepareRegistryTab(
    owner: PageOwner,
    agent: boolean,
    url: string,
  ): TabRow {
    const now = this.now();
    let instance =
      [...this.instances.values()]
        .filter((entry) => sameOwner(entry.owner, owner))
        .sort(
          (left, right) =>
            right.updatedAt - left.updatedAt ||
            right.createdAt - left.createdAt ||
            right.id.localeCompare(left.id),
        )[0] ?? null;
    if (instance === null) {
      const id = crypto.randomUUID();
      instance = {
        id,
        owner: clone(owner),
        title: defaultInstanceTitle(owner),
        profileId: DEFAULT_PROFILE_ID,
        selectedTabId: null,
        agentTabId: null,
        createdAt: now,
        updatedAt: now,
      };
      this.instances.set(id, instance);
      this.instanceOrder.push(id);
      this.tabOrder.set(id, []);
    }
    const tab = this.insertTabRow(instance, url, DEFAULT_TAB_TITLE, null, now);
    if (agent) this.assignAgentTabRow(owner, tab.id, now);
    return this.tabs.get(tab.id) as TabRow;
  }

  // Legacy single-page commands

  private open(url: string | null): BrowserState {
    const address = url === null ? null : normalizeAddress(url);
    this.ensureEngine();
    if (address !== null && this.shownPage !== null) {
      const page = this.pages.get(this.shownPage);
      if (page) this.applyNavigation(page, address);
    }
    this.publish();
    return this.state();
  }

  private navigate(raw: string): void {
    const address = normalizeAddress(raw);
    if (this.shownPage === null) {
      fail("browser", "the browser is not running");
    }
    const page = this.requireLivePage(this.shownPage);
    this.applyNavigation(page, address);
    this.publish();
  }

  private commandShown(
    command: "back" | "forward" | "reload" | "stop",
    ignoreCache = false,
  ): void {
    if (this.shownPage === null) return;
    const page = this.pages.get(this.shownPage);
    if (!page) return;
    this.applyCommand(page, command, ignoreCache);
    this.publish();
  }

  private applyCommand(
    page: LivePage,
    command: "back" | "forward" | "reload" | "stop",
    ignoreCache = false,
  ): void {
    const now = this.now();
    page.touched = true;
    if (command === "back") {
      if (page.historyIndex > 0) {
        page.historyIndex -= 1;
        const entry = page.history[page.historyIndex];
        page.url = entry.url;
        page.title = entry.title;
        page.loading = false;
        page.error = null;
      }
    } else if (command === "forward") {
      if (page.historyIndex < page.history.length - 1) {
        page.historyIndex += 1;
        const entry = page.history[page.historyIndex];
        page.url = entry.url;
        page.title = entry.title;
        page.loading = false;
        page.error = null;
      }
    } else if (command === "reload") {
      void ignoreCache;
      page.loading = false;
      page.error = null;
    } else {
      page.loading = false;
    }
    refreshHistoryFlags(page);
    this.syncPageToTab(page, now);
    this.publishSurfaceFrame(page);
  }

  private newPage(worktreePath: string, url: string | null): BrowserPageInfo {
    const owner = validateOwner({ kind: "workspace", worktreePath });
    const address = url === null ? null : normalizeAddress(url);
    this.ensureEngine();
    const tab = this.prepareRegistryTab(owner, false, address ?? "about:blank");
    const instance = this.findInstance(tab.instanceId);
    const page = this.createLivePage(instance, tab, "about:blank", "", {
      history: [{ url: "about:blank", title: "" }],
    });
    this.showPageInternal(page);
    if (address !== null) {
      this.applyNavigation(page, address, { touched: false });
    }
    this.publish();
    return clone(this.pageInfo(page));
  }

  private newBackgroundPage(
    ownerInput: PageOwner,
    url: string,
    title: string,
  ): BrowserPageInfo {
    const owner = validateOwner(ownerInput);
    const address = normalizeAddress(url);
    this.ensureEngine();
    const tab = this.prepareRegistryTab(owner, false, address);
    const instance = this.findInstance(tab.instanceId);
    const page = this.createLivePage(
      instance,
      tab,
      address,
      displayTitle(title),
    );
    this.publish();
    return clone(this.pageInfo(page));
  }

  private showPage(pageId: number): BrowserState {
    const page = this.requireLegacyPage(pageId);
    this.showPageInternal(page);
    this.publish();
    return this.state();
  }

  private closePage(pageId: number): void {
    const page = this.pages.get(pageId);
    if (!page) return;
    const tabId = page.tabId;
    this.dropLivePage(pageId);
    if (tabId !== null) this.dropTabRow(tabId, this.now());
    this.publish();
  }

  private detachPage(pageId: number): void {
    const page = this.requireLegacyPage(pageId);
    page.detached = true;
    this.showPageInternal(page);
    this.publish();
  }

  private attachPage(pageId: number): void {
    const page = this.requireLegacyPage(pageId);
    page.detached = false;
    this.showPageInternal(page);
    this.publish();
  }

  private assignAgentPage(pageId: number): void {
    const page = this.requireLegacyPage(pageId);
    if (page.owner.kind === "personal") {
      fail(
        "browser",
        "personal browser pages are private and cannot be assigned to an agent",
      );
    }
    const key = ownerKey(page.owner);
    const currentId = this.agentPages.get(key);
    const current =
      currentId === undefined ? undefined : this.pages.get(currentId);
    if (current?.holder === "person") {
      fail(
        "browser",
        "the person is using the agent's tab; they must give it back first",
      );
    }
    const now = this.now();
    if (page.tabId !== null) {
      this.assignAgentTabRow(page.owner, page.tabId, now);
    }
    this.agentPages.set(key, page.id);
    this.publish();
  }

  private takeControl(pageId: number): void {
    const page = this.requireLegacyPage(pageId);
    if (this.agentPages.get(ownerKey(page.owner)) !== page.id) {
      fail("browser", "only the tab an agent uses can be taken over");
    }
    if (page.holder === "agent") {
      page.holder = "person";
      page.agent = null;
      page.touched = true;
      this.showPageInternal(page);
      this.emit("browser-control-changed", { page: page.id, holder: "person" });
      this.emit("browser-agent-released", {});
      this.publish();
    }
  }

  private handBack(pageId: number): void {
    const page = this.requireLegacyPage(pageId);
    if (page.holder === "person") {
      page.holder = "agent";
      this.emit("browser-control-changed", { page: page.id, holder: "agent" });
      this.publish();
    }
  }

  private recordingState(pageId: number): unknown {
    const page = this.requireLegacyPage(pageId);
    return {
      status: page.recording?.status ?? "idle",
      markdown:
        page.recording?.status === "draft" ? page.recording.markdown : null,
      agentReadsPage: !page.touched,
      bot: null,
    };
  }

  private startRecording(pageId: number): void {
    const page = this.requireLegacyPage(pageId);
    if (page.holder !== "person") {
      fail(
        "browser",
        "the person must hold the tab to record what they do on it",
      );
    }
    page.recording = { status: "recording", markdown: "" };
  }

  private stopRecording(pageId: number): void {
    const page = this.pages.get(pageId);
    if (page?.recording?.status === "recording") {
      page.recording = {
        status: "draft",
        markdown:
          '# Browser steps\n\nTyped, pasted and shown text, and pictures, were not kept.\n\n1. Open localhost\n\n2. Click the link "Dashboard"\n',
      };
    }
  }

  private discardRecording(pageId: number): void {
    const page = this.pages.get(pageId);
    if (page) page.recording = null;
  }

  private sharePage(pageId: number): void {
    const page = this.pages.get(pageId);
    if (page) page.touched = false;
  }

  private saveRecordingSkill(args: Args): unknown {
    const page = this.pages.get(Number(args.page));
    if (page?.recording?.status !== "draft") {
      fail("invalidBot", "there is no stopped recording to save");
    }
    if (args.bot === null || args.bot === undefined) {
      fail("invalidBot", "choose the bot that keeps this skill");
    }
    return [{ name: String(args.name), description: String(args.description) }];
  }

  // Registry commands

  private registrySnapshot(): BrowserRegistrySnapshot {
    const tabs: BrowserTabState[] = [];
    for (const tabId of this.allTabIds()) {
      const state = this.tabStateOf(tabId);
      if (state) tabs.push(state);
    }
    return clone({ instances: this.instanceInfos(), tabs });
  }

  private instanceList(): BrowserInstanceInfo[] {
    return clone(this.instanceInfos());
  }

  private instanceGet(instanceId: string): BrowserInstanceInfo {
    return clone(this.instanceInfoOf(this.findInstance(instanceId)));
  }

  private instanceCreate(
    ownerInput: PageOwner,
    title: string | null,
    profileId: string | null,
    url: string | null,
  ): BrowserInstanceInfo {
    const owner = validateOwner(ownerInput);
    const normalizedTitle =
      title === null ? defaultInstanceTitle(owner) : normalizeTitle(title);
    const profile = normalizeProfileId(profileId);
    const address = url === null ? null : normalizeAddress(url);
    const now = this.now();
    const id = crypto.randomUUID();
    const instance: InstanceRow = {
      id,
      owner: clone(owner),
      title: normalizedTitle,
      profileId: profile,
      selectedTabId: null,
      agentTabId: null,
      createdAt: now,
      updatedAt: now,
    };
    this.instances.set(id, instance);
    this.instanceOrder.push(id);
    this.tabOrder.set(id, []);
    this.insertTabRow(instance, address ?? "", DEFAULT_TAB_TITLE, null, now);
    this.publish();
    return clone(this.instanceInfoOf(instance));
  }

  private instanceRename(
    instanceId: string,
    title: string,
  ): BrowserInstanceInfo {
    const normalized = normalizeTitle(title);
    const instance = this.findInstance(instanceId);
    instance.title = normalized;
    instance.updatedAt = this.now();
    this.publish();
    return clone(this.instanceInfoOf(instance));
  }

  private instanceDelete(instanceId: string): void {
    this.findInstance(instanceId);
    const now = this.now();
    const tabIds = [...(this.tabOrder.get(instanceId) ?? [])];
    for (const tabId of tabIds) {
      const pageId = this.tabPages.get(tabId);
      if (pageId !== undefined) this.dropLivePage(pageId);
      this.dropTabRow(tabId, now);
    }
    this.tabOrder.delete(instanceId);
    this.instances.delete(instanceId);
    this.instanceOrder = this.instanceOrder.filter((id) => id !== instanceId);
    this.publish();
  }

  private instanceDuplicate(instanceId: string): BrowserInstanceInfo {
    const source = this.findInstance(instanceId);
    const now = this.now();
    const id = crypto.randomUUID();
    const duplicate: InstanceRow = {
      id,
      owner: clone(source.owner),
      title: source.title,
      profileId: source.profileId,
      selectedTabId: null,
      agentTabId: null,
      createdAt: now,
      updatedAt: now,
    };
    this.instances.set(id, duplicate);
    this.instanceOrder.push(id);
    this.tabOrder.set(id, []);
    const sourceOrder = this.tabOrder.get(instanceId) ?? [];
    let newSelected: string | null = null;
    for (const sourceTabId of sourceOrder) {
      const sourceTab = this.tabs.get(sourceTabId);
      if (!sourceTab) continue;
      const tabId = crypto.randomUUID();
      const copied: TabRow = {
        id: tabId,
        instanceId: id,
        position: 0,
        title: sourceTab.title,
        url: sourceTab.url,
        createdAt: now,
        updatedAt: now,
      };
      this.tabs.set(tabId, copied);
      this.tabOrder.get(id)?.push(tabId);
      if (source.selectedTabId === sourceTabId) newSelected = tabId;
    }
    this.renumber(id);
    if (newSelected !== null) duplicate.selectedTabId = newSelected;
    this.repairSelection(id);
    this.publish();
    return clone(this.instanceInfoOf(duplicate));
  }

  private instanceSelect(
    instanceId: string,
    tabId: string | null,
  ): BrowserTabState {
    this.findInstance(instanceId);
    const tab = this.selectTabRow(instanceId, tabId, this.now());
    this.publish();
    return this.openTab(tab.id, true);
  }

  private tabList(instanceId: string): BrowserTabInfo[] {
    this.findInstance(instanceId);
    return clone(
      (this.tabOrder.get(instanceId) ?? [])
        .map((tabId) => this.tabs.get(tabId))
        .filter((tab): tab is TabRow => tab !== undefined)
        .map((tab) => this.tabInfoOf(tab)),
    );
  }

  private tabGet(tabId: string): BrowserTabInfo {
    const tab = this.findTab(tabId);
    this.findInstance(tab.instanceId);
    return clone(this.tabInfoOf(tab));
  }

  private tabState(tabId: string): BrowserTabState {
    this.findTab(tabId);
    const state = this.tabStateOf(tabId);
    if (!state) fail("browser", `the browser tab ${tabId} was not found`);
    return clone(state);
  }

  private tabCreate(
    instanceId: string,
    url: string | null,
    activate: boolean,
  ): BrowserTabInfo {
    const instance = this.findInstance(instanceId);
    const address = url === null ? null : normalizeAddress(url);
    const now = this.now();
    const tab = this.insertTabRow(
      instance,
      address ?? "",
      DEFAULT_TAB_TITLE,
      null,
      now,
    );
    this.selectTabRow(instanceId, tab.id, now);
    this.publish();
    if (activate) {
      this.hydrateTab(tab.id);
      this.selectTabRow(instanceId, tab.id, this.now());
      this.publish();
    }
    return this.tabGet(tab.id);
  }

  private openTab(tabId: string, show: boolean): BrowserTabState {
    const tab = this.findTab(tabId);
    const page = this.hydrateTab(tabId);
    if (show) {
      this.showPageInternal(page);
    } else {
      this.selectTabRow(tab.instanceId, tabId, this.now());
    }
    this.publish();
    return this.tabState(tabId);
  }

  private tabSelect(tabId: string): BrowserTabState {
    const tab = this.findTab(tabId);
    return this.instanceSelect(tab.instanceId, tabId);
  }

  private tabRename(tabId: string, title: string): BrowserTabInfo {
    const normalized = normalizeTitle(title);
    const tab = this.findTab(tabId);
    tab.title = normalized;
    tab.updatedAt = this.now();
    const instance = this.instances.get(tab.instanceId);
    if (instance) instance.updatedAt = tab.updatedAt;
    this.publish();
    return clone(this.tabInfoOf(tab));
  }

  private tabDelete(tabId: string): void {
    this.findTab(tabId);
    const pageId = this.tabPages.get(tabId);
    const now = this.now();
    this.dropTabRow(tabId, now);
    if (pageId !== undefined) this.dropLivePage(pageId);
    this.publish();
  }

  private tabMove(
    tabId: string,
    targetInstanceId: string,
    position: number | null,
  ): BrowserInstanceInfo {
    const tab = this.findTab(tabId);
    const source = this.findInstance(tab.instanceId);
    const target = this.findInstance(targetInstanceId);
    if (!sameOwner(source.owner, target.owner)) {
      fail(
        "browser",
        "browser tabs can only move between instances of the same owner",
      );
    }
    if (source.profileId !== target.profileId) {
      fail(
        "browser",
        "browser tabs cannot move or split between different profiles",
      );
    }
    const now = this.now();
    const wasAgent = source.agentTabId === tabId;
    if (source.id === target.id) {
      const order = this.tabOrder.get(target.id) ?? [];
      order.splice(order.indexOf(tabId), 1);
      const index =
        position === null
          ? order.length
          : Math.max(0, Math.min(order.length, Math.trunc(position)));
      order.splice(index, 0, tabId);
      this.tabOrder.set(target.id, order);
      this.renumber(target.id);
      target.updatedAt = now;
      this.publish();
      return clone(this.instanceInfoOf(target));
    }
    const sourceOrder = this.tabOrder.get(source.id) ?? [];
    sourceOrder.splice(sourceOrder.indexOf(tabId), 1);
    this.renumber(source.id);
    if (source.selectedTabId === tabId) {
      source.selectedTabId = sourceOrder[0] ?? null;
    }
    if (source.agentTabId === tabId) source.agentTabId = null;
    source.updatedAt = now;
    tab.instanceId = target.id;
    tab.updatedAt = now;
    const targetOrder = this.tabOrder.get(target.id) ?? [];
    const index =
      position === null
        ? targetOrder.length
        : Math.max(0, Math.min(targetOrder.length, Math.trunc(position)));
    targetOrder.splice(index, 0, tabId);
    this.tabOrder.set(target.id, targetOrder);
    this.renumber(target.id);
    if (target.selectedTabId === null) target.selectedTabId = tabId;
    target.updatedAt = now;
    if (wasAgent && target.owner.kind !== "personal") {
      for (const other of this.instances.values()) {
        if (
          other.id !== target.id &&
          sameOwner(other.owner, target.owner) &&
          other.agentTabId !== null
        ) {
          other.agentTabId = null;
          other.updatedAt = now;
        }
      }
      target.agentTabId = tabId;
    }
    this.publish();
    return clone(this.instanceInfoOf(target));
  }

  private tabSplit(
    tabId: string,
    title: string | null,
    profileId: string | null,
  ): BrowserInstanceInfo {
    const tab = this.findTab(tabId);
    const source = this.findInstance(tab.instanceId);
    const newTitle = title === null ? source.title : normalizeTitle(title);
    const profile =
      profileId === null ? source.profileId : normalizeProfileId(profileId);
    if (profile !== source.profileId) {
      fail(
        "browser",
        "browser tabs cannot move or split between different profiles",
      );
    }
    const now = this.now();
    const wasAgent =
      source.owner.kind !== "personal" && source.agentTabId === tabId;
    const newId = crypto.randomUUID();
    const created: InstanceRow = {
      id: newId,
      owner: clone(source.owner),
      title: newTitle,
      profileId: profile,
      selectedTabId: tabId,
      agentTabId: wasAgent ? tabId : null,
      createdAt: now,
      updatedAt: now,
    };
    this.instances.set(newId, created);
    this.instanceOrder.push(newId);
    const sourceOrder = this.tabOrder.get(source.id) ?? [];
    const index = sourceOrder.indexOf(tabId);
    if (index !== -1) sourceOrder.splice(index, 1);
    this.renumber(source.id);
    if (source.selectedTabId === tabId) {
      source.selectedTabId = sourceOrder[0] ?? null;
    }
    if (source.agentTabId === tabId) source.agentTabId = null;
    source.updatedAt = now;
    tab.instanceId = newId;
    tab.updatedAt = now;
    this.tabOrder.set(newId, [tabId]);
    this.renumber(newId);
    this.repairSelection(newId);
    if (wasAgent && source.owner.kind !== "personal") {
      for (const other of this.instances.values()) {
        if (
          other.id !== newId &&
          sameOwner(other.owner, source.owner) &&
          other.agentTabId !== null
        ) {
          other.agentTabId = null;
          other.updatedAt = now;
        }
      }
      created.agentTabId = tabId;
    }
    this.publish();
    return clone(this.instanceInfoOf(created));
  }

  private tabDuplicate(tabId: string): BrowserTabInfo {
    const source = this.findTab(tabId);
    const instance = this.findInstance(source.instanceId);
    const now = this.now();
    const id = crypto.randomUUID();
    const duplicate: TabRow = {
      id,
      instanceId: source.instanceId,
      position: 0,
      title: source.title,
      url: source.url,
      createdAt: now,
      updatedAt: now,
    };
    this.tabs.set(id, duplicate);
    const order = this.tabOrder.get(instance.id) ?? [];
    const sourceIndex = order.indexOf(tabId);
    order.splice(sourceIndex === -1 ? order.length : sourceIndex + 1, 0, id);
    this.tabOrder.set(instance.id, order);
    this.renumber(instance.id);
    instance.updatedAt = now;
    this.publish();
    return clone(this.tabInfoOf(this.tabs.get(id) as TabRow));
  }

  private pageNavigate(pageId: number, raw: string): void {
    const address = normalizeAddress(raw);
    const page = this.requireLivePage(pageId);
    this.applyNavigation(page, address);
    this.publish();
  }

  private pageBack(pageId: number): void {
    const page = this.requireLivePage(pageId);
    this.applyCommand(page, "back");
    this.publish();
  }

  private pageForward(pageId: number): void {
    const page = this.requireLivePage(pageId);
    this.applyCommand(page, "forward");
    this.publish();
  }

  private pageReload(pageId: number, ignoreCache: boolean): void {
    const page = this.requireLivePage(pageId);
    this.applyCommand(page, "reload", ignoreCache);
    this.publish();
  }

  private pageStop(pageId: number): void {
    const page = this.requireLivePage(pageId);
    this.applyCommand(page, "stop");
    this.publish();
  }

  private pageFind(pageId: number, text: string): void {
    const page = this.requireLivePage(pageId);
    const bytes = new TextEncoder().encode(text).length;
    if (bytes === 0 || bytes > 4096) {
      fail("browser", "a page search must contain 1 to 4096 bytes");
    }
    page.touched = true;
    this.publish();
  }

  private pageStopFind(pageId: number): void {
    const page = this.requireLivePage(pageId);
    page.touched = true;
    this.publish();
  }

  private pageSetZoom(pageId: number, percentInput: unknown): void {
    const page = this.requireLivePage(pageId);
    const percent = Number(percentInput);
    if (!Number.isFinite(percent) || percent < 25 || percent > 500) {
      fail("browser", "browser zoom must be between 25 and 500 percent");
    }
    page.touched = true;
    if (page.zoomPercent !== percent) {
      page.zoomPercent = percent;
      this.publishSurfaceFrame(page);
      this.publish();
    }
  }

  private pageSetMuted(pageId: number, muted: boolean): void {
    const page = this.requireLivePage(pageId);
    page.touched = true;
    if (page.muted !== muted) {
      page.muted = muted;
      this.publish();
    }
  }

  private closeEngine(): void {
    for (const pageId of [...this.pages.keys()]) {
      const page = this.pages.get(pageId);
      if (page) this.syncPageToTab(page, this.now());
      this.dropLivePage(pageId);
    }
    this.engineStatus = "stopped";
    this.engineError = null;
    this.publish();
  }

  // Surfaces

  private surfaceView(
    pageId: number,
    width: number,
    height: number,
    visible: boolean,
    fps: number,
  ): void {
    const page = this.pages.get(pageId);
    const rate = clampInt(fps, MIN_FPS, MAX_FPS);
    const viewWidth = clampInt(width, 1, MAX_SURFACE_WIDTH);
    const viewHeight = clampInt(height, 1, MAX_SURFACE_HEIGHT);
    if (!page) {
      this.surfaces.delete(pageId);
      fail("browser", "the browser is not running");
    }
    let surface = this.surfaces.get(pageId);
    if (!surface) {
      if (!visible) return;
      surface = {
        width: viewWidth,
        height: viewHeight,
        fps: rate,
        visible: true,
        sequence: 0,
        pending: null,
        committed: null,
        pointer: null,
        buttons: 0,
        focused: false,
        lastText: "",
        lastKey: "",
        lastEdit: "",
        lastUsed: Date.now(),
      };
      surface.pending = syntheticFrame(page, surface);
      this.surfaces.set(pageId, surface);
      return;
    }
    const resized =
      surface.width !== viewWidth || surface.height !== viewHeight;
    const visibilityChanged = surface.visible !== visible;
    if (resized) {
      surface.width = viewWidth;
      surface.height = viewHeight;
      surface.pending = null;
      surface.committed = null;
    }
    surface.fps = rate;
    surface.visible = visible;
    surface.lastUsed = Date.now();
    if (!visible) {
      surface.pending = null;
      surface.committed = null;
      surface.buttons = 0;
    } else if (visibilityChanged || resized) {
      surface.pending = syntheticFrame(page, surface);
      surface.committed = null;
      surface.pointer = null;
      surface.buttons = 0;
    }
  }

  private surfaceFrame(pageId: number, after: number): Uint8Array {
    const surface = this.surfaces.get(pageId);
    if (!surface || !surface.visible) return new Uint8Array(0);
    surface.lastUsed = Date.now();
    if (surface.pending) {
      const frame = surface.pending;
      surface.pending = null;
      surface.sequence =
        surface.sequence >= 0xffffffff ? 1 : surface.sequence + 1;
      surface.committed = frame;
      return encodeFrame(surface.sequence, frame);
    }
    if (
      surface.committed &&
      surface.sequence !== 0 &&
      after >>> 0 !== surface.sequence
    ) {
      return encodeFrame(surface.sequence, surface.committed);
    }
    return new Uint8Array(0);
  }

  private surfaceInput(pageId: number, input: SurfaceInput): void {
    const page = this.pages.get(pageId);
    if (!page) {
      this.surfaces.delete(pageId);
      fail("browser", "the browser is not running");
    }
    if (typeof input !== "object" || input === null) return;
    const surface = this.surfaces.get(pageId);
    const updatePointer = (x: unknown, y: unknown, leave = false) => {
      if (!surface) return;
      surface.pointer = { x: finite(x), y: finite(y), leave };
    };
    switch (input.kind) {
      case "mouseMove":
        updatePointer(input.x, input.y, Boolean(input.leave));
        break;
      case "mouseButton": {
        updatePointer(input.x, input.y);
        if (surface) {
          const bit = mouseButtonBit(input.button);
          if (input.pressed) surface.buttons |= bit;
          else surface.buttons &= ~bit;
        }
        break;
      }
      case "wheel":
        updatePointer(input.x, input.y);
        break;
      case "key":
        if (surface) {
          surface.lastKey = String(input.key ?? "").slice(0, 32);
        }
        page.touched = true;
        break;
      case "text": {
        const text = String(input.text ?? "");
        if (
          text === "" ||
          new TextEncoder().encode(text).length > MAX_TEXT_BYTES
        ) {
          return;
        }
        if (surface) surface.lastText = text.slice(0, 64);
        page.touched = true;
        break;
      }
      case "focus":
        if (surface) {
          surface.focused = Boolean(input.focused);
          if (!input.focused) surface.buttons = 0;
        }
        break;
      case "edit":
        if (surface) {
          surface.lastEdit = String(input.command ?? "").slice(0, 32);
        }
        page.touched = true;
        break;
      default:
        return;
    }
    this.publishSurfaceFrame(page);
  }
}

export function createMockBrowserRegistry(
  options: MockBrowserRegistryOptions,
): MockBrowserRegistry {
  return new MockBrowserRegistry(options);
}
