import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  FolderSimpleIcon,
  GlobeIcon,
  PencilSimpleIcon,
  PlusIcon,
  TagIcon,
} from "@phosphor-icons/react";

import {
  commands,
  type Repo,
  type RoleSummary,
  type TeamRoleProfile,
} from "@/bindings";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { isSshWorktreeKey } from "@/remote/worktree-key";
import { RoleFields } from "@/team/RoleFields";
import { roleBodyTooLong } from "@/team/role-draft";
import { copy } from "@/ui-copy";
import { useSelectedWorktree } from "@/workspace/worktrees/use-selected-worktree";

const text = copy.settings.roleCatalog;

type Loaded<T> = { value: T; error?: never } | { value?: never; error: string };

export function RoleSettings() {
  const current = useSelectedWorktree();
  const [available, setAvailable] = useState<Loaded<Repo[]>>();
  const [attempt, retry] = useState(0);
  const [projectId, setProject] = useState<string>();

  useEffect(() => {
    let active = true;
    void unwrap(commands.listRepos()).then(
      (repos) => {
        if (active)
          setAvailable({
            value: repos
              .filter((repo) => !repo.missing)
              .sort((a, b) => a.name.localeCompare(b.name)),
          });
      },
      (failure: unknown) => {
        if (active) setAvailable({ error: errorMessage(failure) });
      },
    );
    return () => {
      active = false;
    };
  }, [attempt]);

  const selected = available?.value?.find(
    (repo) => repo.id === (projectId ?? current?.repo.id),
  );

  return (
    <div className="grid min-w-0 gap-6">
      <RoleSection project={null} />
      <section aria-labelledby="roles-project" className="grid min-w-0 gap-2.5">
        <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
          <h3
            id="roles-project"
            className="flex items-center gap-2 text-ui font-semibold"
          >
            <FolderSimpleIcon
              aria-hidden
              className="size-4 text-muted-foreground"
            />
            {text.project}
          </h3>
          <Select
            value={selected?.id ?? ""}
            onValueChange={setProject}
            disabled={!available?.value?.length}
          >
            <SelectTrigger
              aria-label={text.project}
              className="w-56 max-w-full"
              size="sm"
            >
              <SelectValue placeholder={text.chooseProject} />
            </SelectTrigger>
            <SelectContent position="popper" align="end">
              {available?.value?.map((repo) => (
                <SelectItem value={repo.id} key={repo.id} title={repo.path}>
                  {projectName(repo)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        {selected ? (
          <RoleSection key={selected.id} project={selected} />
        ) : (
          <div className="rounded-lg border border-hairline bg-sidebar px-4 py-3">
            {available?.error ? (
              <LoadError
                error={available.error}
                retry={() => {
                  setAvailable(undefined);
                  retry((n) => n + 1);
                }}
              />
            ) : (
              <p
                role={!available ? "status" : undefined}
                className="text-nested text-muted-foreground"
              >
                {!available
                  ? text.loading
                  : available.value?.length
                    ? text.pickProject
                    : text.noProjects}
              </p>
            )}
          </div>
        )}
      </section>
    </div>
  );
}

function projectName(repo: Repo) {
  return isSshWorktreeKey(repo.path) ? text.remoteName(repo.name) : repo.name;
}

function RoleSection({ project }: { project: Repo | null }) {
  const id = project?.id ?? null;
  const [data, setData] = useState<Loaded<RoleSummary[]>>();
  const [attempt, retry] = useState(0);
  const [editor, setEditor] = useState<{ roleId: string | null }>();
  const returnFocus = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    let active = true;
    void unwrap(commands.listRoleCatalog(id)).then(
      (value) => {
        if (active) setData({ value });
      },
      (failure: unknown) => {
        if (active) setData({ error: errorMessage(failure) });
      },
    );
    return () => {
      active = false;
    };
  }, [attempt, id]);

  function save(role: TeamRoleProfile) {
    setData(({ value } = { value: [] }) => ({
      value: [
        ...(value ?? []).filter(({ id }) => id !== role.id),
        { id: role.id, name: role.name, scope: role.scope },
      ].sort((a, b) => a.name.localeCompare(b.name)),
    }));
    setEditor(undefined);
  }

  function open(element: HTMLButtonElement, roleId: string | null) {
    returnFocus.current = element;
    setEditor({ roleId });
  }

  return (
    <div
      className="grid min-w-0 gap-2"
      role="region"
      aria-label={project ? text.projectRoles : text.globalRoles}
    >
      {!project && (
        <h3
          id="settings-agent-roles"
          tabIndex={-1}
          className="flex items-center gap-2 text-ui font-semibold outline-none"
        >
          <GlobeIcon aria-hidden className="size-4 text-muted-foreground" />
          {text.global}
        </h3>
      )}
      <div className="min-w-0 divide-y divide-hairline rounded-lg border border-hairline bg-sidebar">
        {!data && (
          <p
            role="status"
            className="px-4 py-3 text-nested text-muted-foreground"
          >
            {text.loading}
          </p>
        )}
        {data?.error && (
          <div className="px-4 py-3">
            <LoadError
              error={data.error}
              retry={() => {
                setData(undefined);
                retry((n) => n + 1);
              }}
            />
          </div>
        )}
        {data?.value && (
          <>
            {data.value.length ? (
              <ul className="divide-y divide-hairline">
                {data.value.map((role) => (
                  <li key={role.id}>
                    <Button
                      type="button"
                      variant="ghost"
                      className="h-auto min-h-11 w-full justify-start gap-3 rounded-none px-4 text-left font-normal"
                      aria-label={text.editNamed(role.name)}
                      onClick={(event) => open(event.currentTarget, role.id)}
                    >
                      <span className="grid size-6 shrink-0 place-items-center rounded-md border border-hairline bg-background text-muted-foreground">
                        <TagIcon aria-hidden className="size-3.5" />
                      </span>
                      <span className="min-w-0 flex-1 truncate">
                        {role.name}
                      </span>
                      <PencilSimpleIcon
                        aria-hidden
                        className="text-muted-foreground"
                      />
                    </Button>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="px-4 py-3 text-nested text-muted-foreground">
                {project ? text.noProjectRoles : text.noGlobalRoles}
              </p>
            )}
            <div className="px-3 py-1.5">
              <Button
                variant="ghost"
                size="sm"
                type="button"
                onClick={(event) => open(event.currentTarget, null)}
              >
                <PlusIcon aria-hidden />
                {text.newRole}
              </Button>
            </div>
          </>
        )}
      </div>
      {editor && (
        <RoleEditor
          project={project}
          roleId={editor.roleId}
          save={save}
          close={() => setEditor(undefined)}
          restoreFocus={() => {
            if (returnFocus.current?.isConnected) returnFocus.current.focus();
          }}
        />
      )}
    </div>
  );
}

function RoleEditor({
  project,
  roleId,
  save,
  close,
  restoreFocus,
}: {
  project: Repo | null;
  roleId: string | null;
  save: (role: TeamRoleProfile) => void;
  close: () => void;
  restoreFocus: () => void;
}) {
  const [profile, setProfile] = useState<TeamRoleProfile>();
  const [name, setName] = useState("");
  const [body, setBody] = useState("");
  const [loading, setLoading] = useState(!!roleId);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const id = project?.id ?? null;

  useEffect(() => {
    if (!roleId) return;
    let active = true;
    void unwrap(commands.readCatalogRole(id, roleId))
      .then(
        (current) => {
          if (!active) return;
          setProfile(current);
          setName(current.name);
          setBody(current.instructions);
        },
        (failure: unknown) => {
          if (active) setError(errorMessage(failure));
        },
      )
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [id, roleId]);

  const valid =
    !busy &&
    !loading &&
    (!roleId || !!profile) &&
    !!name.trim() &&
    !!body.trim() &&
    !roleBodyTooLong(body);
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!valid) return;
    const savedName = name.trim();
    if (profile?.name === savedName && profile.instructions === body) {
      close();
      return;
    }
    setBusy(true);
    setError("");
    try {
      save(
        await unwrap(
          commands.saveCatalogRole(
            id,
            profile
              ? {
                  kind: "update",
                  id: profile.id,
                  name: savedName,
                  instructions: body,
                  expected: profile.editVersion,
                }
              : {
                  kind: "create",
                  scope: project ? "project" : "global",
                  name: savedName,
                  instructions: body,
                },
          ),
        ),
      );
    } catch (failure) {
      setError(errorMessage(failure));
      setBusy(false);
    }
  }

  return (
    <Dialog open onOpenChange={(next) => !next && !busy && close()}>
      <DialogContent
        showCloseButton={!busy}
        className="max-h-[calc(100dvh-2rem)] gap-0 overflow-y-auto p-0 sm:max-w-lg"
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          restoreFocus();
        }}
      >
        <DialogHeader className="items-center gap-1.5 border-b border-hairline px-10 py-4 text-center">
          <DialogTitle>{roleId ? text.editRole : text.newRole}</DialogTitle>
          <DialogDescription className="text-nested">
            {project ? projectName(project) : text.global}
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit}>
          <div className="grid min-w-0 gap-4 px-5 py-4">
            {loading && (
              <p role="status" className="text-nested text-muted-foreground">
                {text.loading}
              </p>
            )}
            {(!roleId || profile) && (
              <RoleFields
                name={{ value: name, onChange: setName }}
                body={{ value: body, onChange: setBody }}
                disabled={busy}
              />
            )}
            {error && (
              <p role="alert" className="text-nested text-destructive">
                {error}
              </p>
            )}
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
            <Button type="submit" disabled={!valid}>
              {copy.team.agentSettings.save}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function LoadError({ error, retry }: { error: string; retry: () => void }) {
  return (
    <div className="flex flex-wrap items-center gap-2">
      <p role="alert" className="text-nested text-destructive">
        {error}
      </p>
      <Button type="button" variant="outline" size="xs" onClick={retry}>
        {text.retry}
      </Button>
    </div>
  );
}
