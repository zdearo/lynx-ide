import { useEffect, useState, type FormEvent } from "react";
import {
  DesktopIcon,
  GitBranchIcon,
  HardDrivesIcon,
  RobotIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";

import { commands, type HarnessId, type WorktreeInfo } from "@/bindings";
import { useAgentCatalogStore } from "@/agents/agent-catalog-store";
import { type BotProvider } from "@/bots/bot-colors";
import { BotAvatar } from "@/bots/BotAvatar";
import { useBotsStore } from "@/bots/bots-store";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Switch } from "@/components/ui/switch";
import { Label } from "@/components/ui/label";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { unwrapRemote } from "@/remote/remote-result";
import { isSshWorktreeKey } from "@/remote/worktree-key";
import { AgentField } from "@/team/AgentField";
import { agentsOf, nextAgentName } from "@/team/agent-options";
import { MemberChoice } from "@/team/MemberChoice";
import { useTeamMembers, useTeamStore } from "@/team/team-store";
import { useSelectedWorktree } from "@/workspace/worktrees/use-selected-worktree";
import { copy } from "@/ui-copy";

const text = copy.team.add;

export function TeamAddDialog() {
  const open = useTeamStore((state) => state.addOpen);
  const selected = useSelectedWorktree();
  if (!open || !selected) return null;
  // A fresh picker per opening: no stale host result or selection when the worktree changes.
  return (
    <MemberPicker key={selected.worktree.path} worktree={selected.worktree} />
  );
}

function MemberPicker({ worktree }: { worktree: WorktreeInfo }) {
  const members = useTeamMembers();
  const presets = useAgentCatalogStore((state) => state.presets);
  const entries = useAgentCatalogStore((state) => state.entries);
  const bots = useBotsStore((state) => state.bots);
  const [kind, setKind] = useState("agent");
  const [harness, setHarness] = useState<HarnessId>();
  const [pickedBot, setPickedBot] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [configureFirst, setConfigureFirst] = useState(false);
  const [remoteAgents, setRemoteAgents] = useState<HarnessId[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const remote = isSshWorktreeKey(worktree.path);
  useEffect(() => {
    if (!remote) return;
    let cancelled = false;
    void unwrapRemote(commands.remoteWorktreeAgents(worktree.path)).then(
      (result) => {
        if (!cancelled) setRemoteAgents(result);
      },
      () => {
        if (!cancelled) setFailed(true);
      },
    );
    return () => {
      cancelled = true;
    };
  }, [remote, worktree.path, attempt]);

  const available = remote
    ? remoteAgents
    : (entries?.filter((entry) => entry.found).map((entry) => entry.harness) ??
      null);
  const agents = agentsOf(presets);
  const agent = agents.find(
    (item) => item.harness === harness && available?.includes(item.harness),
  );
  const attached = new Map(
    members.flatMap((member) =>
      member.kind === "bot" ? [[member.botId, member.id] as const] : [],
    ),
  );
  const bot = bots?.find(({ id }) => id === pickedBot && !attached.has(id));
  const close = () => useTeamStore.getState().setAddOpen(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    try {
      if (kind === "bot" && bot) {
        await useTeamStore
          .getState()
          .addMember({ kind: "bot", botId: bot.id, role: bot.name });
      } else if (kind === "agent" && agent) {
        await useTeamStore.getState().addMember({
          kind: "agent",
          harness: agent.harness,
          parentId: null,
          orchestrator: false,
          role: nextAgentName(agent.label, members),
          configureFirst: agent.harness === "claude" && configureFirst,
        });
      }
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(next) => {
        if (!next && !busy) close();
      }}
    >
      <DialogContent
        className="max-h-[calc(100dvh-2rem)] grid-cols-1 overflow-y-auto sm:max-w-lg"
        showCloseButton={!busy}
      >
        <DialogHeader className="gap-1.5">
          <DialogTitle>{text.title}</DialogTitle>
          <DialogDescription className="flex min-w-0 items-center gap-1.5 pr-6 text-nested">
            <GitBranchIcon aria-hidden className="size-3.5 shrink-0" />
            <span className="truncate">{worktree.branch ?? worktree.name}</span>
            <span aria-hidden className="mx-1 h-3 border-l" />
            {remote ? (
              <HardDrivesIcon aria-hidden className="size-3.5 shrink-0" />
            ) : (
              <DesktopIcon aria-hidden className="size-3.5 shrink-0" />
            )}
            <span className="truncate">
              {remote
                ? (worktree.destination?.label ?? text.remote)
                : text.local}
            </span>
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="grid grid-cols-1 gap-4">
          <Tabs value={kind} onValueChange={setKind} className="gap-3">
            <TabsList aria-label={text.kind} className="w-full">
              <TabsTrigger value="agent" disabled={busy}>
                <TerminalWindowIcon aria-hidden />
                {text.agents}
              </TabsTrigger>
              <TabsTrigger value="bot" disabled={busy}>
                <RobotIcon aria-hidden />
                {text.bots}
              </TabsTrigger>
            </TabsList>
            <TabsContent value="agent" className="min-w-0">
              {failed ? (
                <div
                  role="alert"
                  className="flex items-center justify-between text-ui"
                >
                  {text.checkFailed}
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => {
                      setFailed(false);
                      setAttempt((i) => i + 1);
                    }}
                  >
                    {text.retry}
                  </Button>
                </div>
              ) : (
                <AgentField
                  agents={agents}
                  harness={harness}
                  available={available}
                  onPick={setHarness}
                  disabled={busy}
                />
              )}
            </TabsContent>
            <TabsContent value="bot" className="min-w-0">
              {!bots?.length ? (
                <p
                  role="status"
                  className="py-5 text-center text-ui text-muted-foreground"
                >
                  {bots ? text.noBots : text.botsLoading}
                </p>
              ) : (
                <div className="grid max-h-[45vh] grid-cols-1 gap-2 overflow-y-auto p-0.5 min-[480px]:grid-cols-2">
                  {bots.map((item) => {
                    const id = attached.get(item.id);
                    const provider =
                      copy.bots.providers[item.provider as BotProvider] ??
                      item.provider;
                    return (
                      <MemberChoice
                        key={item.id}
                        icon={
                          <BotAvatar
                            seed={item.id}
                            name={item.name}
                            color={item.color}
                            size="md"
                          />
                        }
                        name={item.name}
                        detail={copy.team.engine(provider, item.model)}
                        selected={item.id === bot?.id}
                        disabled={busy}
                        action={id ? text.inTeam : undefined}
                        onPick={() => {
                          if (id) useTeamStore.getState().goToBot(id);
                          else setPickedBot(item.id);
                        }}
                      />
                    );
                  })}
                </div>
              )}
            </TabsContent>
          </Tabs>
          {kind === "agent" && agent?.harness === "claude" && (
            <div className="flex items-center gap-2">
              <Switch
                id="team-configure-first"
                size="sm"
                checked={configureFirst}
                disabled={busy}
                onCheckedChange={setConfigureFirst}
              />
              <Label htmlFor="team-configure-first" className="text-nested">
                {text.configureFirst}
              </Label>
            </div>
          )}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={close}
            >
              {text.cancel}
            </Button>
            <Button
              type="submit"
              disabled={busy || !(kind === "bot" ? bot : agent)}
            >
              {text.submit}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
