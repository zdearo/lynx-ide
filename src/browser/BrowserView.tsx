import { useEffect, useRef, useState } from "react";

import { commands } from "@/bindings";
import {
  ArrowLeftIcon,
  ArrowSquareOutIcon,
  BrowsersIcon,
  ArrowsClockwiseIcon,
  CornersInIcon,
  SparkleIcon,
} from "@phosphor-icons/react";
import { CaretRightIcon, XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";
import { EngineProgressBar } from "@/browser/EngineProgressBar";
import { BrowserTabPanel } from "@/browser/BrowserTabPanel";
import { useBrowserStore } from "@/browser/browser-store";
import { RecordingSection } from "@/browser/demonstration/RecordingSection";
import { isBrowserWindow } from "@/browser/browser-window";
import { copy } from "@/ui-copy";
import { remoteCopy } from "@/ui-copy/remote";
import { useSelectedWorktree } from "@/workspace/worktrees/use-selected-worktree";

// Menus, dialogs and lists are drawn by the web view, and the page is a native view above it:
// while one is open the page steps aside, or it would cover it.
const OVERLAYS =
  '[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]';

interface PreviewRecovery {
  reconnecting: boolean;
  detail?: string;
  reconnect: () => void;
}

/** The browser: a toolbar, and the area the engine's page is shown in by a native view. */
export function BrowserView({
  onReturn,
  previewOnly = false,
  previewRecovery,
}: {
  onReturn?: () => void;
  previewOnly?: boolean;
  previewRecovery?: PreviewRecovery;
}) {
  const [picker, setPicker] = useState(false);
  const state = useBrowserStore((s) => s.state);
  const starting = useBrowserStore((s) => s.starting);
  const failure = useBrowserStore((s) => s.failure);
  const slot = useRef<HTMLDivElement>(null);
  const running = state.status === "running";
  // A tab in its own window is drawn there, never here: this view says so instead.
  const detachedHere = !isBrowserWindow() && state.detached;
  const pageFailed =
    previewOnly && running && state.page !== null && Boolean(state.error);
  // The engine runs but no tab is shown: the page area offers to open one instead.
  // An offline preview keeps its CEF page. Only the native surface is hidden.
  const showing =
    running &&
    state.page !== null &&
    !detachedHere &&
    !previewRecovery &&
    !pageFailed;
  const page = state.page;
  // The recording belongs to an agent's tab: the person records what they do on the tab they hold.
  const agentTab = useBrowserStore(
    (s) =>
      s.pages.find((entry) => entry.id === s.state.page)?.agentPage === true,
  );
  const holding = useBrowserStore(
    (s) =>
      s.pages.find((entry) => entry.id === s.state.page)?.holder === "person",
  );

  // Where the page goes follows this box. Polling every frame is deliberate: a resized window or
  // a moved panel shifts the box without resizing it, and an observer would miss that.
  useEffect(() => {
    if (!showing || page === null) return;
    let frame = 0;
    let last = "";
    const tick = () => {
      const box = slot.current?.getBoundingClientRect();
      const covered = document.querySelector(OVERLAYS) !== null;
      // The native page is above the web view. Keep it to the left of any floating pane.
      const overlays = document.querySelectorAll(
        '[data-browser-overlay="true"]',
      );
      const right =
        box &&
        Array.from(overlays).reduce(
          (edge, overlay) =>
            Math.min(edge, overlay.getBoundingClientRect().left),
          box.right,
        );
      const width =
        box && right !== undefined ? Math.max(0, right - box.left) : 0;
      const key =
        box && !covered && width > 0
          ? `${box.left}|${box.top}|${width}|${box.height}`
          : "hidden";
      if (key !== last) {
        last = key;
        if (box && !covered && width > 0) {
          void commands.browserPlace(
            page,
            box.left,
            box.top,
            width,
            box.height,
          );
        } else {
          void commands.browserHide();
        }
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(frame);
      void commands.browserHide();
    };
  }, [showing, page]);

  return (
    <div className="absolute inset-0 flex flex-col bg-background">
      <Toolbar
        onReturn={onReturn}
        previewOnly={previewOnly}
        previewOffline={Boolean(previewRecovery)}
        picker={picker}
        togglePicker={() => setPicker((open) => !open)}
      />
      {!previewOnly && showing && agentTab && page !== null && (
        <RecordingSection page={page} holding={holding} />
      )}
      <div ref={slot} className="relative min-h-0 flex-1">
        {previewRecovery ? (
          <PreviewOffline recovery={previewRecovery} />
        ) : pageFailed ? (
          <Centered>
            <div role="alert">
              <h2 className="text-sm font-medium">
                {remoteCopy.previewPageError}
              </h2>
              <p className="mt-1 text-ui text-muted-foreground">
                {remoteCopy.previewPageErrorBody}
              </p>
            </div>
            <Button
              className="mt-3"
              size="sm"
              variant="outline"
              onClick={() => void commands.browserReload(false)}
            >
              {copy.browser.reload}
            </Button>
          </Centered>
        ) : (
          <>
            {!running && (
              <Notice starting={starting || state.status === "starting"} />
            )}
            {running && detachedHere && state.page !== null && (
              <DetachedNotice />
            )}
            {running && state.page === null && <NoTab />}
          </>
        )}
        {running && failure && !previewRecovery && !pageFailed && (
          <p
            role="alert"
            className="absolute inset-x-0 top-0 bg-destructive/10 px-3 py-1.5 text-ui text-destructive"
          >
            {failure.message}
          </p>
        )}
        {onReturn && !previewOnly && (
          <div className="pointer-events-none absolute inset-y-0 right-3 z-30 w-[min(17.5rem,calc(100%-1.5rem))] overflow-hidden pb-3">
            <div
              id="browser-tab-picker"
              data-browser-overlay={picker}
              inert={!picker}
              className={cn(
                "mt-2.5 flex max-h-[calc(100%-0.625rem)] flex-col overflow-hidden rounded-lg border border-hairline bg-card transition-[transform,visibility] duration-[225ms] ease-out motion-reduce:transition-none",
                picker
                  ? "pointer-events-auto visible translate-y-0"
                  : "invisible -translate-y-[calc(100%+0.625rem)]",
              )}
              onKeyDown={(event) => {
                if (event.key !== "Escape") return;
                setPicker(false);
                document.getElementById("browser-tab-picker-toggle")?.focus();
              }}
            >
              <BrowserTabPanel picker />
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

function PreviewOffline({ recovery }: { recovery: PreviewRecovery }) {
  return (
    <Centered>
      <div role="status">
        <h2 className="text-sm font-medium">
          {recovery.reconnecting
            ? remoteCopy.reconnectingPreview
            : remoteCopy.previewSshDown}
        </h2>
        <p className="mt-1 text-ui text-muted-foreground">
          {remoteCopy.previewSshDownBody}
        </p>
        {recovery.detail && !recovery.reconnecting && (
          <p className="mt-2 text-meta text-muted-foreground">
            {recovery.detail}
          </p>
        )}
      </div>
      <Button
        className="mt-3"
        variant="outline"
        size="sm"
        onClick={recovery.reconnect}
        disabled={recovery.reconnecting}
      >
        {remoteCopy.reconnectPreview}
      </Button>
    </Centered>
  );
}

function Toolbar({
  onReturn,
  previewOnly,
  previewOffline,
  picker,
  togglePicker,
}: {
  onReturn?: () => void;
  previewOnly: boolean;
  previewOffline: boolean;
  picker: boolean;
  togglePicker: () => void;
}) {
  const state = useBrowserStore((s) => s.state);
  const navigate = useBrowserStore((s) => s.navigate);
  const running = state.status === "running";
  const inOwnWindow = isBrowserWindow();
  const detachedHere = !inOwnWindow && state.detached;
  // Back, forward, reload and the address act on the shown page; the engine alone is not enough,
  // and a tab that is in its own window is driven from there.
  const hasPage = running && state.page !== null && !detachedHere;
  const [typed, setTyped] = useState<string | null>(null);

  const detachPage = useBrowserStore((s) => s.detachPage);
  const attachPage = useBrowserStore((s) => s.attachPage);
  const assignAgentPage = useBrowserStore((s) => s.assignAgentPage);
  const isAgentPage = useBrowserStore(
    (s) =>
      s.pages.find((entry) => entry.id === s.state.page)?.agentPage === true,
  );
  const agentAction = useBrowserStore((s) => s.agentAction);
  const holder = useBrowserStore(
    (s) => s.pages.find((entry) => entry.id === s.state.page)?.holder ?? null,
  );
  const takeControl = useBrowserStore((s) => s.takeControl);
  const handBack = useBrowserStore((s) => s.handBack);
  const reload = () => void commands.browserReload(false);
  const stop = () => void commands.browserStop();

  return (
    <div
      role="toolbar"
      aria-label={copy.browser.label}
      className={cn(
        "flex shrink-0 items-center gap-1 border-b border-hairline bg-sidebar",
        onReturn ? "h-[45px] px-3 max-[580px]:px-1.5" : "h-9 px-1.5",
      )}
    >
      {onReturn && (
        <TooltipIconButton
          label={
            previewOnly ? remoteCopy.backToPreviews : copy.team.switchToTeam
          }
          onClick={onReturn}
        >
          <ArrowLeftIcon weight="regular" />
        </TooltipIconButton>
      )}
      <TooltipIconButton
        label={copy.browser.back}
        disabled={!hasPage || previewOffline || !state.canGoBack}
        onClick={() => void commands.browserBack()}
      >
        <CaretRightIcon className="rotate-180" />
      </TooltipIconButton>
      <form
        className="min-w-0 flex-1"
        onSubmit={(event) => {
          event.preventDefault();
          if (!previewOnly && typed !== null && typed.trim() !== "") {
            void navigate(typed);
          }
          setTyped(null);
        }}
      >
        <Input
          aria-label={copy.browser.address}
          placeholder={copy.browser.addressPlaceholder}
          disabled={!hasPage}
          readOnly={previewOnly}
          className="h-[30px] rounded-md border-hairline bg-background font-mono text-nested shadow-none"
          // What was typed wins while the field is being edited; otherwise it follows the page.
          value={typed ?? state.url}
          onChange={(event) => setTyped(event.target.value)}
          onBlur={() => setTyped(null)}
          onFocus={(event) => event.target.select()}
          spellCheck={false}
        />
      </form>
      {onReturn && !previewOnly && (
        <TooltipIconButton
          id="browser-tab-picker-toggle"
          label={copy.browser.panel.selectTab}
          aria-controls="browser-tab-picker"
          aria-expanded={picker}
          className={cn(
            "h-[30px] w-8 shrink-0 border border-hairline bg-card",
            picker && "border-border bg-sidebar-accent text-foreground",
          )}
          onClick={togglePicker}
          onKeyDown={(event) => {
            if (picker && event.key === "Escape") togglePicker();
          }}
        >
          <BrowsersIcon weight="regular" />
        </TooltipIconButton>
      )}
      {/* Forward and reload come after the tab selector: the address keeps its neighbours. */}
      <TooltipIconButton
        label={copy.browser.forward}
        disabled={!hasPage || previewOffline || !state.canGoForward}
        onClick={() => void commands.browserForward()}
      >
        <CaretRightIcon />
      </TooltipIconButton>
      <TooltipIconButton
        label={state.loading ? copy.browser.stop : copy.browser.reload}
        disabled={!hasPage || previewOffline}
        onClick={state.loading ? stop : reload}
      >
        {state.loading ? <XIcon /> : <ArrowsClockwiseIcon />}
      </TooltipIconButton>
      {!previewOnly && (
        <>
          <TooltipIconButton
            label={
              isAgentPage
                ? copy.browser.agentAssigned
                : copy.browser.assignAgent
            }
            aria-pressed={isAgentPage}
            disabled={!hasPage}
            className={cn(isAgentPage && "text-agent")}
            onClick={() => {
              if (state.page !== null) void assignAgentPage(state.page);
            }}
          >
            <SparkleIcon />
          </TooltipIconButton>
          {isAgentPage && hasPage && (
            <>
              {/* Always mounted, so the change of text is announced when the person takes the tab. */}
              <span
                aria-live="polite"
                className="min-w-0 truncate text-meta text-foreground"
              >
                {holder === "person" ? copy.browser.control.inHand : ""}
              </span>
              {holder === "person" ? (
                <Button
                  variant="outline"
                  size="sm"
                  className="shrink-0"
                  onClick={() => {
                    if (state.page !== null) void handBack(state.page);
                  }}
                >
                  {copy.browser.control.giveBack}
                </Button>
              ) : (
                <Button
                  variant="ghost"
                  size="sm"
                  className="shrink-0"
                  onClick={() => {
                    if (state.page !== null) void takeControl(state.page);
                  }}
                >
                  {copy.browser.control.takeOver}
                </Button>
              )}
            </>
          )}
          {agentAction && !detachedHere && (
            <span
              role="status"
              className="flex max-w-72 shrink-0 items-center gap-1.5 rounded-md bg-agent/15 px-2 py-0.5 text-meta text-foreground"
              title={copy.browser.inControl(agentAction.agent)}
            >
              <span className="size-1.5 shrink-0 animate-pulse rounded-full bg-live" />
              <span className="truncate">
                {copy.browser.inControl(agentAction.agent)} ·{" "}
                {agentAction.summary}
              </span>
            </span>
          )}
          {inOwnWindow ? (
            <TooltipIconButton
              label={copy.browser.attach}
              disabled={!hasPage}
              onClick={() => {
                if (state.page !== null) void attachPage(state.page);
              }}
            >
              <CornersInIcon />
            </TooltipIconButton>
          ) : (
            <TooltipIconButton
              label={copy.browser.detach}
              disabled={!hasPage}
              onClick={() => {
                if (state.page !== null) void detachPage(state.page);
              }}
            >
              <ArrowSquareOutIcon />
            </TooltipIconButton>
          )}
        </>
      )}
    </div>
  );
}

function Notice({ starting }: { starting: boolean }) {
  const failure = useBrowserStore((s) => s.failure);
  const stateError = useBrowserStore((s) => s.state.error);
  const start = useBrowserStore((s) => s.start);

  if (starting) {
    return (
      <Centered>
        <p className="text-ui text-muted-foreground">{copy.browser.starting}</p>
      </Centered>
    );
  }
  if (
    failure?.kind === "browserEngineMissing" ||
    failure?.kind === "browserEngineOutdated"
  ) {
    return <EngineNotice outdated={failure.kind === "browserEngineOutdated"} />;
  }
  return (
    <Centered>
      <h2 className="text-sm font-medium">{copy.browser.failedTitle}</h2>
      <p className="mt-1 text-ui text-muted-foreground">
        {failure?.message ?? stateError ?? copy.browser.stopped}
      </p>
      <div className="mt-3">
        <Button variant="outline" size="sm" onClick={() => void start()}>
          {copy.browser.retry}
        </Button>
      </div>
    </Centered>
  );
}

/** The selected tab is in a window of its own. It comes back here when that window closes. */
function DetachedNotice() {
  return (
    <Centered>
      <h2 className="text-sm font-medium">{copy.browser.detachedTitle}</h2>
      <p className="mt-1 text-ui text-muted-foreground">
        {copy.browser.detachedBody}
      </p>
    </Centered>
  );
}

/** The engine runs and no tab is shown: a new tab opens here, in the worktree the person selected. */
function NoTab() {
  const selected = useSelectedWorktree();
  const newPage = useBrowserStore((s) => s.newPage);
  const [address, setAddress] = useState("");
  const worktreePath = selected?.worktree.path ?? null;

  return (
    <Centered>
      <h2 className="text-sm font-medium">{copy.browser.noTab.title}</h2>
      <p className="mt-1 text-ui text-muted-foreground">
        {copy.browser.noTab.body}
      </p>
      <form
        className="mt-3 flex items-center gap-2 text-left"
        onSubmit={(event) => {
          event.preventDefault();
          if (worktreePath === null) return;
          const url = address.trim();
          void newPage(worktreePath, url === "" ? null : url);
        }}
      >
        <Input
          aria-label={copy.browser.noTab.address}
          placeholder={copy.browser.noTab.address}
          className="h-7 flex-1 text-ui"
          value={address}
          onChange={(event) => setAddress(event.target.value)}
          spellCheck={false}
        />
        <Button type="submit" size="sm" disabled={worktreePath === null}>
          {copy.browser.panel.newTab}
        </Button>
      </form>
    </Centered>
  );
}

/** The engine is not there, or is the wrong one: offer to download it, and show how it goes. */
function EngineNotice({ outdated }: { outdated: boolean }) {
  const busy = useBrowserStore((s) => s.engineBusy);
  const error = useBrowserStore((s) => s.engineError);
  const install = useBrowserStore((s) => s.installEngine);
  const text = copy.browser.engine;

  return (
    <Centered>
      <h2 className="text-sm font-medium">
        {outdated ? text.outdatedTitle : text.missingTitle}
      </h2>
      <p className="mt-1 text-ui text-muted-foreground">
        {outdated ? text.outdatedBody : text.missingBody}
      </p>
      {busy ? (
        <div className="mt-3 text-left">
          <EngineProgressBar />
        </div>
      ) : (
        <div className="mt-3">
          <Button size="sm" onClick={() => void install(outdated)}>
            {error ? text.retry : outdated ? text.update : text.install}
          </Button>
        </div>
      )}
      {error && (
        <p role="alert" className="mt-2 text-ui text-destructive">
          {error}
        </p>
      )}
      <p className="mt-4 text-meta text-muted-foreground">
        {text.developing}{" "}
        <code className="rounded-md bg-muted px-1.5 py-0.5">
          {text.developingCommand}
        </code>
      </p>
    </Centered>
  );
}

function Centered({ children }: { children: React.ReactNode }) {
  return (
    <div className="absolute inset-0 flex flex-col items-center justify-center px-6 text-center">
      <div className="max-w-sm">{children}</div>
    </div>
  );
}
