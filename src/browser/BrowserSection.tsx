import { useEffect } from "react";

import { HostEngineGate } from "@/browser/HostEngineGate";
import { useBrowserReveal } from "@/browser/hub/browser-reveal";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";
import { ConnectedBrowserPane } from "@/browser/registry/ConnectedBrowserPane";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

import { useWorktreeBrowsers } from "./use-worktree-browsers";

/** The browsers of the selected worktree, beside the conversation. */
export function BrowserSection() {
  const path = useWorkspaceStore((state) => state.selectedWorktreePath);
  const instances = useWorktreeBrowsers(path);
  const picked = useBrowserReveal((state) =>
    path ? state.picked[path] : undefined,
  );
  const setPicked = (instanceId: string) => {
    if (path) useBrowserReveal.getState().pick(path, instanceId);
  };
  const instance =
    instances.find((entry) => entry.id === picked) ?? instances[0];
  const id = instance?.id;

  useEffect(() => {
    if (!id) return;
    void useBrowserRegistry
      .getState()
      .openInstance(id)
      .catch(() => undefined);
  }, [id]);

  const create = async () => {
    if (!path) return;
    const created = await useBrowserRegistry
      .getState()
      .createInstance({ kind: "workspace", worktreePath: path });
    if (created) setPicked(created.id);
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-9 shrink-0 items-center gap-1 px-2">
        {instances.length > 1 ? (
          <Select value={id} onValueChange={setPicked}>
            <SelectTrigger
              aria-label={copy.rightPanel.browser.pick}
              className="min-w-0 flex-1"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {instances.map((entry, index) => (
                <SelectItem key={entry.id} value={entry.id}>
                  {entry.title || copy.rightPanel.browser.numbered(index + 1)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        ) : (
          <span className="flex-1" />
        )}
        {instance && (
          <Button variant="ghost" size="sm" onClick={() => void create()}>
            {copy.rightPanel.browser.create}
          </Button>
        )}
      </div>
      {instance ? (
        <ConnectedBrowserPane
          key={instance.id}
          instanceId={instance.id}
          active
          visible
          className="min-h-0 flex-1"
        />
      ) : (
        <div className="relative grid flex-1 content-start justify-items-center gap-2 px-4 py-6 text-center">
          {path && <HostEngineGate key={path} worktreePath={path} />}
          <p className="max-w-60 text-ui text-muted-foreground">
            {copy.rightPanel.browser.empty}
          </p>
          <Button size="sm" disabled={!path} onClick={() => void create()}>
            {copy.rightPanel.browser.create}
          </Button>
        </div>
      )}
    </div>
  );
}
