import { useEffect, useState } from "react";
import { toast } from "sonner";

import { commands, type GrantView, type ServerRule } from "@/bindings";
import { DetailSection } from "@/bots/DetailSection";
import { McpGrantsEditor } from "@/bots/mcp-approval/McpGrantsEditor";
import { McpPolicyEditor } from "@/bots/mcp-approval/McpPolicyEditor";
import type { McpRuleMode } from "@/bots/mcp-approval/mcp-approval-model";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

/**
 * The approval rules and the confidential grants of one bot. Each change is the app's answer: the screen shows
 * what the app returns, and keeps a failed change as a message beside the control that made it.
 */
export function McpRulesSection({ botId }: { botId: string }) {
  const text = copy.bots.mcpApproval;
  const [rules, setRules] = useState<ServerRule[] | null>(null);
  // A read that failed is not the same as a read that has not finished: only the first is said.
  const [rulesFailed, setRulesFailed] = useState(false);
  const [grants, setGrants] = useState<GrantView[] | null>(null);
  const [saving, setSaving] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [granting, setGranting] = useState(false);

  useEffect(() => {
    let current = true;
    unwrap(commands.botsMcpRules(botId))
      .then((found) => {
        if (current) setRules(found);
      })
      .catch((error: unknown) => {
        if (!current) return;
        setRulesFailed(true);
        toast.error(text.loadFailed, { description: errorMessage(error) });
      });
    unwrap(commands.botsMcpGrants(botId))
      .then((found) => {
        if (current) setGrants(found);
      })
      .catch((error: unknown) =>
        toast.error(text.confidential.loadFailed, {
          description: errorMessage(error),
        }),
      );
    return () => {
      current = false;
    };
  }, [botId, text.loadFailed, text.confidential.loadFailed]);

  async function saveRule(server: string, mode: McpRuleMode, tools: string[]) {
    setSaving(server);
    setFailed(null);
    try {
      setRules(
        await unwrap(commands.botsMcpSetRule(botId, server, mode, tools)),
      );
    } catch {
      setFailed(server);
    } finally {
      setSaving(null);
    }
  }

  async function grant(server: string, tools: string[]) {
    setGranting(true);
    try {
      setGrants(await unwrap(commands.botsMcpGrant(botId, server, tools)));
    } catch (error) {
      toast.error(text.confidential.grantFailed, {
        description: errorMessage(error),
      });
    } finally {
      setGranting(false);
    }
  }

  async function revoke(server: string) {
    setGranting(true);
    try {
      setGrants(await unwrap(commands.botsMcpRevokeGrant(botId, server)));
    } catch (error) {
      toast.error(text.confidential.revokeFailed, {
        description: errorMessage(error),
      });
    } finally {
      setGranting(false);
    }
  }

  return (
    <>
      <DetailSection title={text.rulesTitle} hint={text.rulesHint}>
        {rulesFailed ? (
          <p role="alert" className="text-ui text-muted-foreground">
            {text.unreadable}
          </p>
        ) : (
          rules !== null && (
            <McpPolicyEditor
              rules={rules}
              unreadable={false}
              saving={saving}
              failed={failed}
              onSave={(server, mode, tools) =>
                void saveRule(server, mode, tools)
              }
            />
          )
        )}
      </DetailSection>
      <DetailSection
        title={text.confidential.title}
        hint={text.confidential.hint}
      >
        {grants !== null && rules !== null ? (
          <McpGrantsEditor
            grants={grants}
            servers={rules.map((rule) => rule.server)}
            busy={granting}
            onGrant={(server, tools) => void grant(server, tools)}
            onRevoke={(server) => void revoke(server)}
          />
        ) : null}
      </DetailSection>
    </>
  );
}
