import { useEffect, useRef, useState } from "react";

import { commands, type ServerRule } from "@/bindings";
import { McpPolicyEditor } from "@/bots/mcp-approval/McpPolicyEditor";
import type { McpRuleMode } from "@/bots/mcp-approval/mcp-approval-model";
import { Button } from "@/components/ui/button";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

/** The overview and the per-server editor use the same saved rules. */
export function McpRulesSection({
  botId,
  server,
  discoveredTools,
}: {
  botId: string;
  server?: string;
  discoveredTools?: readonly string[];
}) {
  const text = copy.bots.mcpApproval;
  const [rules, setRules] = useState<ServerRule[] | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [saving, setSaving] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const inFlight = useRef(false);

  useEffect(() => {
    let current = true;
    unwrap(commands.botsMcpRules(botId))
      .then((found) => {
        if (current) {
          setRules(found);
          setLoadFailed(false);
        }
      })
      .catch(() => {
        if (current) setLoadFailed(true);
      });
    return () => {
      current = false;
    };
  }, [botId, reload]);

  async function saveRule(name: string, mode: McpRuleMode, tools: string[]) {
    if (inFlight.current) return;
    inFlight.current = true;
    setSaving(name);
    setFailed(null);
    try {
      setRules(await unwrap(commands.botsMcpSetRule(botId, name, mode, tools)));
    } catch {
      setFailed(name);
    } finally {
      inFlight.current = false;
      setSaving(null);
    }
  }

  if (loadFailed)
    return (
      <div className="flex min-w-0 items-center gap-2 rounded-md border border-border p-2.5">
        <p role="alert" className="min-w-0 flex-1 text-nested text-destructive">
          {text.loadFailed}
        </p>
        <Button
          variant="outline"
          size="xs"
          onClick={() => {
            setLoadFailed(false);
            setReload((n) => n + 1);
          }}
        >
          {text.retry}
        </Button>
      </div>
    );
  if (!rules)
    return (
      <p role="status" className="py-2 text-nested text-muted-foreground">
        {text.loading}
      </p>
    );

  return (
    <McpPolicyEditor
      rules={server ? rules.filter((rule) => rule.server === server) : rules}
      single={server !== undefined}
      discoveredTools={discoveredTools}
      saving={saving}
      failed={failed}
      onSave={(name, mode, tools) => void saveRule(name, mode, tools)}
    />
  );
}
