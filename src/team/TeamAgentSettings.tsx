import { useEffect, useRef, useState, type FormEvent } from "react";
import { toast } from "sonner";
import {
  CheckIcon,
  CircleIcon,
  PlusIcon,
  TagIcon,
  GlobeIcon,
  FolderSimpleIcon,
} from "@phosphor-icons/react";
import { RadioGroup } from "radix-ui";

import type { RolePicker, RoleScope, TeamRoleProfile } from "@/bindings";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { nextAgentName } from "@/team/agent-options";
import { teamBackend } from "@/team/team-backend";
import type { TeamAgent } from "@/team/team-fixtures";
import { agentNameOf, useTeamMembers, useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

const text = copy.team.agentSettings;
const NONE = ":none";
const NEW = ":new";

export function TeamAgentSettings() {
  const editing = useTeamStore((state) => state.editingAgentId);
  const member = useTeamMembers().find(({ id }) => id === editing);
  return member?.kind === "agent" && member.harness ? (
    <Settings
      key={member.id}
      member={member}
      label={agentNameOf(member.harness)}
    />
  ) : null;
}

function Settings({ member, label }: { member: TeamAgent; label: string }) {
  const { id } = member;
  const supported = member.harness === "claude";
  const needsStart = !member.sessionId;
  const members = useTeamMembers();
  const fallback = nextAgentName(
    label,
    members.filter((item) => item.id !== id),
  );
  const [name, setName] = useState(member.role);
  const [picker, setPicker] = useState<RolePicker>();
  const [selected, setSelected] = useState(NONE);
  const [profile, setProfile] = useState<TeamRoleProfile>();
  const [roleName, setRoleName] = useState("");
  const [scope, setScope] = useState<RoleScope>("project");
  const [body, setBody] = useState("");
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(supported);
  const [error, setError] = useState("");
  const readSeq = useRef(0);
  const nameInput = useRef<HTMLInputElement>(null);
  const close = () => {
    if (useTeamStore.getState().editingAgentId === id)
      useTeamStore.setState({ editingAgentId: null });
  };

  useEffect(() => {
    if (!supported) return;
    let active = true;
    void (async () => {
      try {
        const result = await teamBackend.roleProfiles(id);
        if (!active) return;
        setPicker(result);
        setScope(result.projectAvailable ? "project" : "global");
        setSelected(result.selected ?? NONE);
        if (!result.selected) return;
        if (!result.profiles.some(({ id }) => id === result.selected)) {
          setError(text.missing);
          return;
        }
        const value = await teamBackend.readRoleProfile(id, result.selected);
        if (active) {
          setProfile(value);
          setRoleName(value.name);
          setBody(value.instructions);
        }
      } catch (failure) {
        if (active) setError(errorMessage(failure));
      } finally {
        if (active) setLoading(false);
      }
    })();
    return () => {
      active = false;
      readSeq.current += 1;
    };
  }, [id, supported]);

  async function choose(value: string) {
    const seq = ++readSeq.current;
    setSelected(value);
    setRoleName("");
    setScope(picker?.projectAvailable ? "project" : "global");
    setProfile(undefined);
    setBody("");
    setError("");
    if (value === NONE || value === NEW) return;
    setLoading(true);
    try {
      const next = await teamBackend.readRoleProfile(id, value);
      if (readSeq.current !== seq) return;
      setProfile(next);
      setRoleName(next.name);
      setBody(next.instructions);
    } catch (failure) {
      if (readSeq.current === seq) setError(errorMessage(failure));
    } finally {
      if (readSeq.current === seq) setLoading(false);
    }
  }

  const willUseRole = supported && selected !== NONE;
  const needsRoleName =
    selected === NEW || (profile && profile.scope !== "worktree");
  const tooLong = new TextEncoder().encode(body).byteLength > 8000;
  const valid =
    !willUseRole ||
    (Boolean(body.trim()) &&
      !tooLong &&
      (!needsRoleName || Boolean(roleName.trim())) &&
      (selected === NEW || Boolean(profile)));
  const changed =
    profile &&
    picker?.selected === profile.id &&
    profile.revision !== picker.approvedRevision;
  const approvalNeeded =
    changed ||
    (profile?.scope === "worktree" && picker?.selected !== profile.id);
  const saveEnabled = !busy && !loading && valid;

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!saveEnabled) return;
    setBusy(true);
    try {
      if (supported && picker) {
        if (!willUseRole) {
          if (picker?.selected)
            await teamBackend.useRoleProfile(id, null, null);
        } else {
          const selectedProfile = !profile
            ? await teamBackend.saveRoleProfile(id, {
                kind: "create",
                scope,
                name: roleName.trim(),
                instructions: body,
              })
            : profile.instructions !== body || profile.name !== roleName.trim()
              ? await teamBackend.saveRoleProfile(id, {
                  kind: "update",
                  id: profile.id,
                  name: roleName.trim(),
                  instructions: body,
                  expected: profile.editVersion,
                })
              : profile;
          setProfile(selectedProfile);
          setRoleName(selectedProfile.name);
          setSelected(selectedProfile.id);
          const {
            id: roleId,
            name: displayName,
            scope: savedScope,
          } = selectedProfile;
          setPicker((previous) =>
            previous
              ? {
                  ...previous,
                  profiles: [
                    ...previous.profiles.filter((role) => role.id !== roleId),
                    { id: roleId, name: displayName, scope: savedScope },
                  ].sort((a, b) => a.name.localeCompare(b.name)),
                }
              : previous,
          );
          await teamBackend.useRoleProfile(
            id,
            selectedProfile.id,
            selectedProfile.revision,
          );
        }
      }
      const next = name.trim() || fallback;
      if (next !== member.role) await teamBackend.setRole(id, next);
      if (needsStart && !(await useTeamStore.getState().reviveMember(id)))
        return;
      close();
    } catch (failure) {
      toast.error(errorMessage(failure));
    } finally {
      await useTeamStore.getState().load();
      setBusy(false);
    }
  }

  const scopes = ["global", "project", "worktree"] as const;
  const missingSelection =
    picker?.selected &&
    !picker.profiles.some(({ id }) => id === picker.selected);
  return (
    <Dialog
      open
      onOpenChange={(next) => {
        if (!next && !busy) close();
      }}
    >
      <DialogContent
        className={cn(
          "grid max-h-[calc(100dvh-2rem)] grid-rows-[auto_minmax(0,1fr)] gap-0 overflow-hidden p-0",
          supported ? "sm:max-w-[42rem]" : "sm:max-w-md",
        )}
        onOpenAutoFocus={(event) => {
          if (nameInput.current) {
            event.preventDefault();
            nameInput.current.focus();
          }
        }}
        showCloseButton={!busy}
      >
        <DialogHeader className="items-center gap-1.5 border-b border-hairline px-10 py-4 text-center">
          <DialogTitle>{text.title}</DialogTitle>
          <DialogDescription className="flex items-center gap-1.5 text-nested">
            <AgentBrandIcon harness={member.harness} className="size-3.5" />
            {label}
          </DialogDescription>
        </DialogHeader>

        <form
          onSubmit={submit}
          className="grid min-h-0 grid-rows-[minmax(0,1fr)_auto]"
        >
          <div
            className={cn(
              "grid min-h-0 min-w-0 overflow-y-auto",
              supported && "sm:grid-cols-[11rem_minmax(0,1fr)]",
            )}
          >
            {supported && (
              <div className="flex min-w-0 flex-col gap-2 border-b border-hairline bg-sidebar px-3 py-3.5 sm:border-r sm:border-b-0">
                <p
                  id="team-agent-role"
                  className="px-1.5 text-meta font-medium text-muted-foreground"
                >
                  {text.role}
                </p>
                <RadioGroup.Root
                  aria-labelledby="team-agent-role"
                  value={selected}
                  onValueChange={(item) => void choose(item)}
                  disabled={!picker || loading || busy}
                  className="grid max-h-40 min-w-0 gap-1 overflow-y-auto p-0.5 sm:max-h-72"
                >
                  <RoleOption value={NONE} label={text.none} />
                  {scopes.map((scope) => {
                    const roles = picker?.profiles.filter(
                      (role) => role.scope === scope,
                    );
                    if (!roles?.length) return null;
                    return (
                      <div
                        key={scope}
                        role="group"
                        aria-label={text[scope]}
                        className="grid min-w-0 gap-0.5 pt-2"
                      >
                        <p className="px-1.5 pb-0.5 text-meta text-muted-foreground">
                          {text[scope]}
                        </p>
                        {roles.map((role) => (
                          <RoleOption
                            key={role.id}
                            value={role.id}
                            label={role.name}
                          />
                        ))}
                      </div>
                    );
                  })}
                  {missingSelection && picker?.selected && (
                    <RoleOption
                      value={picker.selected}
                      label={text.missingRole}
                    />
                  )}
                  <RoleOption value={NEW} label={text.newRole} />
                </RadioGroup.Root>
              </div>
            )}

            <div className="flex min-w-0 flex-col gap-4 px-5 py-4">
              <div className="grid gap-1.5">
                <Label
                  htmlFor="team-agent-name"
                  className="text-nested text-muted-foreground"
                >
                  {text.name}
                </Label>
                <Input
                  ref={nameInput}
                  id="team-agent-name"
                  maxLength={40}
                  placeholder={fallback}
                  disabled={busy}
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                />
              </div>

              {supported ? (
                <div className="grid min-w-0 gap-3">
                  {loading && (
                    <p
                      role="status"
                      className="text-nested text-muted-foreground"
                    >
                      {text.loading}
                    </p>
                  )}
                  {error && (
                    <p
                      role="alert"
                      className="text-nested text-muted-foreground"
                    >
                      {error}
                    </p>
                  )}
                  {changed && (
                    <p
                      role="status"
                      className="rounded-md border border-hairline bg-muted/35 px-2.5 py-2 text-nested"
                    >
                      {text.changed}
                    </p>
                  )}
                  {willUseRole && !loading && (selected === NEW || profile) && (
                    <>
                      {needsRoleName && (
                        <div className="grid gap-1.5">
                          <Label
                            htmlFor="team-role-name"
                            className="text-nested text-muted-foreground"
                          >
                            {text.roleName}
                          </Label>
                          <Input
                            id="team-role-name"
                            value={roleName}
                            placeholder={text.roleNamePlaceholder}
                            maxLength={60}
                            disabled={busy}
                            onChange={(event) =>
                              setRoleName(event.target.value)
                            }
                          />
                        </div>
                      )}
                      {selected === NEW && (
                        <div className="grid gap-1.5">
                          <p
                            id="team-role-scope"
                            className="text-nested text-muted-foreground"
                          >
                            {text.scope}
                          </p>
                          <RadioGroup.Root
                            aria-labelledby="team-role-scope"
                            value={scope}
                            onValueChange={(next) => {
                              if (next === "global" || next === "project")
                                setScope(next);
                            }}
                            disabled={busy}
                            className="grid grid-cols-2 gap-2"
                          >
                            <RoleOption
                              value="global"
                              label={text.global}
                              icon={GlobeIcon}
                            />
                            <RoleOption
                              value="project"
                              label={text.project}
                              icon={FolderSimpleIcon}
                              disabled={!picker?.projectAvailable}
                            />
                          </RadioGroup.Root>
                        </div>
                      )}
                      <div className="grid min-w-0 gap-1.5">
                        <Label
                          htmlFor="team-role-instructions"
                          className="text-nested text-muted-foreground"
                        >
                          {text.instructions}
                        </Label>
                        <Textarea
                          id="team-role-instructions"
                          value={body}
                          maxLength={8000}
                          placeholder={text.example}
                          disabled={busy}
                          onChange={(event) => setBody(event.target.value)}
                          className="min-h-32 max-h-[34vh]"
                        />
                        {tooLong && (
                          <p
                            role="alert"
                            className="text-nested text-destructive"
                          >
                            {text.tooLong}
                          </p>
                        )}
                      </div>
                    </>
                  )}
                </div>
              ) : (
                <p className="text-nested text-muted-foreground">
                  {text.unavailable}
                </p>
              )}
            </div>
          </div>

          <DialogFooter className="m-0 flex-row justify-center px-5 py-3 sm:justify-end">
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={close}
            >
              {copy.team.add.cancel}
            </Button>
            <Button type="submit" disabled={!saveEnabled}>
              {approvalNeeded
                ? needsStart
                  ? text.approveStart
                  : text.approve
                : needsStart
                  ? text.start
                  : text.save}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function RoleOption({
  value,
  label,
  icon,
  disabled,
}: {
  value: string;
  label: string;
  icon?: typeof TagIcon;
  disabled?: boolean;
}) {
  const Icon =
    icon ?? (value === NEW ? PlusIcon : value === NONE ? CircleIcon : TagIcon);
  return (
    <RadioGroup.Item
      value={value}
      type="button"
      title={label}
      disabled={disabled}
      className={cn(
        "flex min-h-8 min-w-0 items-center gap-2 rounded-md border border-transparent px-1.5 text-left text-nested outline-none transition-colors hover:bg-muted/65 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-55",
        "aria-checked:border-hairline aria-checked:bg-muted/65 aria-checked:text-foreground",
        value === NEW && "text-muted-foreground",
      )}
    >
      <span className="flex size-5 shrink-0 items-center justify-center rounded-sm bg-background/55 text-muted-foreground">
        <Icon aria-hidden className="size-3.5" />
      </span>
      <span className="min-w-0 flex-1 truncate">{label}</span>
      <RadioGroup.Indicator asChild>
        <CheckIcon aria-hidden className="size-3.5 shrink-0 text-foreground" />
      </RadioGroup.Indicator>
    </RadioGroup.Item>
  );
}
