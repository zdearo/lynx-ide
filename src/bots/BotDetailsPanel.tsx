import { useEffect, useId, useState } from "react";
import { XIcon } from "@/components/icons/line-icons";
import { toast } from "sonner";

import {
  commands,
  type ApprovalMode,
  type BotDetail,
  type BotFace,
  type Grant,
} from "@/bindings";
import { useAvatarLibraryStore } from "@/bots/avatar-library-store";
import { AvatarStudio } from "@/bots/studio/AvatarStudio";
import { EMPTY_FACE, faceLook } from "@/bots/bot-face";
import { LiveBotAvatar } from "@/bots/LiveBotAvatar";
import { BotConfigRow } from "@/bots/BotConfigRow";
import { BotMcpSection } from "@/bots/BotMcpSection";
import { BotPermissions } from "@/bots/tools/BotPermissions";
import { BotSecretsSection } from "@/bots/BotSecretsSection";
import { BotSkillsSection } from "@/bots/BotSkillsSection";
import type { BotProvider } from "@/bots/bot-colors";
import { botAnswering, useBotChatStore } from "@/bots/bot-chat-store";
import { BotDefaultProject } from "@/bots/BotDefaultProject";
import { BotDeleteImpact } from "@/bots/BotDeleteImpact";
import { BotMemorySection } from "@/bots/BotMemorySection";
import { HostWebhooks } from "@/bots/HostWebhooks";
import { BotMoveSection } from "@/bots/BotMoveSection";
import { BotModelPicker } from "@/bots/BotModelPicker";
import { ChannelDetails } from "@/bots/ChannelDetails";
import { DetailRow } from "@/bots/DetailSection";
import { EnginePicker } from "@/bots/EnginePicker";
import {
  selectedBotOf,
  selectedChannelOf,
  useBotsStore,
  usesThreadEngine,
  isHostBot,
} from "@/bots/bots-store";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";
import { botTriggers } from "@/ui-copy/bot-triggers";

// The same limit the backend enforces on instructions.
const MAX_INSTRUCTIONS = 24_000;

/** The right panel's details tab: the picked channel's members, or the picked bot's setup, instructions and folder. */
export function BotDetailsPanel({
  onOpenTriggers,
}: {
  onOpenTriggers: () => void;
}) {
  const channel = useBotsStore(selectedChannelOf);
  if (channel) return <ChannelDetails channel={channel} />;
  return <PickedBotDetails onOpenTriggers={onOpenTriggers} />;
}

/** The projects a bot may read and orchestrate, with a way to revoke each grant. */
function BotAccess({ botId }: { botId: string }) {
  const [grants, setGrants] = useState<Grant[] | null>(null);
  const [open, setOpen] = useState(false);
  const text = copy.bots.access;

  useEffect(() => {
    let current = true;
    unwrap(commands.botsGrants(botId))
      .then((found) => {
        if (current) setGrants(found);
      })
      .catch((error: unknown) =>
        toast.error(text.revokeFailed, { description: errorMessage(error) }),
      );
    return () => {
      current = false;
    };
  }, [botId, text.revokeFailed]);

  async function revoke(repoId: string) {
    try {
      setGrants(await unwrap(commands.botsRevokeAccess(botId, repoId)));
    } catch (error) {
      toast.error(text.revokeFailed, { description: errorMessage(error) });
    }
  }

  return (
    <>
      <BotConfigRow
        label={text.projects}
        summary={
          grants === null ? text.loading : text.accessCount(grants.length)
        }
        onClick={() => setOpen(true)}
      />
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>{text.projects}</DialogTitle>
            <DialogDescription>{text.projectHint}</DialogDescription>
          </DialogHeader>
          {grants === null ? (
            <p className="text-ui text-muted-foreground">{text.loading}</p>
          ) : grants.length === 0 ? (
            <p className="rounded-md border border-dashed border-border px-3 py-6 text-center text-ui text-muted-foreground">
              {text.none}
            </p>
          ) : (
            <ul role="list" aria-label={text.projects} className="grid gap-1">
              {grants.map((grant) => (
                <DetailRow
                  key={grant.id}
                  title={grant.name}
                  action={
                    <TooltipIconButton
                      label={text.revokeLabel(grant.name)}
                      onClick={() => void revoke(grant.id)}
                    >
                      <XIcon />
                    </TooltipIconButton>
                  }
                />
              ))}
            </ul>
          )}
          <DialogFooter>
            <Button variant="outline" onClick={() => setOpen(false)}>
              {text.close}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}

/** One approval choice for the bot's tool, command and team actions. */
function BotApproval({ botId }: { botId: string }) {
  const [mode, setMode] = useState<ApprovalMode | null>(null);
  const [saving, setSaving] = useState(false);
  const text = copy.bots.approval;

  useEffect(() => {
    let current = true;
    unwrap(commands.botsApprovalMode(botId))
      .then((found) => {
        if (current) setMode(found);
      })
      .catch((error: unknown) =>
        toast.error(text.loadFailed, { description: errorMessage(error) }),
      );
    return () => {
      current = false;
    };
  }, [botId, text.loadFailed]);

  async function choose(next: ApprovalMode) {
    if (saving || next === mode) return;
    setSaving(true);
    try {
      setMode(await unwrap(commands.botsSetApprovalMode(botId, next)));
    } catch (error) {
      toast.error(text.saveFailed, { description: errorMessage(error) });
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="grid gap-2 border-t border-border/50 pt-3">
      <div className="grid gap-1">
        <p className="text-ui font-medium">{text.title}</p>
        <p className="text-meta text-muted-foreground">{text.hint}</p>
      </div>
      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          variant={mode === "ask" ? "secondary" : "outline"}
          disabled={mode === null || saving}
          aria-pressed={mode === "ask"}
          onClick={() => void choose("ask")}
        >
          {text.ask}
        </Button>
        <Button
          size="sm"
          variant={mode === "autonomous" ? "secondary" : "outline"}
          disabled={mode === null || saving}
          aria-pressed={mode === "autonomous"}
          onClick={() => void choose("autonomous")}
        >
          {text.autonomous}
        </Button>
      </div>
    </div>
  );
}

function PickedBotDetails({ onOpenTriggers }: { onOpenTriggers: () => void }) {
  const bot = useBotsStore(selectedBotOf);
  const botId = bot?.id ?? null;
  // The detail is kept with the id it belongs to, so the panel never shows another bot's detail.
  const [loaded, setLoaded] = useState<{
    id: string;
    detail: BotDetail;
  } | null>(null);
  const detail = loaded && loaded.id === botId ? loaded.detail : null;
  // A bot that is answering cannot be deleted, so the panel says so instead of failing.
  const answering = useBotChatStore((state) =>
    botId ? botAnswering(state, botId) : false,
  );
  const text = copy.bots.details;

  useEffect(() => {
    if (botId === null) return;
    let current = true;
    unwrap(commands.botsGet(botId))
      .then((found) => {
        if (current) setLoaded({ id: botId, detail: found });
      })
      .catch((error: unknown) => {
        if (current)
          toast.error(text.loadFailed, { description: errorMessage(error) });
      });
    return () => {
      current = false;
    };
  }, [botId, text.loadFailed]);

  if (!bot) {
    return (
      <p className="p-4 text-center text-ui text-muted-foreground">
        {copy.bots.chat.pickBot}
      </p>
    );
  }
  if (!detail) return null;

  return (
    <BotDetails
      key={detail.id}
      hostLabel={isHostBot(detail.id) ? (bot.team ?? "") : null}
      detail={detail}
      builtin={bot.builtin ?? false}
      answering={answering}
      onOpenTriggers={onOpenTriggers}
      onSaved={(saved) => setLoaded({ id: saved.id, detail: saved })}
    />
  );
}

function BotDetails({
  hostLabel,
  detail,
  builtin,
  answering,
  onOpenTriggers,
  onSaved,
}: {
  /** The SSH host the bot lives on; null for a bot of this computer. */
  hostLabel: string | null;
  detail: BotDetail;
  /** Lynx's own bot: only its model and what it keeps can change. */
  builtin: boolean;
  answering: boolean;
  onOpenTriggers: () => void;
  onSaved: (saved: BotDetail) => void;
}) {
  const text = copy.bots.details;
  const wizard = copy.bots.wizard;
  const [draft, setDraft] = useState(detail.instructions);
  const [draftName, setDraftName] = useState(detail.name);
  const [draftTitle, setDraftTitle] = useState(detail.title ?? "");
  // The avatar being tried on; null while its dialog is closed.
  const [editingFace, setEditingFace] = useState<BotFace | null>(null);
  const library = useAvatarLibraryStore((state) => state.library);
  const [saving, setSaving] = useState(false);
  const [savingProfile, setSavingProfile] = useState(false);
  const [asking, setAsking] = useState(false);
  const [editingSetup, setEditingSetup] = useState(false);
  const [provider, setProvider] = useState<BotProvider>(
    detail.provider as BotProvider,
  );
  const [model, setModel] = useState("");
  const [team, setTeam] = useState("");
  const [savingSetup, setSavingSetup] = useState(false);
  const providerChangeNoteId = useId();
  const switchingProvider = provider !== detail.provider;
  const threadEngine = useBotsStore((state) =>
    usesThreadEngine(state, detail.id),
  );

  function startEditingSetup() {
    setProvider(detail.provider as BotProvider);
    setModel(detail.model ?? "");
    setTeam(detail.team ?? "");
    setEditingSetup(true);
  }

  async function save() {
    const instructions = draft.trim();
    if (!instructions || saving) return;
    setSaving(true);
    try {
      const saved = await unwrap(
        commands.botsUpdateInstructions(detail.id, instructions),
      );
      onSaved(saved);
      setDraft(saved.instructions);
    } catch (error) {
      toast.error(text.saveFailed, { description: errorMessage(error) });
    } finally {
      setSaving(false);
    }
  }

  async function saveProfile() {
    if (savingProfile) return;
    setSavingProfile(true);
    try {
      const saved = await unwrap(
        commands.botsUpdateProfile(detail.id, {
          name: draftName,
          title: draftTitle.trim() || null,
          face: null,
        }),
      );
      onSaved(saved);
      setDraftName(saved.name);
      setDraftTitle(saved.title ?? "");
    } catch (error) {
      toast.error(text.saveProfileFailed, { description: errorMessage(error) });
    } finally {
      setSavingProfile(false);
    }
  }

  async function saveFace(face: BotFace) {
    try {
      const saved = await unwrap(
        commands.botsUpdateProfile(detail.id, {
          name: detail.name,
          title: detail.title,
          face,
        }),
      );
      onSaved(saved);
      await useBotsStore.getState().load();
      setEditingFace(null);
    } catch (error) {
      toast.error(text.saveProfileFailed, { description: errorMessage(error) });
    }
  }

  async function saveSetup() {
    if (savingSetup) return;
    setSavingSetup(true);
    try {
      const saved = await useBotsStore.getState().updateSetup(detail.id, {
        provider,
        model: model.trim() || null,
        team: team.trim() || null,
      });
      onSaved(saved);
      setEditingSetup(false);
    } catch (error) {
      toast.error(text.saveSetupFailed, { description: errorMessage(error) });
    } finally {
      setSavingSetup(false);
    }
  }

  async function remove() {
    try {
      await useBotsStore.getState().remove(detail.id);
    } catch (error) {
      toast.error(text.deleteFailed, { description: errorMessage(error) });
    }
  }

  const providerName =
    copy.bots.providers[detail.provider as BotProvider] ?? detail.provider;
  return (
    <div className="flex h-full min-h-0 flex-col overflow-y-auto px-3 py-2">
      <div className="grid gap-3 pb-4">
        <div className="flex items-center gap-2">
          <LiveBotAvatar
            name={detail.name}
            seed={detail.id}
            color={detail.color}
            face={detail.face}
          />
          <p className="truncate text-ui font-medium">{detail.name}</p>
        </div>
        {hostLabel !== null && (
          <p className="text-meta text-muted-foreground">
            {text.hostHint(hostLabel)}
          </p>
        )}
        {builtin ? (
          <p className="text-meta text-muted-foreground">
            {copy.bots.lynx.hint}
          </p>
        ) : (
          <>
            <label className="grid gap-1.5 text-meta text-muted-foreground">
              {text.name}
              <Input
                value={draftName}
                maxLength={40}
                aria-label={text.name}
                onChange={(event) => setDraftName(event.target.value)}
              />
            </label>
            <label className="grid gap-1.5 text-meta text-muted-foreground">
              {text.title}
              <Input
                value={draftTitle}
                maxLength={120}
                placeholder={text.titlePlaceholder}
                aria-label={text.title}
                onChange={(event) => setDraftTitle(event.target.value)}
              />
            </label>
            <label className="grid gap-1.5 text-meta text-muted-foreground">
              {text.instructions}
              <Textarea
                value={draft}
                rows={5}
                maxLength={MAX_INSTRUCTIONS}
                aria-label={text.instructions}
                onChange={(event) => setDraft(event.target.value)}
              />
            </label>
            {(draftName.trim() !== detail.name ||
              draftTitle.trim() !== (detail.title ?? "")) && (
              <div className="flex justify-end gap-2">
                <Button
                  variant="outline"
                  size="sm"
                  disabled={savingProfile}
                  onClick={() => {
                    setDraftName(detail.name);
                    setDraftTitle(detail.title ?? "");
                  }}
                >
                  {text.cancel}
                </Button>
                <Button
                  size="sm"
                  disabled={!draftName.trim() || savingProfile}
                  onClick={() => void saveProfile()}
                >
                  {text.save}
                </Button>
              </div>
            )}
            {draft.trim() !== detail.instructions.trim() && (
              <div className="flex justify-end gap-2">
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => setDraft(detail.instructions)}
                >
                  {text.cancel}
                </Button>
                <Button
                  size="sm"
                  disabled={!draft.trim() || saving}
                  onClick={() => void save()}
                >
                  {text.save}
                </Button>
              </div>
            )}
          </>
        )}
      </div>

      {!builtin && (
        <>
          <BotConfigRow
            label={copy.bots.face.title}
            summary={
              faceLook(detail.id, detail.color, detail.face, library).definition
                .name
            }
            onClick={() => setEditingFace(detail.face ?? EMPTY_FACE)}
          />
          <Dialog
            open={editingFace !== null}
            onOpenChange={(open) => !open && setEditingFace(null)}
          >
            <DialogContent className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-3xl">
              <DialogHeader>
                <DialogTitle>{copy.bots.face.title}</DialogTitle>
              </DialogHeader>
              {editingFace && (
                <AvatarStudio
                  name={detail.name}
                  seed={detail.id}
                  color={detail.color}
                  face={editingFace}
                  onChange={setEditingFace}
                />
              )}
              <DialogFooter>
                <Button variant="outline" onClick={() => setEditingFace(null)}>
                  {text.cancel}
                </Button>
                <Button
                  onClick={() => editingFace && void saveFace(editingFace)}
                >
                  {text.save}
                </Button>
              </DialogFooter>
            </DialogContent>
          </Dialog>
        </>
      )}
      <BotConfigRow
        label={text.usage}
        summary={`${providerName} · ${detail.model ?? text.modelDefault}`}
        onClick={startEditingSetup}
      />
      <Dialog open={editingSetup} onOpenChange={setEditingSetup}>
        <DialogContent className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-md">
          <DialogHeader>
            <DialogTitle>{text.usage}</DialogTitle>
            <DialogDescription>{text.usageHint}</DialogDescription>
          </DialogHeader>
          <div className="grid gap-3">
            {hostLabel === null && !builtin && (
              <EnginePicker
                value={provider}
                onChange={(next) => {
                  if (next === provider) return;
                  setProvider(next);
                  setModel("");
                }}
              />
            )}
            <BotModelPicker
              provider={provider}
              value={model}
              onChange={setModel}
            />
            {provider === "chatgpt" && (
              <p className="text-meta text-muted-foreground">
                {text.chatgptCapabilities}
              </p>
            )}
            {switchingProvider && (
              <p
                id={providerChangeNoteId}
                className="rounded-md bg-muted/40 px-2.5 py-2 text-meta text-muted-foreground"
              >
                {text.providerChangeNote}
              </p>
            )}
            {!builtin && (
              <label className="grid gap-1.5 text-meta text-muted-foreground">
                {wizard.name.team}
                <Input
                  value={team}
                  maxLength={24}
                  placeholder={wizard.name.teamPlaceholder}
                  onChange={(event) => setTeam(event.target.value)}
                />
              </label>
            )}
            {threadEngine && <BotApproval botId={detail.id} />}
            <p
              className="truncate text-meta text-muted-foreground"
              title={detail.folder}
            >
              {text.folder}: {detail.folder}
            </p>
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setEditingSetup(false)}>
              {text.cancel}
            </Button>
            <Button
              disabled={savingSetup}
              aria-describedby={
                switchingProvider ? providerChangeNoteId : undefined
              }
              onClick={() => void saveSetup()}
            >
              {text.save}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <BotMemorySection botId={detail.id} />
      {detail.provider === "claude" && !builtin && (
        <BotMoveSection
          botId={detail.id}
          name={detail.name}
          disabled={answering}
        />
      )}
      {hostLabel !== null && <HostWebhooks botId={detail.id} />}
      {!builtin && (
        <div data-bot-trigger-entry>
          <BotConfigRow
            label={botTriggers.title}
            summary={botTriggers.summary}
            onClick={onOpenTriggers}
          />
        </div>
      )}
      <BotSkillsSection botId={detail.id} />
      {hostLabel === null && (
        <BotDefaultProject key={detail.id} botId={detail.id} />
      )}
      {/* A host's bot is let into projects one at a time, whatever answers it. */}
      {(hostLabel !== null || detail.provider === "chatgpt") && (
        <BotAccess botId={detail.id} />
      )}
      <BotMcpSection botId={detail.id} />
      {hostLabel === null && detail.provider === "claude" && (
        <BotSecretsSection botId={detail.id} />
      )}
      {!builtin && <BotPermissions botId={detail.id} />}

      {!builtin && (
        <div className="mt-auto grid gap-2 border-t border-border pt-4">
          {answering && (
            <p className="text-meta text-muted-foreground">{text.deleteBusy}</p>
          )}
          <Button
            variant="destructive"
            size="sm"
            disabled={answering}
            onClick={() => setAsking(true)}
          >
            {text.delete}
          </Button>
        </div>
      )}

      <AlertDialog open={asking} onOpenChange={setAsking}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{text.deleteTitle(detail.name)}</AlertDialogTitle>
            <AlertDialogDescription>
              {hostLabel === null ? text.deleteBody : text.hostDeleteBody}
            </AlertDialogDescription>
            {hostLabel === null && <BotDeleteImpact botId={detail.id} />}
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{text.cancel}</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              onClick={() => void remove()}
            >
              {text.deleteConfirm}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}
