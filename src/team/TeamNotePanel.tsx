import {
  ArrowLeftIcon,
  NoteIcon,
  PushPinIcon,
  PushPinSlashIcon,
} from "@phosphor-icons/react";
import { useId, useRef, useState, type Ref } from "react";

import type { TeamNote, TeamNoteLink } from "@/bindings";
import { BotMarkdown } from "@/bots/BotMarkdown";
import { PencilSimpleIcon, XIcon } from "@/components/icons/line-icons";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { TeamNoteEditor } from "@/team/TeamNoteEditor";
import {
  startTeamNoteDraft,
  teamNoteKey,
  useTeamNoteDrafts,
} from "@/team/team-note-drafts";
import type { TeamAgent, TeamMember } from "@/team/team-fixtures";
import { linkCandidates, linkedMemberIds } from "@/team/team-note-links";
import { agentNameOf, isNoteOnMap, useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

const text = copy.team.note;

/** The note may be attached to a managed agent's next task, not sent as a message. */
function receivesWorkerContext(member: TeamMember): member is TeamAgent {
  return (
    member.kind === "agent" &&
    member.parentId !== null &&
    (member.harness !== null || member.sessionId === null)
  );
}

/** Team roles need not be unique; never ask the user to pick between identical labels. */
function destinationLabel(
  member: TeamMember,
  teammates: readonly TeamMember[],
): string {
  const namesakes = teammates.filter((other) => other.role === member.role);
  if (namesakes.length < 2) return member.role;
  const detail = (other: TeamMember) =>
    [
      other.kind === "agent" && other.harness ? agentNameOf(other.harness) : "",
      other.task,
    ]
      .filter(Boolean)
      .join(" · ");
  const label = [member.role, detail(member)].filter(Boolean).join(" · ");
  const duplicates = namesakes
    .filter((other) => detail(other) === detail(member))
    .map(({ id }) => id)
    .sort();
  return duplicates.length > 1
    ? `${label} #${duplicates.indexOf(member.id) + 1}`
    : label;
}

export function NoteAgentContext({
  note,
  members,
  links,
}: {
  note: TeamNote;
  members: readonly TeamMember[];
  links: readonly TeamNoteLink[];
}) {
  const { worktree, name } = note;
  const selectId = useId();
  const linked = linkedMemberIds(links, worktree, name);
  const choices = linkCandidates(members, worktree, linked).filter(
    receivesWorkerContext,
  );
  const [target, setTarget] = useState("");
  const [busy, setBusy] = useState(false);

  const attach = async () => {
    if (!choices.some(({ id }) => id === target) || busy) return;
    setBusy(true);
    try {
      await useTeamStore.getState().linkNote(worktree, name, target);
      if (
        linkedMemberIds(
          useTeamStore.getState().noteLinks,
          worktree,
          name,
        ).includes(target)
      ) {
        setTarget("");
      }
    } finally {
      setBusy(false);
    }
  };

  const unlink = async (id: string) => {
    if (busy) return;
    setBusy(true);
    try {
      await useTeamStore.getState().unlinkNote(worktree, name, id);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section
      aria-label={text.context}
      className="flex flex-col gap-2 border-t border-hairline px-4 py-3"
    >
      <h3 className="text-nested font-semibold">{text.context}</h3>
      <p className="text-meta text-muted-foreground">{text.contextHint}</p>
      {linked.length ? (
        <ul className="grid gap-1">
          {linked.map((id) => {
            const member = members.find(
              (item) => item.id === id && item.worktree === worktree,
            );
            const role = member
              ? destinationLabel(member, members)
              : text.unknownMember;
            return (
              <li
                key={id}
                className="flex min-w-0 items-center gap-2 rounded-md bg-muted/40 py-1 pl-2 pr-1"
              >
                {member?.kind === "agent" && member.harness && (
                  <AgentBrandIcon
                    harness={member.harness}
                    className="size-3.5 shrink-0"
                  />
                )}
                <span className="min-w-0 flex-1">
                  <span
                    className="block truncate text-nested font-medium"
                    title={role}
                  >
                    {role}
                  </span>
                  {(!member || !receivesWorkerContext(member)) && (
                    <span className="block text-meta text-muted-foreground">
                      {text.legacyLink}
                    </span>
                  )}
                </span>
                <TooltipIconButton
                  label={text.unlinkFrom(role)}
                  disabled={busy}
                  onClick={() => void unlink(id)}
                >
                  <XIcon />
                </TooltipIconButton>
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="text-meta text-muted-foreground">{text.noLinkedAgents}</p>
      )}
      {choices.length ? (
        <div className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-end gap-2">
          <div className="grid min-w-0 gap-1">
            <label htmlFor={selectId} className="text-meta font-medium">
              {text.chooseAgent}
            </label>
            <Select
              value={choices.some(({ id }) => id === target) ? target : ""}
              onValueChange={setTarget}
              disabled={busy}
            >
              <SelectTrigger
                id={selectId}
                size="sm"
                className="w-full min-w-0 text-nested"
              >
                <SelectValue placeholder={text.chooseAgentPlaceholder} />
              </SelectTrigger>
              <SelectContent position="popper" align="start">
                {choices.map((member) => (
                  <SelectItem key={member.id} value={member.id}>
                    {destinationLabel(member, members)}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void attach()}
            disabled={busy || !choices.some(({ id }) => id === target)}
          >
            {text.linkAsContext}
          </Button>
        </div>
      ) : (
        <p className="text-meta text-muted-foreground">{text.noAgentChoices}</p>
      )}
    </section>
  );
}

/** A selected note can be read and edited without opening or moving the map. */
export function TeamNotePanel({
  note,
  onBack,
  titleRef,
  showClose = true,
}: {
  note: TeamNote;
  onBack?: () => void;
  titleRef?: Ref<HTMLHeadingElement>;
  showClose?: boolean;
}) {
  const { name, body, worktree } = note;
  const members = useTeamStore((state) => state.members).filter(
    (member) => member.worktree === worktree,
  );
  const links = useTeamStore((state) => state.noteLinks);
  const draft = useTeamNoteDrafts((state) => state.drafts[teamNoteKey(note)]);
  const shownOnMap = useTeamStore((state) =>
    isNoteOnMap(state.noteMapVisibility, worktree, name),
  );
  const [confirming, setConfirming] = useState(false);
  const editButton = useRef<HTMLButtonElement>(null);
  const back = onBack ?? (() => useTeamStore.getState().selectNote(null));

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      <header className="flex shrink-0 items-center gap-2 px-3 py-3">
        <TooltipIconButton
          label={onBack ? text.backToList : copy.rightPanel.back}
          onClick={back}
        >
          <ArrowLeftIcon weight="regular" />
        </TooltipIconButton>
        <NoteIcon
          aria-hidden
          className="size-4 shrink-0 text-muted-foreground"
        />
        <h2
          ref={titleRef}
          tabIndex={titleRef ? -1 : undefined}
          className="min-w-0 flex-1 truncate text-ui font-semibold focus:outline-none"
          title={name}
        >
          {text.label(name)}
        </h2>
        <TooltipIconButton
          label={shownOnMap ? text.hideOnMap : text.showOnMap}
          aria-pressed={shownOnMap}
          onClick={() =>
            useTeamStore.getState().setNoteOnMap(worktree, name, !shownOnMap)
          }
        >
          {shownOnMap ? <PushPinSlashIcon /> : <PushPinIcon />}
        </TooltipIconButton>
        {!draft && (
          <Button
            type="button"
            variant="outline"
            size="xs"
            aria-label={text.edit}
            ref={editButton}
            onClick={() => startTeamNoteDraft(note)}
          >
            <PencilSimpleIcon /> {text.editAction}
          </Button>
        )}
        {showClose && (
          <TooltipIconButton
            label={copy.rightPanel.close}
            onClick={() => useRightPanelStore.getState().toggle(true)}
          >
            <XIcon />
          </TooltipIconButton>
        )}
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <section
          aria-label={text.bodyLabel}
          className="border-t border-hairline px-4 py-3"
        >
          {draft ? (
            <TeamNoteEditor
              note={note}
              onDone={() =>
                requestAnimationFrame(() => editButton.current?.focus())
              }
            />
          ) : body ? (
            <div className="text-nested leading-relaxed wrap-anywhere">
              <BotMarkdown>{body}</BotMarkdown>
            </div>
          ) : (
            <p className="text-nested text-muted-foreground">{text.empty}</p>
          )}
        </section>
        <NoteAgentContext note={note} members={members} links={links} />
        <div className="flex flex-wrap justify-end gap-2 px-4 pb-3">
          {confirming ? (
            <>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() => setConfirming(false)}
              >
                {text.cancel}
              </Button>
              <Button
                type="button"
                variant="destructive"
                size="sm"
                onClick={() =>
                  void useTeamStore.getState().removeNote(worktree, name)
                }
              >
                {text.confirmRemove}
              </Button>
            </>
          ) : (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => setConfirming(true)}
              disabled={draft?.saving}
            >
              {text.remove}
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}
