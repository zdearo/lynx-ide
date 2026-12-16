import { useMemo, useState, type FormEvent } from "react";

import type { BrowserInstanceInfo } from "@/bindings";
import { normalizeBrowserAddress } from "@/browser/registry/browser-registry-address";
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
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { SegmentedControl } from "@/components/SegmentedControl";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { errorMessage } from "@/lib/error-message";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";
import { browserHubCopy } from "@/ui-copy/browser-hub";
import { useWorkspaceStore } from "@/workspace/workspace-store";

import {
  DEFAULT_BROWSER_PROFILE_ID,
  TEMPORARY_BROWSER_PROFILE_ID,
  namedProfileProblem,
  worktreeOptions,
  type BrowserProfileChoice,
} from "./browser-hub-model";

const copy = browserHubCopy.browserHub;
const selectClass = "w-full min-w-0 text-ui *:data-[slot=select-value]:min-w-0";
const selectMenuClass = "max-w-(--radix-select-trigger-width)";

type OwnerChoice = "personal" | "workspace" | "bot";

export function BrowserCreateDialog({
  onClose,
  onCreated,
}: {
  onClose: () => void;
  onCreated: (instance: BrowserInstanceInfo) => void;
}) {
  const createInstance = useBrowserRegistry((state) => state.createInstance);
  const repos = useWorkspaceStore((state) => state.repos);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const bots = useBotsStore((state) => state.bots);
  const options = useMemo(
    () => worktreeOptions(repos, worktrees),
    [repos, worktrees],
  );
  const sortedBots = useMemo(
    () => [...(bots ?? [])].sort((a, b) => a.name.localeCompare(b.name)),
    [bots],
  );
  const [ownerKind, setOwnerKind] = useState<OwnerChoice>("personal");
  const [name, setName] = useState("");
  const [worktreePath, setWorktreePath] = useState("");
  const [botId, setBotId] = useState("");
  const [profileChoice, setProfileChoice] =
    useState<BrowserProfileChoice>("default");
  const [namedProfile, setNamedProfile] = useState("");
  const [address, setAddress] = useState("");
  const [allowed, setAllowed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const selectedWorktree = options.find(
    (option) => option.path === worktreePath,
  );
  const selectedBot = sortedBots.find((bot) => bot.id === botId);
  const ownerOptions = [
    { value: "personal" as const, label: copy.owners.personal },
    { value: "workspace" as const, label: copy.owners.workspace },
    { value: "bot" as const, label: copy.owners.bot },
  ];
  const ownerHint =
    ownerKind === "personal"
      ? copy.owners.personalHint
      : ownerKind === "workspace"
        ? copy.owners.workspaceHint
        : copy.owners.botHint;
  const permissionText =
    ownerKind === "workspace"
      ? copy.create.permissionWorkspace(
          selectedWorktree?.label ?? copy.create.worktreePlaceholder,
        )
      : copy.create.permissionBot(
          selectedBot?.name ?? copy.create.botPlaceholder,
        );
  const selectionReady =
    ownerKind === "personal" ||
    (ownerKind === "workspace" && selectedWorktree !== undefined) ||
    (ownerKind === "bot" && selectedBot !== undefined);
  const needsPermission = ownerKind !== "personal";
  const profileProblem =
    profileChoice === "named" ? namedProfileProblem(namedProfile) : null;
  const profileReady = profileChoice !== "named" || profileProblem === null;
  const profileHint =
    profileChoice === "default"
      ? copy.create.profileDefaultHint
      : profileChoice === "temporary"
        ? copy.create.profileTemporaryHint
        : copy.create.profileNamedHint;
  const profileError =
    profileProblem === "empty"
      ? copy.create.profileEmptyNamed
      : profileProblem === "invalid"
        ? copy.create.profileInvalidNamed
        : profileProblem === "reserved"
          ? copy.create.profileReservedNamed
          : null;
  const canSubmit =
    selectionReady && profileReady && (!needsPermission || allowed) && !busy;

  function changeOwner(next: OwnerChoice) {
    setOwnerKind(next);
    setAllowed(false);
    setError(null);
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!canSubmit) {
      if (!selectionReady) {
        setError(
          ownerKind === "workspace"
            ? copy.create.needWorktree
            : copy.create.needBot,
        );
      } else if (!profileReady) {
        setError(profileError ?? copy.create.profileInvalidNamed);
      } else if (needsPermission && !allowed) {
        setError(copy.create.needPermission);
      }
      return;
    }
    setBusy(true);
    setError(null);
    try {
      let url: string | undefined;
      if (address.trim() !== "") {
        try {
          url = normalizeBrowserAddress(address);
        } catch (failure) {
          setError(
            failure instanceof Error
              ? failure.message
              : copy.create.invalidAddress,
          );
          return;
        }
      }
      const owner: BrowserInstanceInfo["owner"] =
        ownerKind === "personal"
          ? { kind: "personal" }
          : ownerKind === "workspace"
            ? { kind: "workspace", worktreePath }
            : { kind: "bot", id: botId };
      const profileId =
        profileChoice === "temporary"
          ? TEMPORARY_BROWSER_PROFILE_ID
          : profileChoice === "named"
            ? namedProfile.trim()
            : DEFAULT_BROWSER_PROFILE_ID;
      const title = name.trim();
      const created = await createInstance(
        owner,
        title === "" ? undefined : title,
        profileId,
        url,
      );
      if (created === null) {
        setError(useBrowserRegistry.getState().error ?? copy.create.failed);
        return;
      }
      onCreated(created);
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent className="sm:max-w-lg">
        <form onSubmit={(event) => void submit(event)} className="grid gap-4">
          <DialogHeader>
            <DialogTitle>{copy.create.title}</DialogTitle>
            <DialogDescription>{copy.create.description}</DialogDescription>
          </DialogHeader>

          <div className="grid gap-1.5">
            <Label htmlFor="browser-create-name">{copy.create.nameLabel}</Label>
            <Input
              id="browser-create-name"
              value={name}
              maxLength={200}
              autoComplete="off"
              autoFocus
              placeholder={copy.create.namePlaceholder}
              onChange={(event) => {
                setName(event.target.value);
                setError(null);
              }}
            />
          </div>

          <div className="grid gap-1.5">
            <Label id="browser-create-owner-label">
              {copy.create.ownerLabel}
            </Label>
            <div aria-labelledby="browser-create-owner-label">
              <SegmentedControl
                label={copy.owners.label}
                options={ownerOptions}
                value={ownerKind}
                onChange={changeOwner}
              />
            </div>
            <p className="text-meta text-muted-foreground">{ownerHint}</p>
          </div>

          {ownerKind === "workspace" && (
            <div className="grid gap-1.5">
              <Label htmlFor="browser-create-worktree">
                {copy.create.worktreeLabel}
              </Label>
              {options.length === 0 ? (
                <p className="text-nested text-muted-foreground">
                  {copy.create.noWorktrees}
                </p>
              ) : (
                <Select
                  value={selectedWorktree?.path ?? ""}
                  onValueChange={(path) => {
                    setWorktreePath(path);
                    setAllowed(false);
                    setError(null);
                  }}
                >
                  <SelectTrigger
                    id="browser-create-worktree"
                    title={selectedWorktree?.label}
                    className={selectClass}
                  >
                    <SelectValue
                      placeholder={copy.create.worktreePlaceholder}
                    />
                  </SelectTrigger>
                  <SelectContent
                    position="popper"
                    align="start"
                    className={selectMenuClass}
                  >
                    {options.map((option) => (
                      <SelectItem
                        key={option.path}
                        value={option.path}
                        title={option.label}
                        className="[&>span:last-child]:min-w-0"
                      >
                        <span className="min-w-0 truncate">{option.label}</span>
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            </div>
          )}

          {ownerKind === "bot" && (
            <div className="grid gap-1.5">
              <Label htmlFor="browser-create-bot">{copy.create.botLabel}</Label>
              {sortedBots.length === 0 ? (
                <p className="text-nested text-muted-foreground">
                  {copy.create.noBots}
                </p>
              ) : (
                <Select
                  value={selectedBot?.id ?? ""}
                  onValueChange={(id) => {
                    setBotId(id);
                    setAllowed(false);
                    setError(null);
                  }}
                >
                  <SelectTrigger
                    id="browser-create-bot"
                    title={selectedBot?.name}
                    className={selectClass}
                  >
                    <SelectValue placeholder={copy.create.botPlaceholder} />
                  </SelectTrigger>
                  <SelectContent
                    position="popper"
                    align="start"
                    className={selectMenuClass}
                  >
                    {sortedBots.map((bot) => (
                      <SelectItem key={bot.id} value={bot.id} title={bot.name}>
                        <span className="min-w-0 truncate">{bot.name}</span>
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            </div>
          )}

          {ownerKind !== "personal" && (
            <div className="grid gap-2 rounded-md border border-hairline bg-muted/25 p-3">
              <p className="text-nested text-foreground">{permissionText}</p>
              <label className="flex items-start gap-2 text-meta text-muted-foreground">
                <Switch
                  size="sm"
                  aria-label={copy.create.permissionConfirm}
                  checked={allowed}
                  onCheckedChange={(checked) => {
                    setAllowed(checked);
                    setError(null);
                  }}
                />
                <span>{copy.create.permissionConfirm}</span>
              </label>
            </div>
          )}

          <div className="grid gap-1.5">
            <Label htmlFor="browser-create-profile">
              {copy.create.profileLabel}
            </Label>
            <Select
              value={profileChoice}
              onValueChange={(choice) => {
                if (
                  choice === "default" ||
                  choice === "temporary" ||
                  choice === "named"
                ) {
                  setProfileChoice(choice);
                  setError(null);
                }
              }}
            >
              <SelectTrigger
                id="browser-create-profile"
                className={selectClass}
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent
                position="popper"
                align="start"
                className={selectMenuClass}
              >
                <SelectItem value="default">
                  {copy.create.profileDefault}
                </SelectItem>
                <SelectItem value="temporary">
                  {copy.create.profileTemporary}
                </SelectItem>
                <SelectItem value="named">
                  {copy.create.profileNamed}
                </SelectItem>
              </SelectContent>
            </Select>
            <p className="text-meta text-muted-foreground">{profileHint}</p>
            {profileChoice === "named" && (
              <div className="grid gap-1.5">
                <Label htmlFor="browser-create-profile-id">
                  {copy.create.profileNamedLabel}
                </Label>
                <Input
                  id="browser-create-profile-id"
                  value={namedProfile}
                  maxLength={64}
                  autoComplete="off"
                  spellCheck={false}
                  placeholder={copy.create.profileNamedPlaceholder}
                  aria-invalid={profileProblem !== null}
                  onChange={(event) => {
                    setNamedProfile(event.target.value);
                    setError(null);
                  }}
                />
                {profileError !== null && (
                  <p
                    role="alert"
                    className={
                      profileProblem === "empty"
                        ? "text-meta text-muted-foreground"
                        : "text-meta text-destructive"
                    }
                  >
                    {profileError}
                  </p>
                )}
              </div>
            )}
          </div>

          <div className="grid gap-1.5">
            <Label htmlFor="browser-create-address">
              {copy.create.addressLabel}
            </Label>
            <Input
              id="browser-create-address"
              value={address}
              autoComplete="off"
              placeholder={copy.create.addressPlaceholder}
              spellCheck={false}
              onChange={(event) => {
                setAddress(event.target.value);
                setError(null);
              }}
            />
          </div>

          {error !== null && (
            <p role="alert" className="text-meta text-destructive">
              {error}
            </p>
          )}

          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={onClose}
            >
              {copy.create.cancel}
            </Button>
            <Button type="submit" disabled={!canSubmit}>
              {busy ? copy.create.submitting : copy.create.submit}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
