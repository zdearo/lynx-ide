import { useState } from "react";
import {
  BrowsersIcon,
  MagnifyingGlassIcon,
  RobotIcon,
  UserIcon,
} from "@phosphor-icons/react";

import type { BrowserInstanceInfo, TeamNote } from "@/bindings";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import {
  PencilSimpleIcon,
  TerminalWindowIcon,
} from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import type { TeamMember } from "@/team/team-fixtures";
import { copy } from "@/ui-copy";
import { teamBrowserCopy } from "@/ui-copy/team-browser";

export type TeamSearchTarget =
  { member: string } | { note: string } | { browser: string };

export function TeamNodeSearch({
  members,
  notes,
  browsers = [],
  onPick,
}: {
  members: readonly TeamMember[];
  notes: readonly TeamNote[];
  browsers?: readonly BrowserInstanceInfo[];
  onPick: (target: TeamSearchTarget) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const text = copy.team.search;
  const pattern = query.trim().toLowerCase();
  const matches = open
    ? [
        ...members.map((member) => {
          const shell =
            member.kind === "agent" &&
            !member.harness &&
            Boolean(member.sessionId);
          const kind = text.kinds[shell ? "shell" : member.kind];
          return {
            key: member.id,
            name: member.role,
            kind,
            detail: member.task,
            target: { member: member.id },
            icon: shell ? (
              <TerminalWindowIcon />
            ) : member.kind === "bot" ? (
              <RobotIcon />
            ) : member.harness ? (
              <AgentBrandIcon harness={member.harness} className="size-4" />
            ) : (
              <UserIcon />
            ),
          };
        }),
        ...notes.map((note) => ({
          key: `note:${note.name}`,
          name: note.name,
          kind: text.kinds.note,
          detail: note.body,
          target: { note: note.name },
          icon: <PencilSimpleIcon />,
        })),
        ...browsers.map((instance) => {
          const selectedTab =
            instance.tabs.find(
              (tab) => tab.id === instance.selectedTabId || tab.selected,
            ) ?? instance.tabs[0];
          const name =
            instance.title.trim() ||
            selectedTab?.title.trim() ||
            teamBrowserCopy.teamBrowser.untitled;
          return {
            key: `browser:${instance.id}`,
            name,
            kind: teamBrowserCopy.teamBrowser.searchKind,
            detail: selectedTab?.url ?? "",
            target: { browser: instance.id },
            icon: <BrowsersIcon />,
          };
        }),
      ].filter(({ name, kind, detail }) =>
        `${name} ${kind} ${detail}`.toLowerCase().includes(pattern),
      )
    : [];

  const pick = (target: TeamSearchTarget) => {
    setOpen(false);
    onPick(target);
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (next) setQuery("");
        setOpen(next);
      }}
    >
      <DialogTrigger asChild>
        <TooltipIconButton
          label={text.title}
          size="default"
          className="absolute top-[15px] left-4 z-10 h-[30px] w-[34px] border border-hairline bg-sidebar px-0"
        >
          <MagnifyingGlassIcon />
        </TooltipIconButton>
      </DialogTrigger>
      <DialogContent className="gap-3">
        <DialogTitle>{text.title}</DialogTitle>
        <DialogDescription className="sr-only">
          {text.description}
        </DialogDescription>
        <form
          onSubmit={(event) => {
            event.preventDefault();
            if (matches[0]) pick(matches[0].target);
          }}
        >
          <Input
            autoFocus
            aria-label={text.input}
            placeholder={
              browsers.length > 0
                ? teamBrowserCopy.teamBrowser.searchPlaceholder
                : text.placeholder
            }
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        </form>
        {matches.length > 0 ? (
          <ul className="max-h-[min(18rem,45dvh)] space-y-0.5 overflow-y-auto">
            {matches.map((result) => (
              <li key={result.key}>
                <button
                  type="button"
                  className="flex min-h-8 w-full items-center gap-2 rounded-md px-2 text-left text-ui hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
                  onClick={() => pick(result.target)}
                >
                  <span
                    aria-hidden
                    className="flex size-4 shrink-0 items-center"
                  >
                    {result.icon}
                  </span>
                  <span className="min-w-0 flex-1 truncate">{result.name}</span>
                  <span className="text-meta text-muted-foreground">
                    {result.kind}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p role="status" className="px-2 text-nested text-muted-foreground">
            {text.empty}
          </p>
        )}
      </DialogContent>
    </Dialog>
  );
}
