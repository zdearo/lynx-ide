import {
  ArrowLeftIcon,
  CaretRightIcon,
  MagnifyingGlassIcon,
  MonitorIcon,
  XIcon,
} from "@phosphor-icons/react";
import { useLayoutEffect, useMemo, useRef, useState } from "react";

import lynxLogo from "../../assets/logo.svg";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Toaster } from "@/components/ui/sonner";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useConfigStore } from "@/config/config-store";
import { cn } from "@/lib/utils";
import { useNavigationStore } from "@/navigation/navigation-store";
import { isMacPlatform } from "@/platform-shortcuts";
import { ConfigFileNotice } from "@/settings/ConfigFileNotice";
import { SettingsPanel } from "@/settings/SettingsPanel";
import {
  defaultSettingsRoute,
  findSettings,
  SETTINGS_GROUPS,
  SETTINGS_SECTIONS,
  settingValue,
  type SettingsRoute,
  settingsRouteFromLink,
  type SettingsSectionId,
  type SettingsTarget,
} from "@/settings/settings-sections";
import { copy } from "@/ui-copy";
import { settingsPageCopy as text } from "@/ui-copy/settings-page";
import { useUpdateStore } from "@/updates/update-store";

const INITIAL_SECTION = "terminal";
let lastRoute: SettingsRoute = defaultSettingsRoute(INITIAL_SECTION);

/** Full-window settings above the still-mounted workspace. The native browser yields to the dialog. */
export function SettingsDialog() {
  const closeSettings = useNavigationStore((state) => state.closeSettings);
  const settingsSection = useNavigationStore((state) => state.settingsSection);
  const version = useUpdateStore((state) => state.status?.currentVersion);
  const config = useConfigStore((state) => state.snapshot?.config);
  const [route, setRoute] = useState(
    () => settingsRouteFromLink(settingsSection) ?? lastRoute,
  );
  const [query, setQuery] = useState("");
  const [activeResult, setActiveResult] = useState(0);
  const [target, setTarget] = useState<SettingsTarget | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const priorFocus = useRef<HTMLElement | null>(null);
  const scrollRef = useRef<HTMLElement>(null);
  const resultsRef = useRef<HTMLDivElement>(null);
  const resultList = useMemo(() => findSettings(query), [query]);
  const isSearching = query.trim().length > 0;
  const mac = isMacPlatform();
  const section = SETTINGS_SECTIONS[route.section];
  const words = text.sections[route.section];
  const currentTab = route.tab ?? section.tabs?.[0]?.id;

  useLayoutEffect(() => {
    if (!target) return;
    const field =
      document.getElementById(target.id) ??
      (target.id === "git-commit-instructions"
        ? document.getElementById("git-commit-style")
        : null);
    if (!(field instanceof HTMLElement)) {
      headingRef.current?.focus({ preventScroll: true });
      return;
    }
    field.setAttribute("data-settings-highlight", "");
    const focusable = field.matches(
      "button:not(:disabled),input:not(:disabled),textarea:not(:disabled),[tabindex]",
    )
      ? field
      : field.querySelector<HTMLElement>(
          "button:not(:disabled), input:not(:disabled), textarea:not(:disabled), [tabindex]",
        );
    field.scrollIntoView({ block: "center" });
    (focusable ?? headingRef.current)?.focus({ preventScroll: true });
    const timeout = window.setTimeout(() => {
      field.removeAttribute("data-settings-highlight");
    }, 2200);
    return () => {
      window.clearTimeout(timeout);
      field.removeAttribute("data-settings-highlight");
    };
  }, [target]);

  function clearSearch(focus = false) {
    setQuery("");
    setActiveResult(0);
    if (focus) searchRef.current?.focus();
  }

  function go(next: SettingsRoute, focusSection = false) {
    lastRoute = next;
    setRoute(next);
    setTarget(null);
    clearSearch();
    scrollRef.current?.scrollTo({ top: 0 });
    if (focusSection) {
      requestAnimationFrame(() =>
        headingRef.current?.focus({ preventScroll: true }),
      );
    }
  }

  function showTarget(target: SettingsTarget) {
    go({ section: target.section, tab: target.tab });
    setTarget({ ...target });
  }

  function chooseResult(index: number) {
    setActiveResult(index);
    resultsRef.current
      ?.querySelectorAll("button")
      [index]?.scrollIntoView({ block: "nearest" });
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) closeSettings();
      }}
    >
      <DialogContent
        data-settings-page
        showCloseButton={false}
        className="inset-0 h-dvh max-h-none w-full max-w-none translate-x-0 translate-y-0 grid-rows-[2.75rem_minmax(0,1fr)_1.625rem] gap-0 overflow-hidden rounded-none bg-background p-0 text-ui text-foreground ring-0 sm:max-w-none data-open:animate-none"
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          const focused = document.activeElement;
          if (focused instanceof HTMLElement) priorFocus.current = focused;
          headingRef.current?.focus({ preventScroll: true });
        }}
        onCloseAutoFocus={(event) => {
          if (!priorFocus.current?.isConnected) return;
          event.preventDefault();
          priorFocus.current.focus({ preventScroll: true });
        }}
        onEscapeKeyDown={(event) => {
          if (!isSearching) return;
          event.preventDefault();
          clearSearch(true);
        }}
        onKeyDown={(event) => {
          if (!event.currentTarget.contains(event.target as Node)) return;
          const hasModifier = mac
            ? event.metaKey && !event.ctrlKey
            : event.ctrlKey && !event.metaKey;
          if (
            hasModifier &&
            !event.shiftKey &&
            !event.altKey &&
            event.key.toLowerCase() === "k"
          ) {
            event.preventDefault();
            searchRef.current?.focus();
            searchRef.current?.select();
          }
        }}
      >
        <header className="flex min-w-0 items-center justify-between gap-2 border-b border-hairline bg-sidebar px-3">
          <div className="flex min-w-0 items-center gap-2">
            <img alt="" src={lynxLogo} className="size-[19px] shrink-0" />
            <DialogTitle className="truncate text-ui font-semibold">
              {copy.settings.title}
            </DialogTitle>
            <DialogDescription className="sr-only">
              {copy.settings.description}
            </DialogDescription>
          </div>
          <div className="relative shrink-0">
            <DialogClose asChild>
              <Button
                variant="ghost"
                size="sm"
                className="h-7 px-2 text-nested min-[481px]:pr-9"
              >
                <ArrowLeftIcon aria-hidden className="size-3.5" />
                {text.back}
              </Button>
            </DialogClose>
            <span
              aria-hidden="true"
              className="pointer-events-none absolute top-1/2 right-1.5 -translate-y-1/2 max-[480px]:hidden"
            >
              <Keycap>Esc</Keycap>
            </span>
          </div>
        </header>

        <div className="grid min-h-0 min-w-0 grid-cols-[13.5rem_minmax(0,1fr)] min-[1050px]:grid-cols-[14.875rem_minmax(0,1fr)] max-[645px]:grid-cols-1 max-[645px]:grid-rows-[auto_minmax(0,1fr)]">
          <aside className="flex min-h-0 min-w-0 flex-col gap-3 border-r border-hairline bg-sidebar px-3 pt-4 pb-3 max-[645px]:flex-row max-[645px]:items-center max-[645px]:gap-2 max-[645px]:border-r-0 max-[645px]:border-b max-[645px]:py-2">
            <div className="relative min-w-0 shrink-0 max-[645px]:flex-1">
              <MagnifyingGlassIcon
                aria-hidden
                className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground"
              />
              <Input
                ref={searchRef}
                type="search"
                aria-label={text.search}
                placeholder={text.searchPlaceholder}
                value={query}
                autoComplete="off"
                spellCheck={false}
                className="h-8 border-hairline bg-background pr-12 pl-7 text-nested focus-visible:ring-1 dark:bg-background [&::-webkit-search-cancel-button]:hidden"
                onChange={(event) => {
                  setQuery(event.target.value);
                  setActiveResult(0);
                  scrollRef.current?.scrollTo({ top: 0 });
                }}
                onKeyDown={(event) => {
                  if (
                    !isSearching ||
                    resultList.length === 0 ||
                    event.nativeEvent.isComposing
                  )
                    return;
                  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                    event.preventDefault();
                    const step = event.key === "ArrowDown" ? 1 : -1;
                    chooseResult(
                      (activeResult + step + resultList.length) %
                        resultList.length,
                    );
                  }
                  if (event.key === "Enter") {
                    event.preventDefault();
                    const result = resultList[activeResult];
                    if (result) showTarget(result);
                  }
                }}
              />
              {isSearching ? (
                <Button
                  aria-label={text.clearSearch}
                  variant="ghost"
                  size="icon-xs"
                  className="absolute top-1/2 right-1 -translate-y-1/2"
                  onClick={() => clearSearch(true)}
                >
                  <XIcon aria-hidden className="size-3" />
                </Button>
              ) : (
                <Keycap className="pointer-events-none absolute top-1/2 right-1.5 -translate-y-1/2 max-[645px]:hidden">
                  {mac ? "⌘ K" : "Ctrl K"}
                </Keycap>
              )}
            </div>
            <nav
              aria-label={copy.settings.sections}
              className="-mx-1 flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-1 py-0.5 max-[645px]:hidden"
            >
              {SETTINGS_GROUPS.map((group) => (
                <div key={group.label ?? "overview"} className="grid gap-0.5">
                  {group.label && (
                    <p className="px-2 pt-0.5 pb-1 text-meta font-medium tracking-wide text-muted-foreground uppercase">
                      {group.label}
                    </p>
                  )}
                  {group.sections.map((id) => {
                    const chosen = id === route.section && !isSearching;
                    const Icon = SETTINGS_SECTIONS[id].icon;
                    return (
                      <Button
                        key={id}
                        type="button"
                        variant="ghost"
                        aria-current={chosen ? "page" : undefined}
                        data-settings-section={id}
                        onClick={() => go(defaultSettingsRoute(id), true)}
                        className={cn(
                          "h-8 min-w-0 justify-start gap-2 px-2 text-left text-ui",
                          chosen
                            ? "bg-sidebar-accent text-foreground"
                            : "text-muted-foreground",
                        )}
                      >
                        <Icon
                          aria-hidden
                          className={cn("size-4", chosen && "text-agent")}
                        />
                        <span className="min-w-0 flex-1 truncate">
                          {text.sections[id].label}
                        </span>
                        {chosen && (
                          <CaretRightIcon
                            aria-hidden
                            className="size-3 text-muted-foreground"
                          />
                        )}
                      </Button>
                    );
                  })}
                </div>
              ))}
            </nav>
            <select
              aria-label={copy.settings.sections}
              className="h-8 w-32 max-w-[43%] shrink-0 rounded-md border border-hairline bg-background px-1.5 text-nested min-[646px]:hidden"
              value={route.section}
              onChange={(event) =>
                go(
                  defaultSettingsRoute(event.target.value as SettingsSectionId),
                  true,
                )
              }
            >
              {SETTINGS_GROUPS.flatMap((group) => group.sections).map((id) => (
                <option key={id} value={id}>
                  {text.sections[id].label}
                </option>
              ))}
            </select>
          </aside>

          <main
            aria-label={copy.settings.title}
            ref={scrollRef}
            className="min-h-0 min-w-0 overflow-auto"
          >
            <div className="mx-auto w-full max-w-[1155px] px-6 pt-8 pb-10 min-[1050px]:px-9 max-[645px]:px-3 max-[645px]:pt-5">
              {isSearching && (
                <div ref={resultsRef}>
                  <PageHeading
                    title={text.searchResults}
                    description={text.searchResultsFor(query.trim())}
                  />
                  {resultList.length > 0 ? (
                    <>
                      <div className="grid divide-y divide-hairline rounded-lg border border-hairline bg-sidebar">
                        {resultList.map((target, index) => {
                          const Icon = SETTINGS_SECTIONS[target.section].icon;
                          const value = settingValue(target.id, config);
                          const tab = SETTINGS_SECTIONS[
                            target.section
                          ].tabs?.find((item) => item.id === target.tab);
                          return (
                            <button
                              key={target.id}
                              type="button"
                              data-settings-result={target.id}
                              className={cn(
                                "flex min-h-14 min-w-0 items-center gap-3 px-3 py-2.5 text-left outline-none first:rounded-t-lg last:rounded-b-lg hover:bg-sidebar-accent/60 focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-ring",
                                activeResult === index &&
                                  "bg-sidebar-accent/60",
                              )}
                              onClick={() => showTarget(target)}
                            >
                              <Icon
                                aria-hidden
                                className="size-4 shrink-0 text-muted-foreground"
                              />
                              <span className="min-w-0 flex-1">
                                <span className="block font-medium">
                                  {target.label}
                                </span>
                                <span className="block text-meta text-muted-foreground">
                                  {text.sections[target.section].label}
                                  {tab ? ` · ${tab.label}` : ""}
                                </span>
                              </span>
                              {value && (
                                <span
                                  className="max-w-[38%] shrink-0 truncate rounded-sm border border-hairline px-1.5 py-0.5 text-meta text-muted-foreground"
                                  title={value}
                                >
                                  {value}
                                </span>
                              )}
                              <CaretRightIcon
                                aria-hidden
                                className="size-3 shrink-0 text-muted-foreground"
                              />
                            </button>
                          );
                        })}
                      </div>
                      <span className="sr-only" aria-live="polite">
                        {resultList[activeResult]?.label}
                      </span>
                      <div
                        className="mt-3 flex flex-wrap items-center gap-x-2 gap-y-1 text-meta text-muted-foreground"
                        aria-hidden="true"
                      >
                        <Keycap>↑</Keycap> <Keycap>↓</Keycap> {text.navigate}
                        <Keycap>Enter</Keycap> {text.open}
                        <Keycap>Esc</Keycap> {text.clear}
                      </div>
                    </>
                  ) : (
                    <div
                      role="status"
                      className="rounded-lg border border-hairline bg-sidebar px-4 py-3"
                    >
                      <p>{text.noResults}</p>
                      <p className="mt-1 text-nested text-muted-foreground">
                        {text.searchExamples}
                      </p>
                    </div>
                  )}
                </div>
              )}
              <div hidden={isSearching}>
                <PageHeading
                  title={words.label}
                  description={words.description}
                  headingRef={headingRef}
                  scoped
                />
                {section.tabs && currentTab ? (
                  <Tabs
                    value={currentTab}
                    onValueChange={(tab) => {
                      const next = { section: route.section, tab };
                      lastRoute = next;
                      setRoute(next);
                      setTarget(null);
                    }}
                    className="gap-5"
                  >
                    <TabsList
                      variant="line"
                      aria-label={words.label}
                      className="h-9! w-full justify-start gap-4 overflow-x-auto border-b border-hairline p-0"
                    >
                      {section.tabs.map((item) => (
                        <TabsTrigger
                          key={item.id}
                          value={item.id}
                          className="h-9 flex-none rounded-none px-0.5 text-ui after:bottom-0! after:bg-agent"
                        >
                          <item.icon aria-hidden className="size-3.5" />
                          {item.label}
                        </TabsTrigger>
                      ))}
                    </TabsList>
                    <TabsContent
                      value={currentTab}
                      className="grid min-w-0 gap-4"
                    >
                      <ConfigFileNotice />
                      <SettingsPanel
                        route={{ section: route.section, tab: currentTab }}
                        showTarget={showTarget}
                      />
                    </TabsContent>
                  </Tabs>
                ) : (
                  <div className="grid min-w-0 gap-4">
                    <ConfigFileNotice />
                    <SettingsPanel route={route} showTarget={showTarget} />
                  </div>
                )}
              </div>
            </div>
          </main>
        </div>

        <footer className="flex items-center justify-between gap-2 border-t border-hairline bg-sidebar px-3 text-meta text-muted-foreground">
          <span>{text.local}</span>
          {version && <span>{text.installed(version)}</span>}
        </footer>
        <Toaster
          id="settings"
          position="bottom-right"
          offset={{ bottom: 36, right: 16 }}
        />
      </DialogContent>
    </Dialog>
  );
}

function Keycap({
  children,
  className,
}: {
  children: React.ReactNode;
  className?: string;
}) {
  return (
    <kbd
      className={cn(
        "inline-flex h-4.5 items-center rounded-sm border border-hairline bg-card px-1 text-meta leading-none whitespace-nowrap text-muted-foreground",
        className,
      )}
    >
      {children}
    </kbd>
  );
}

function PageHeading({
  title,
  description,
  headingRef,
  scoped = false,
}: {
  title: string;
  description: string;
  headingRef?: React.Ref<HTMLHeadingElement>;
  scoped?: boolean;
}) {
  return (
    <div className="mb-5 flex min-w-0 items-start justify-between gap-3">
      <div className="min-w-0">
        <h2
          ref={headingRef}
          tabIndex={-1}
          className="text-[1.8rem] leading-tight font-semibold tracking-tight outline-none max-[645px]:text-2xl"
        >
          {title}
        </h2>
        <p className="mt-1.5 text-ui text-muted-foreground">{description}</p>
      </div>
      {scoped && (
        <span
          className="mt-1 inline-flex shrink-0 items-center gap-1.5 rounded-md border border-hairline px-2 py-1 text-meta whitespace-nowrap text-muted-foreground"
          title={text.globalHint}
        >
          <MonitorIcon aria-hidden className="size-3.5" />
          <span className="max-[645px]:sr-only">{text.global}</span>
        </span>
      )}
    </div>
  );
}
