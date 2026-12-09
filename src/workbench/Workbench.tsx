import { useMemo, useRef } from "react";
import {
  ArrowArcLeftIcon,
  BinocularsIcon,
  CompassIcon,
  GitBranchIcon,
  TrayIcon,
  RobotIcon,
} from "@phosphor-icons/react";

import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import lynxLogo from "../../assets/logo.svg";
import { copy as appCopy } from "@/ui-copy";
import { workbenchCopy as copy } from "@/ui-copy/workbench";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import { BotStudio } from "@/workbench/BotStudio";
import { Inbox } from "@/workbench/Inbox";
import { Missions } from "@/workbench/Missions";
import { Review } from "@/workbench/Review";
import type { WorktreeChoice } from "@/workbench/workbench-domain";
import { type Section, useWorkbenchStore } from "@/workbench/workbench-store";
import "./workbench.css";

const sections = [
  ["inbox", TrayIcon],
  ["missions", CompassIcon],
  ["review", BinocularsIcon],
  ["bots", RobotIcon],
] as const satisfies ReadonlyArray<readonly [Section, typeof TrayIcon]>;

export default function Workbench() {
  const section = useWorkbenchStore((state) => state.section);
  const diskError = useWorkbenchStore((state) => state.diskError);
  const repos = useWorkspaceStore((state) => state.repos);
  const treeMap = useWorkspaceStore((state) => state.worktrees);
  const selected = useWorkspaceStore((state) => state.selectedWorktreePath);
  const titleRef = useRef<HTMLHeadingElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const worktrees = useMemo<WorktreeChoice[]>(
    () =>
      repos.flatMap((repo) =>
        (treeMap[repo.id] ?? [])
          .filter((tree) => !tree.prunable)
          .map((tree) => ({
            path: tree.path,
            project: repo.name,
            branch: tree.branch ?? copy.detached,
            head: tree.head,
            isMain: tree.isMain,
          })),
      ),
    [repos, treeMap],
  );
  const hide = useWorkbenchStore.getState().hide;
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) hide();
      }}
    >
      <DialogContent
        className="lynx-workbench"
        showCloseButton={false}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          titleRef.current?.focus();
        }}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (
            document.activeElement &&
            document.activeElement !== document.body
          )
            return;
          const settings = Array.from(
            document.querySelectorAll<HTMLButtonElement>("button[aria-label]"),
          ).find(
            (button) =>
              button.getAttribute("aria-label") ===
                appCopy.navigation.settings && button.getClientRects().length,
          );
          settings?.focus();
        }}
      >
        <DialogTitle className="sr-only">{copy.windowLabel}</DialogTitle>
        <DialogDescription className="sr-only">
          {copy.entryDescription}
        </DialogDescription>
        <div className="wb-rail">
          <header className="wb-brand">
            <img className="wb-mark" src={lynxLogo} alt="" />
            <span>
              <strong>{copy.name}</strong>
              <small>{copy.beta}</small>
            </span>
          </header>
          <nav className="wb-nav" aria-label={copy.windowLabel}>
            {sections.map(([id, Icon]) => (
              <button
                type="button"
                key={id}
                aria-current={id === section ? "page" : undefined}
                onClick={() => {
                  useWorkbenchStore.getState().navigate(id);
                  scrollRef.current?.scrollTo(0, 0);
                  titleRef.current?.focus();
                }}
              >
                <Icon size={17} aria-hidden />
                {copy.sections[id][0]}
              </button>
            ))}
          </nav>
          <div className="wb-rail-foot">
            <span className="wb-scope-count">
              <GitBranchIcon size={15} aria-hidden />{" "}
              {copy.stats(worktrees.length)}
            </span>
            <button type="button" className="wb-button wb-exit" onClick={hide}>
              <ArrowArcLeftIcon size={15} aria-hidden /> {copy.exit}
            </button>
          </div>
        </div>
        <div className="wb-scroll" ref={scrollRef}>
          <div className="wb-inner">
            <header className="wb-heading">
              <span className="wb-kicker">
                {copy.lab} <span aria-hidden>/</span>{" "}
                {copy.sections[section][0]}
              </span>
              <h1 tabIndex={-1} ref={titleRef}>
                {copy.sections[section][1]}
              </h1>
              <p>{copy.sections[section][2]}</p>
            </header>
            {diskError && (
              <p className="wb-callout" role="alert">
                {copy.storeError}
              </p>
            )}
            {section === "inbox" && <Inbox worktrees={worktrees} />}
            {section === "missions" && (
              <Missions worktrees={worktrees} selected={selected} />
            )}
            {section === "review" && (
              <Review worktrees={worktrees} selected={selected} />
            )}
            {section === "bots" && <BotStudio />}
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
