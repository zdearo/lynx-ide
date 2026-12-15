import { UsersThreeIcon } from "@phosphor-icons/react";

import { XIcon } from "@/components/icons/line-icons";
import type {
  BrowserInstanceInfo,
  BrowserTabState,
  PageOwner,
} from "@/bindings";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  browserOwnerMember,
  browserSharedMembers,
  browserShareTargets,
  type BrowserShareMember,
} from "@/browser/registry/browser-sharing";
import { isHarnessId } from "@/browser/browser-tabs";
import { cn } from "@/lib/utils";
import { browserInstanceCopy } from "@/ui-copy/browser-instance";

import type {
  BrowserInstanceActions,
  BrowserInstanceActionResult,
} from "./browser-instance-actions";

type BrowserTabInfo = BrowserInstanceInfo["tabs"][number];

const copy = browserInstanceCopy.browserInstance.sharing;

export interface BrowserTabShareMenuProps {
  tab: BrowserTabInfo;
  owner: PageOwner;
  state: BrowserTabState | null;
  members: readonly BrowserShareMember[];
  actions: BrowserInstanceActions;
  onActivate: () => void;
}

function fire(result: BrowserInstanceActionResult): void {
  if (result && typeof result.then === "function") {
    void Promise.resolve(result).catch(() => {});
  }
}

function memberMark(member: BrowserShareMember) {
  const harness = member.harness ?? null;
  if (member.kind === "agent" && harness !== null && isHarnessId(harness)) {
    return (
      <AgentBrandIcon
        harness={harness}
        aria-hidden="true"
        className="size-3.5 shrink-0"
      />
    );
  }
  return (
    <UsersThreeIcon
      aria-hidden="true"
      className="size-3.5 shrink-0 text-muted-foreground"
    />
  );
}

/**
 * The person's per-tab sharing menu: who owns the tab, who it is already shared with, and the workers
 * of the same worktree it can be handed to. Personal and bot tabs never render it.
 */
export function BrowserTabShareMenu({
  tab,
  owner: tabOwner,
  state,
  members,
  actions,
  onActivate,
}: BrowserTabShareMenuProps) {
  const owner = browserOwnerMember(state, members);
  const shared = browserSharedMembers(state, members);
  const sharedIds = new Set(shared.map((member) => member.id));
  const shareable = browserShareTargets(state, tabOwner, members);
  const missingShares = (state?.sharedMemberIds ?? []).filter(
    (memberId) => !sharedIds.has(memberId),
  );
  const count = (state?.sharedMemberIds ?? []).length;
  const shareTab = actions.shareTab;
  const revokeTab = actions.revokeTab;
  const canShare = shareTab !== undefined;
  const canRevoke = revokeTab !== undefined;

  const pick = (run: () => BrowserInstanceActionResult) => {
    onActivate();
    fire(run());
  };

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <TooltipIconButton
          label={copy.action}
          aria-haspopup="menu"
          data-browser-share=""
          className={cn(count > 0 && "text-agent")}
        >
          <span className="relative flex items-center justify-center">
            <UsersThreeIcon />
            {count > 0 && (
              <span
                aria-hidden="true"
                data-browser-share-count={count}
                className="absolute -top-2 -right-2 grid size-4 place-items-center rounded-full bg-agent text-meta leading-none font-semibold text-background"
              >
                {count}
              </span>
            )}
          </span>
        </TooltipIconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="min-w-56">
        <DropdownMenuLabel>{copy.label(tab.title)}</DropdownMenuLabel>
        <DropdownMenuItem disabled data-browser-owner={owner?.id}>
          {owner ? (
            <>
              {memberMark(owner)}
              <span className="min-w-0 flex-1 truncate">
                {copy.ownedBy(owner.role)}
              </span>
            </>
          ) : (
            <span className="min-w-0 flex-1 truncate text-muted-foreground">
              {copy.noOwner}
            </span>
          )}
        </DropdownMenuItem>
        {shared.length > 0 && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuLabel>{copy.sharedWith}</DropdownMenuLabel>
            {shared.map((member) => (
              <DropdownMenuItem
                key={member.id}
                data-browser-shared-member={member.id}
                disabled={!canRevoke}
                onSelect={() => {
                  if (revokeTab) pick(() => revokeTab(tab.id, member.id));
                }}
              >
                {memberMark(member)}
                <span className="min-w-0 flex-1 truncate">
                  {copy.revoke(member.role)}
                </span>
                <XIcon aria-hidden="true" className="size-3.5 shrink-0" />
              </DropdownMenuItem>
            ))}
            {missingShares.map((memberId) => (
              <DropdownMenuItem
                key={memberId}
                data-browser-shared-member={memberId}
                disabled={!canRevoke}
                onSelect={() => {
                  if (revokeTab) pick(() => revokeTab(tab.id, memberId));
                }}
              >
                <UsersThreeIcon
                  aria-hidden="true"
                  className="size-3.5 shrink-0 text-muted-foreground"
                />
                <span className="min-w-0 flex-1 truncate">
                  {copy.revoke(copy.unknownMember)}
                </span>
                <XIcon aria-hidden="true" className="size-3.5 shrink-0" />
              </DropdownMenuItem>
            ))}
          </>
        )}
        {canShare && shareable.length > 0 && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuLabel>{copy.shareWith}</DropdownMenuLabel>
            {shareable.map((member) => (
              <DropdownMenuItem
                key={member.id}
                data-browser-share-member={member.id}
                onSelect={() => {
                  if (shareTab) pick(() => shareTab(tab.id, member.id));
                }}
              >
                {memberMark(member)}
                <span className="min-w-0 flex-1 truncate">
                  {copy.share(member.role)}
                </span>
              </DropdownMenuItem>
            ))}
          </>
        )}
        {owner === null && shared.length === 0 && shareable.length === 0 && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem disabled>{copy.empty}</DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
