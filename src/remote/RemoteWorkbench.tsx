import { useState } from "react";
import {
  FolderSimpleIcon,
  GitBranchIcon,
  PlugsConnectedIcon,
  SidebarSimpleIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { errorMessage } from "@/lib/error-message";
import { RemoteFilesPane } from "@/remote/RemoteFilesPane";
import { ConfirmRemoteAction, RemoteProblem } from "@/remote/RemoteForms";
import { RemoteGitPane } from "@/remote/RemoteGitPane";
import { RemoteTerminalPane } from "@/remote/RemoteTerminalPane";
import { useRemoteStore } from "@/remote/remote-ipc";
import type { Checkout } from "@/remote/remote-contract";
import { useRemoteProjectState } from "@/remote/remote-project-ipc";
import { remoteProjectName } from "@/remote/remote-project-state";
import { checkoutHasDraft } from "@/remote/remote-store";
import { forgetRemoteShell } from "@/remote/remote-terminal";
import { remoteCopy } from "@/ui-copy/remote";
import { remoteProjectCopy as copy } from "@/ui-copy/remote-project";

export function RemoteProjectWorkbench({
  entry,
  onToggleSidebar,
}: {
  entry: Checkout;
  onToggleSidebar: () => void;
}) {
  const host = useRemoteStore((s) =>
    s.hosts.find((item) => item.id === entry.hostId),
  );
  const dirty = useRemoteStore((s) => checkoutHasDraft(s.documents, entry.id));
  const [removing, setRemoving] = useState(false);
  const [error, setError] = useState<string>();
  const title = remoteProjectName(entry);

  function forget() {
    if (dirty || removing) return;
    setRemoving(true);
    setError(undefined);
    const remote = useRemoteStore.getState();
    void remote
      .forgetCheckout(entry.id)
      .then(() => {
        if (
          useRemoteStore
            .getState()
            .checkouts.some((item) => item.id === entry.id)
        )
          return;
        forgetRemoteShell(entry.id);
        const projects = useRemoteProjectState.getState();
        if (projects.selectedId === entry.id) projects.select(null);
      })
      .catch((failure: unknown) => setError(errorMessage(failure)))
      .finally(() => setRemoving(false));
  }

  return (
    <main className="flex min-h-0 min-w-0 flex-1 flex-col">
      <header className="flex min-h-11 shrink-0 flex-wrap items-center gap-2 border-b border-hairline bg-sidebar px-3 py-1.5">
        <TooltipIconButton
          label={copy.remoteProjects}
          onClick={onToggleSidebar}
        >
          <SidebarSimpleIcon aria-hidden="true" />
        </TooltipIconButton>
        <h1
          title={entry.checkout.path}
          className="max-w-56 truncate text-ui font-semibold"
        >
          {title}
        </h1>
        {entry.checkout.branch && entry.checkout.branch !== title && (
          <span className="inline-flex min-w-0 items-center gap-1 text-meta text-muted-foreground">
            <GitBranchIcon aria-hidden="true" className="size-3.5 shrink-0" />
            <span className="max-w-36 truncate">{entry.checkout.branch}</span>
          </span>
        )}
        <span className="inline-flex min-w-0 items-center gap-1.5 text-meta text-muted-foreground">
          <PlugsConnectedIcon
            aria-hidden="true"
            className="size-3.5 shrink-0"
          />
          <span className="max-w-36 truncate">
            {copy.remoteLocation(host?.label ?? remoteCopy.host)}
          </span>
        </span>
        <div className="ml-auto">
          <ConfirmRemoteAction
            label={copy.forget}
            title={copy.forgetTitle}
            description={copy.forgetHint}
            disabled={removing || dirty}
            onAction={forget}
          />
        </div>
        {dirty && (
          <p className="basis-full text-meta text-muted-foreground">
            {remoteCopy.dirtyCheckout}
          </p>
        )}
      </header>
      {error && <RemoteProblem message={error} />}
      <Tabs defaultValue="files" className="min-h-0 flex-1 gap-0">
        <div className="shrink-0 border-b border-hairline bg-sidebar px-3">
          <TabsList variant="line" aria-label={remoteCopy.tabs}>
            <TabsTrigger value="files">
              <FolderSimpleIcon aria-hidden="true" />
              {remoteCopy.files}
            </TabsTrigger>
            <TabsTrigger value="git">
              <GitBranchIcon aria-hidden="true" />
              {remoteCopy.git}
            </TabsTrigger>
            <TabsTrigger value="terminal">
              <TerminalWindowIcon aria-hidden="true" />
              {remoteCopy.terminal}
            </TabsTrigger>
          </TabsList>
        </div>
        <TabsContent value="files" className="min-h-0">
          <RemoteFilesPane checkoutId={entry.id} />
        </TabsContent>
        <TabsContent value="git" className="min-h-0">
          <RemoteGitPane workspace={entry} />
        </TabsContent>
        <TabsContent value="terminal" className="min-h-0">
          <RemoteTerminalPane checkoutId={entry.id} />
        </TabsContent>
      </Tabs>
    </main>
  );
}
