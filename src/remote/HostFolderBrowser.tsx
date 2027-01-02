import { useEffect, useRef, useState } from "react";
import {
  ArrowUpIcon,
  CaretRightIcon,
  CheckCircleIcon,
  FolderIcon,
  GitBranchIcon,
} from "@phosphor-icons/react";

import { commands, type HostFolders } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { unwrapRemote } from "@/remote/remote-result";
import { machineCopy as copy } from "@/ui-copy/machines";

/**
 * The folder picker of a machine. "repository" picks a git folder; "parent"
 * picks the folder on screen, to create something inside it.
 */
export function HostFolderBrowser({
  alias,
  pick,
  value,
  onChange,
}: {
  alias: string;
  pick: "repository" | "parent";
  value: string | undefined;
  onChange: (path: string | undefined) => void;
}) {
  const [folders, setFolders] = useState<HostFolders>();
  const [path, setPath] = useState("");
  const [error, setError] = useState<string>();
  const report = useRef(onChange);
  useEffect(() => {
    report.current = onChange;
  });

  useEffect(() => {
    let current = true;
    report.current(undefined);
    unwrapRemote(commands.remoteHostFolders(alias, path)).then(
      (next) => {
        if (!current) return;
        setFolders(next);
        report.current(pick === "parent" || next.git ? next.path : undefined);
        setError(undefined);
      },
      (failure: unknown) => current && setError(errorMessage(failure)),
    );
    return () => {
      current = false;
    };
  }, [alias, path, pick]);

  const inside = (name: string) =>
    `${folders?.path.replace(/\/$/, "")}/${name}`;
  // Repositories first: they are what is being looked for.
  const listed = [...(folders?.folders ?? [])].sort(
    (a, b) => Number(b.git) - Number(a.git),
  );

  return (
    <div className="grid min-w-0 gap-2">
      <div className="flex min-w-0 items-center gap-2">
        <TooltipIconButton
          label={copy.openParent}
          size="icon-sm"
          disabled={!folders || folders.path === "/"}
          onClick={() => setPath(folders!.path.replace(/\/[^/]+$/, "") || "/")}
        >
          <ArrowUpIcon aria-hidden="true" />
        </TooltipIconButton>
        <span
          className="truncate font-mono text-nested text-muted-foreground"
          title={folders?.path}
        >
          {folders?.path ?? copy.checking}
        </span>
      </div>
      <ul
        aria-label={copy.folder}
        className="grid max-h-56 min-h-24 content-start gap-0.5 overflow-y-auto rounded-md bg-muted/40 p-1"
      >
        {pick === "repository" && folders?.git && (
          <Row
            name={copy.thisFolder}
            git
            selected={value === folders.path}
            onClick={() => onChange(folders.path)}
          />
        )}
        {listed.map((folder) => (
          <Row
            key={folder.name}
            name={folder.name}
            git={folder.git}
            selected={value === inside(folder.name)}
            onClick={() =>
              folder.git && pick === "repository"
                ? onChange(inside(folder.name))
                : setPath(inside(folder.name))
            }
          />
        ))}
        {folders && !folders.git && listed.length === 0 && (
          <li className="px-2 py-1 text-meta text-muted-foreground">
            {copy.noFolders}
          </li>
        )}
      </ul>
      {error && (
        <p role="alert" className="text-meta break-words text-destructive">
          {error}
        </p>
      )}
    </div>
  );
}

/** A repository is picked; any other folder is opened. */
function Row({
  name,
  git,
  selected,
  onClick,
}: {
  name: string;
  git: boolean;
  selected: boolean;
  onClick: () => void;
}) {
  const Icon = git ? GitBranchIcon : FolderIcon;
  return (
    <li className="min-w-0">
      <Button
        type="button"
        variant="ghost"
        size="sm"
        aria-pressed={git ? selected : undefined}
        className={cn(
          "w-full justify-start gap-2 font-normal",
          selected && "bg-muted",
        )}
        onClick={onClick}
      >
        <Icon
          aria-label={git ? copy.gitFolder : undefined}
          aria-hidden={git ? undefined : true}
        />
        <span className="min-w-0 flex-1 truncate text-left">{name}</span>
        {selected ? (
          <CheckCircleIcon aria-hidden="true" weight="fill" />
        ) : (
          !git && (
            <CaretRightIcon
              aria-hidden="true"
              className="text-muted-foreground"
            />
          )
        )}
      </Button>
    </li>
  );
}
