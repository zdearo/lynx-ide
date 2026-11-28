import { useId, useState } from "react";

import type { GrantView } from "@/bindings";
import { problemText } from "@/bots/mcp-approval/mcp-problem-text";
import {
  parseToolNames,
  ruleProblem,
} from "@/bots/mcp-approval/mcp-approval-model";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { copy } from "@/ui-copy";

/**
 * The confidential grants of one bot, and a form to grant more tools of one of its servers. A grant made for a
 * connection that has since changed is shown as stale: it does nothing until the person grants again.
 */
export function McpGrantsEditor({
  grants,
  servers,
  busy,
  onGrant,
  onRevoke,
}: {
  grants: readonly GrantView[];
  /** The bot's server names, the ones a grant can name. */
  servers: readonly string[];
  busy: boolean;
  onGrant: (server: string, tools: string[]) => void;
  onRevoke: (server: string) => void;
}) {
  const text = copy.bots.mcpApproval.confidential;
  return (
    <div className="grid gap-3">
      {grants.length === 0 ? (
        <p className="text-ui text-muted-foreground">{text.none}</p>
      ) : (
        <ul
          role="list"
          aria-label={text.title}
          className="grid grid-cols-1 gap-1"
        >
          {grants.map((grant) => (
            <li
              key={grant.server}
              className="grid gap-1 rounded-md border border-border p-3"
            >
              <div className="flex items-start justify-between gap-2">
                <div className="grid min-w-0 gap-0.5">
                  <p className="font-mono text-ui break-all">{grant.server}</p>
                  <p className="font-mono text-meta text-muted-foreground break-all">
                    {grant.tools.join(", ")}
                  </p>
                  <p className="text-meta text-muted-foreground">
                    {copy.bots.mcpApproval.fingerprint(grant.fingerprint)}
                  </p>
                </div>
                <Button
                  size="sm"
                  variant="outline"
                  disabled={busy}
                  aria-label={text.revokeLabel(grant.server)}
                  onClick={() => onRevoke(grant.server)}
                >
                  {text.revoke}
                </Button>
              </div>
              {!grant.current && (
                <p className="text-meta text-destructive">{text.stale}</p>
              )}
            </li>
          ))}
        </ul>
      )}
      {servers.length === 0 ? (
        <p className="text-meta text-muted-foreground">{text.noServers}</p>
      ) : (
        <GrantForm servers={servers} busy={busy} onGrant={onGrant} />
      )}
    </div>
  );
}

function GrantForm({
  servers,
  busy,
  onGrant,
}: {
  servers: readonly string[];
  busy: boolean;
  onGrant: (server: string, tools: string[]) => void;
}) {
  const text = copy.bots.mcpApproval.confidential;
  const serverId = useId();
  const toolsId = useId();
  const [chosen, setChosen] = useState(servers[0] ?? "");
  const [toolsText, setToolsText] = useState("");
  // The first server stands in when the chosen one is no longer the bot's.
  const server = servers.includes(chosen) ? chosen : (servers[0] ?? "");
  const tools = parseToolNames(toolsText);
  // Nothing is said before the person has typed a tool: the button waits for at least one.
  const problem = toolsText.trim() === "" ? null : ruleProblem("tools", tools);
  const canGrant =
    !busy && problem === null && tools.length > 0 && server !== "";
  return (
    <form
      className="grid gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        if (canGrant) onGrant(server, tools);
      }}
    >
      <div className="grid gap-1">
        <Label htmlFor={serverId}>{text.server}</Label>
        <Select value={server} onValueChange={setChosen}>
          <SelectTrigger id={serverId} className="w-full">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {servers.map((name) => (
              <SelectItem key={name} value={name}>
                {name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      <div className="grid gap-1">
        <Label htmlFor={toolsId}>{text.tools}</Label>
        <Input
          id={toolsId}
          value={toolsText}
          placeholder={text.toolsHint}
          aria-invalid={problem !== null}
          onChange={(event) => setToolsText(event.target.value)}
        />
      </div>
      {problem && (
        <p role="alert" className="text-meta text-destructive">
          {problemText(problem)}
        </p>
      )}
      <div>
        <Button type="submit" size="sm" disabled={!canGrant}>
          {text.grant}
        </Button>
      </div>
    </form>
  );
}
