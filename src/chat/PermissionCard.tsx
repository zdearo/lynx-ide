import type { ToolActivity } from "@/bindings";
import { Button } from "@/components/ui/button";
import type { InboxPermission } from "@/inbox/inbox-items";
import { copy } from "@/ui-copy";

import { permissionPhrase, toolParts } from "./activity-phrase";
import { useChatStore } from "./chat-store";

export function PermissionCard({
  chat,
  item,
  plain = false,
}: {
  chat: string;
  item: InboxPermission;
  /** Says it in a sentence, with the exact command in the details. */
  plain?: boolean;
}) {
  return (
    <div
      data-chat-ask={item.id}
      className="grid grid-cols-1 gap-2 rounded-lg bg-card p-3"
    >
      <h3 className="font-medium">
        {plain ? permissionPhrase(item.tool) : copy.chat.permissionTitle}
      </h3>
      {plain ? (
        // Open: it is what the person approves.
        <details open className="grid grid-cols-1">
          <summary className="cursor-pointer text-meta text-muted-foreground">
            {copy.chat.details}
          </summary>
          <p className="max-h-40 overflow-auto font-mono text-nested break-all whitespace-pre-wrap text-muted-foreground">
            {toolParts(item.tool).detail || item.tool.title}
          </p>
          <Diffs tool={item.tool} />
        </details>
      ) : (
        <>
          <ToolLine tool={item.tool} />
          <Diffs tool={item.tool} />
        </>
      )}
      <div className="flex flex-wrap gap-2">
        {item.choices.map((choice) => (
          <Button
            key={choice.id}
            size="sm"
            variant={choice.kind === "allow_once" ? "default" : "outline"}
            onClick={() =>
              useChatStore.getState().answer(chat, item.id, choice.id)
            }
          >
            {choice.name}
          </Button>
        ))}
      </div>
    </div>
  );
}

export function ToolLine({ tool }: { tool: ToolActivity }) {
  return (
    <p className="truncate font-mono text-nested text-muted-foreground">
      {tool.title ?? tool.kind ?? copy.chat.tool}
      {tool.status && ` · ${tool.status.replace("_", " ")}`}
    </p>
  );
}

/** What the person is about to allow. */
export function Diffs({ tool }: { tool: ToolActivity }) {
  return tool.diffs.map((diff) => (
    <div
      key={diff.path}
      tabIndex={0}
      className="max-h-60 overflow-auto rounded-md font-mono text-nested bg-muted/40"
    >
      <p className="border-b border-hairline px-2 py-1 break-all">
        {diff.path}
      </p>
      {diff.oldText && (
        <pre className="bg-diff-removed/10 px-2 py-1">
          <span className="sr-only">{copy.chat.before}: </span>
          {diff.oldText}
        </pre>
      )}
      <pre className="bg-diff-added/10 px-2 py-1">
        <span className="sr-only">{copy.chat.after}: </span>
        {diff.newText}
      </pre>
    </div>
  ));
}
