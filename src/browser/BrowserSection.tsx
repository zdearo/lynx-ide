import { useEffect } from "react";

import type { PageOwner } from "@/bindings";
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

import { ownerKey, useOwnedBrowsers } from "./use-worktree-browsers";

/** The browsers of the selected worktree, or of a bot, beside the conversation. */
export function BrowserSection({ bot }: { bot?: string }) {
  const path = useWorkspaceStore((state) => state.selectedWorktreePath);
  const owner: PageOwner | null = bot
    ? { kind: "bot", id: bot }
    : path
      ? { kind: "workspace", worktreePath: path }
      : null;
  const key = owner && ownerKey(owner);
  const instances = useOwnedBrowsers(owner);
  const picked = useBrowserReveal((state) =>
    key ? state.picked[key] : undefined,
  );
  const setPicked = (instanceId: string) => {
    if (key) useBrowserReveal.getState().pick(key, instanceId);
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
    if (!owner) return;
    const created = await useBrowserRegistry.getState().createInstance(owner);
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
          <Button size="sm" disabled={!owner} onClick={() => void create()}>
            {copy.rightPanel.browser.create}
          </Button>
        </div>
      )}
    </div>
  );
}
