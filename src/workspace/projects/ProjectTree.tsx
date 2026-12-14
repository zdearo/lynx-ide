import type { WorktreeInfo } from "@/bindings";
import { Fragment } from "react";
import { copy } from "@/ui-copy";
import {
  type AgentCount,
  summarizeChildren,
  summarizeRepo,
} from "@/workspace/projects/collapsed-summary";
import { FolderSection } from "@/workspace/projects/FolderSection";
import type { ProjectNode } from "@/workspace/projects/project-tree";
import type { PendingWorktree } from "@/workspace/workspace-store";
import { RepoSection } from "@/workspace/projects/RepoSection";

/** What every repo in the tree needs from the panel, passed down once instead of per level. */
export interface ProjectContext {
  worktrees: Record<string, WorktreeInfo[]>;
  pending: PendingWorktree[];
  collapsedRepoIds: Record<string, boolean>;
  /** Running agents per worktree path, for the summary of collapsed rows. */
  agents: ReadonlyMap<string, AgentCount>;
  selectedPath: string | null;
  searching: boolean;
  onSelectWorktree: (path: string) => void;
  /** Window labels for items owned elsewhere, shown as a marker in the main tree. */
  windowOwners?: {
    repos: Record<string, string>;
    worktrees: Record<string, string>;
  };
}

/** Renders one level of the project tree; folders render this same component for their contents. */
export function ProjectTree({
  nodes,
  context,
  grouped = false,
}: {
  nodes: ProjectNode[];
  context: ProjectContext;
  grouped?: boolean;
}) {
  const firstLoose = grouped
    ? -1
    : nodes.findIndex((node) => node.kind === "repo");
  return (
    <>
      {nodes.map((node, index) =>
        node.kind === "folder" ? (
          <FolderSection
            key={`folder-${node.folder.id}`}
            folder={node.folder}
            empty={node.children.length === 0}
            searching={context.searching}
            summary={summarizeChildren(
              node.children,
              context.worktrees,
              context.agents,
            )}
          >
            <ProjectTree nodes={node.children} context={context} grouped />
          </FolderSection>
        ) : (
          <Fragment key={`repo-${node.repo.id}`}>
            {index === firstLoose && firstLoose > 0 && (
              <li className="mt-3 flex h-7 items-center px-1.5 text-meta font-medium tracking-wide text-muted-foreground uppercase">
                {copy.workspaces.ungrouped}
              </li>
            )}
            <RepoSection
              repo={node.repo}
              worktrees={context.worktrees[node.repo.id] ?? []}
              pending={context.pending.filter(
                (item) => item.repoId === node.repo.id,
              )}
              collapsed={
                !context.searching &&
                (context.collapsedRepoIds[node.repo.id] ?? false)
              }
              summary={summarizeRepo(
                context.worktrees[node.repo.id] ?? [],
                context.agents,
              )}
              searching={context.searching}
              selectedPath={context.selectedPath}
              onSelectWorktree={context.onSelectWorktree}
              windowOwner={context.windowOwners?.repos[node.repo.id]}
              worktreeOwners={context.windowOwners?.worktrees}
            />
          </Fragment>
        ),
      )}
    </>
  );
}
