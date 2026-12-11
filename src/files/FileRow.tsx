import {
  FilePlusIcon,
  FolderPlusIcon,
  GitDiffIcon,
  LinkIcon,
  PaperPlaneTiltIcon,
  PencilSimpleIcon,
  SpinnerGapIcon,
  TerminalWindowIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import { CaretRightIcon, DotsThreeIcon } from "@/components/icons/line-icons";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubTrigger,
  DropdownMenuSubContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { ChangeKind } from "@/bindings";
import { ChangeMark, FolderChangeMark } from "@/changes/ChangeMark";
import {
  absolutePath,
  copyToClipboard,
  openContainingFolder,
  openFolderInTerminal,
} from "@/files/file-actions";
import { FileTypeIcon } from "@/files/FileTypeIcon";
import type { EntryRow } from "@/files/file-tree-rows";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";
import { isSshWorktreeKey } from "@/remote/worktree-key";

/** The row's accessible name: without this it would also read the actions button inside it. */
function rowLabel(
  row: EntryRow,
  change: ChangeKind | undefined,
  containsChanges: boolean,
): string {
  const notes = [
    change ? copy.changes.kinds[change] : null,
    containsChanges ? copy.files.containsChanges : null,
    row.symlink ? copy.files.link : null,
    row.ignored ? copy.files.ignored : null,
  ].filter(Boolean);
  return notes.length ? `${row.name}, ${notes.join(", ")}` : row.name;
}

const INDENT_PX = 12;
const BASE_PADDING_PX = 6;

interface FileRowProps {
  row: EntryRow;
  embedded: boolean;
  worktreePath: string;
  selected: boolean;
  active: boolean;
  onSelect: () => void;
  onPin: () => void;
  onDiff: () => void;
  onNew: (folder: boolean) => void;
  onSearch: () => void;
  onSend: () => void;
  onRename: () => void;
  onDelete: () => void;
  /** How this file changed against HEAD, when it did. */
  change: ChangeKind | undefined;
  /** A folder with a changed file somewhere inside it. */
  containsChanges: boolean;
  /** The one row that is a tab stop; the arrow keys move it. */
  focusable: boolean;
  menuOpen: boolean;
  onMenuOpenChange: (open: boolean) => void;
  onActivate: () => void;
  /** Double click: a file opens in the editor. */
  onOpen: () => void;
}

export function FileRow({
  row,
  embedded,
  worktreePath,
  selected,
  active,
  onSelect,
  onPin,
  onDiff,
  onNew,
  onSearch,
  onSend,
  onRename,
  onDelete,
  change,
  containsChanges,
  focusable,
  menuOpen,
  onMenuOpenChange,
  onActivate,
  onOpen,
}: FileRowProps) {
  const remote = isSshWorktreeKey(worktreePath);
  return (
    <div
      role="treeitem"
      aria-label={rowLabel(row, change, containsChanges)}
      data-tree-path={row.path}
      aria-current={active ? "true" : undefined}
      aria-level={row.depth + 1}
      aria-expanded={row.isDirectory ? row.expanded : undefined}
      aria-selected={selected}
      tabIndex={focusable ? 0 : -1}
      onClick={onActivate}
      onDoubleClick={row.isDirectory ? undefined : onOpen}
      onContextMenu={(event) => {
        event.preventDefault();
        onSelect();
        onMenuOpenChange(true);
      }}
      style={{ paddingLeft: BASE_PADDING_PX + row.depth * INDENT_PX }}
      className={cn(
        "group/file relative flex h-6 cursor-default items-center gap-1 rounded-md pr-1 text-ui outline-none",
        "focus-visible:ring-2 focus-visible:ring-ring/60 focus-visible:ring-inset",
        selected
          ? "bg-sidebar-accent text-sidebar-accent-foreground"
          : "hover:bg-sidebar-accent/50",
        row.ignored ? "text-muted-foreground" : "text-sidebar-foreground",
      )}
    >
      {row.isDirectory ? (
        row.loading ? (
          <SpinnerGapIcon
            aria-hidden
            className="size-3.5 shrink-0 animate-spin text-muted-foreground"
          />
        ) : (
          <CaretRightIcon
            aria-hidden
            className={cn(
              "size-3.5 shrink-0 text-muted-foreground transition-transform",
              row.expanded && "rotate-90",
            )}
          />
        )
      ) : !embedded || row.depth > 0 ? (
        <span aria-hidden className="size-3.5 shrink-0" />
      ) : null}
      <FileTypeIcon
        name={row.name}
        isDirectory={row.isDirectory}
        open={row.expanded}
        className="text-muted-foreground"
      />
      <span className="min-w-0 flex-1 truncate" title={row.path}>
        {row.name}
      </span>
      {row.symlink && (
        <LinkIcon
          aria-hidden
          className="size-3 shrink-0 text-muted-foreground"
        />
      )}
      {active && <span className="sr-only">{copy.files.active}</span>}
      {change && <ChangeMark kind={change} />}
      {containsChanges && <FolderChangeMark />}

      <div
        className={cn(
          "w-5 shrink-0 rounded-md opacity-0 transition-opacity",
          "group-focus-within/file:opacity-100 group-hover/file:opacity-100",
          menuOpen && "opacity-100",
        )}
      >
        <DropdownMenu open={menuOpen} onOpenChange={onMenuOpenChange}>
          <DropdownMenuTrigger asChild>
            <TooltipIconButton
              label={copy.files.actions(row.name)}
              tabIndex={-1}
              className="size-5"
              onClick={(event) => event.stopPropagation()}
            >
              <DotsThreeIcon />
            </TooltipIconButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="min-w-52">
            {row.isDirectory ? (
              <>
                <DropdownMenuItem onSelect={() => onNew(false)}>
                  <FilePlusIcon aria-hidden />
                  {copy.files.newFileHere}
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => onNew(true)}>
                  <FolderPlusIcon aria-hidden />
                  {copy.files.newFolderHere}
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={onSearch}>
                  {copy.files.searchHere}
                </DropdownMenuItem>
                <>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    onSelect={() =>
                      void openFolderInTerminal(worktreePath, row.path)
                    }
                  >
                    <TerminalWindowIcon aria-hidden />
                    {copy.files.openInTerminal}
                  </DropdownMenuItem>
                </>
              </>
            ) : (
              <>
                <DropdownMenuItem onSelect={onOpen}>
                  {copy.files.open}
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={onPin}>
                  {copy.files.pin}
                </DropdownMenuItem>
                {change && (
                  <DropdownMenuItem onSelect={onDiff}>
                    <GitDiffIcon aria-hidden />
                    {copy.files.viewDiff}
                  </DropdownMenuItem>
                )}
                <DropdownMenuSeparator />
                {!row.symlink && (
                  <DropdownMenuItem onSelect={onRename}>
                    <PencilSimpleIcon aria-hidden />
                    {copy.files.rename}
                  </DropdownMenuItem>
                )}
                <DropdownMenuItem onSelect={onSend}>
                  <PaperPlaneTiltIcon aria-hidden />
                  {copy.files.sendToAgent}
                </DropdownMenuItem>
              </>
            )}
            <DropdownMenuItem onSelect={() => void copyToClipboard(row.path)}>
              {copy.files.copyRelativePath}
            </DropdownMenuItem>
            <DropdownMenuSub>
              <DropdownMenuSubTrigger>
                {copy.files.moreActions}
              </DropdownMenuSubTrigger>
              <DropdownMenuSubContent>
                {!remote && (
                  <DropdownMenuItem
                    onSelect={() =>
                      void copyToClipboard(absolutePath(worktreePath, row.path))
                    }
                  >
                    {copy.files.copyPath}
                  </DropdownMenuItem>
                )}
                {remote ? (
                  <DropdownMenuItem disabled>
                    {copy.files.openFolderRemote}
                  </DropdownMenuItem>
                ) : (
                  <DropdownMenuItem
                    onSelect={() =>
                      void openContainingFolder(worktreePath, row.path)
                    }
                  >
                    {copy.files.openFolder}
                  </DropdownMenuItem>
                )}
              </DropdownMenuSubContent>
            </DropdownMenuSub>
            {!row.isDirectory && !row.symlink && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuItem variant="destructive" onSelect={onDelete}>
                  <TrashIcon aria-hidden />
                  {copy.files.delete}
                </DropdownMenuItem>
              </>
            )}
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    </div>
  );
}
