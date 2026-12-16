import { useEffect, useRef, useState, type FormEvent } from "react";
import { toast } from "sonner";

import type { RolePicker, RoleProfile } from "@/bindings";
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
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage } from "@/lib/error-message";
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
  const [profile, setProfile] = useState<RoleProfile>();
  const [roleId, setRoleId] = useState("");
  const [body, setBody] = useState("");
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(supported);
  const [error, setError] = useState("");
  const readSeq = useRef(0);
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
        setSelected(result.selected ?? NONE);
        if (!result.selected) return;
        if (!result.profiles.includes(result.selected)) {
          setError(text.missing);
          return;
        }
        const value = await teamBackend.readRoleProfile(id, result.selected);
        if (active) {
          setProfile(value);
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
    setRoleId("");
    setProfile(undefined);
    setBody("");
    setError("");
    if (value === NONE || value === NEW) return;
    setLoading(true);
    try {
      const next = await teamBackend.readRoleProfile(id, value);
      if (readSeq.current !== seq) return;
      setProfile(next);
      setBody(next.instructions);
    } catch (failure) {
      if (readSeq.current === seq) setError(errorMessage(failure));
    } finally {
      if (readSeq.current === seq) setLoading(false);
    }
  }

  const willUseRole = supported && selected !== NONE;
  const slug = selected === NEW ? roleId.trim() : selected;
  const valid =
    !willUseRole ||
    (/^[a-z][a-z0-9-]{0,47}$/.test(slug) &&
      Boolean(body.trim()) &&
      new TextEncoder().encode(body).byteLength <= 8000 &&
      (selected === NEW || Boolean(profile)));
  const changed =
    profile &&
    picker?.selected === profile.id &&
    profile.revision !== picker.approvedRevision;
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
          const selectedProfile =
            profile?.instructions === body
              ? profile
              : await teamBackend.saveRoleProfile(
                  id,
                  slug,
                  body,
                  profile?.revision ?? null,
                );
          setProfile(selectedProfile);
          setSelected(selectedProfile.id);
          setPicker((previous) =>
            previous
              ? {
                  ...previous,
                  profiles: [
                    ...new Set([...previous.profiles, selectedProfile.id]),
                  ].sort(),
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

  return (
    <Dialog
      open
      onOpenChange={(next) => {
        if (!next && !busy) close();
      }}
    >
      <DialogContent
        className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-md"
        showCloseButton={!busy}
      >
        <DialogHeader>
          <DialogTitle>{text.title}</DialogTitle>
          <DialogDescription>{label}</DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="grid min-w-0 gap-4">
          <div className="grid gap-2">
            <Label htmlFor="team-agent-name">{text.name}</Label>
            <Input
              id="team-agent-name"
              maxLength={40}
              placeholder={fallback}
              disabled={busy}
              value={name}
              onChange={(event) => setName(event.target.value)}
            />
          </div>
          <div className="grid min-w-0 gap-2">
            {supported ? (
              <>
                <Label htmlFor="team-agent-role">{text.role}</Label>
                <Select
                  value={selected}
                  onValueChange={(item) => void choose(item)}
                  disabled={!picker || loading || busy}
                >
                  <SelectTrigger id="team-agent-role" className="w-full">
                    <SelectValue placeholder={text.none} />
                  </SelectTrigger>
                  <SelectContent position="popper">
                    <SelectItem value={NONE}>{text.none}</SelectItem>
                    {[
                      ...new Set([
                        ...(picker?.profiles ?? []),
                        ...(picker?.selected ? [picker.selected] : []),
                      ]),
                    ].map((item) => (
                      <SelectItem key={item} value={item}>
                        {item}
                      </SelectItem>
                    ))}
                    <SelectItem value={NEW}>{text.newRole}</SelectItem>
                  </SelectContent>
                </Select>
                <p className="text-nested text-muted-foreground">{text.hint}</p>
                {loading && (
                  <p
                    role="status"
                    className="text-nested text-muted-foreground"
                  >
                    {text.loading}
                  </p>
                )}
                {error && (
                  <p role="alert" className="text-nested text-muted-foreground">
                    {error}
                  </p>
                )}
                {changed && (
                  <p
                    role="status"
                    className="text-nested text-muted-foreground"
                  >
                    {text.changed}
                  </p>
                )}
                {willUseRole && !loading && (selected === NEW || profile) && (
                  <div className="grid min-w-0 gap-2 rounded-lg border border-hairline p-3">
                    {selected === NEW && (
                      <>
                        <Label htmlFor="team-role-id">{text.roleId}</Label>
                        <Input
                          id="team-role-id"
                          value={roleId}
                          placeholder={text.roleIdPlaceholder}
                          maxLength={48}
                          disabled={busy}
                          onChange={(event) => setRoleId(event.target.value)}
                        />
                      </>
                    )}
                    <Label htmlFor="team-role-instructions">
                      {text.instructions}
                    </Label>
                    <Textarea
                      id="team-role-instructions"
                      value={body}
                      maxLength={8000}
                      placeholder={text.example}
                      disabled={busy}
                      onChange={(event) => setBody(event.target.value)}
                      className="min-h-24 max-h-[26vh]"
                    />
                    {slug && (
                      <code className="truncate text-meta text-muted-foreground">
                        {text.rolePath(slug)}
                      </code>
                    )}
                    {profile && body !== profile.instructions && (
                      <p className="text-nested text-muted-foreground">
                        {text.editHint}
                      </p>
                    )}
                  </div>
                )}
              </>
            ) : (
              <p className="text-nested text-muted-foreground">
                {text.unavailable}
              </p>
            )}
            <p className="text-nested text-muted-foreground">{text.noteHint}</p>
          </div>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={close}
            >
              {copy.team.add.cancel}
            </Button>
            <Button type="submit" disabled={!saveEnabled}>
              {needsStart ? text.start : text.save}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
