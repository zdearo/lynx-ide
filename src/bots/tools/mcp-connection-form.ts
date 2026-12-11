export type McpConnectionDraft =
  | { transport: "http"; name: string; url: string }
  | { transport: "stdio"; name: string; executable: string; args: string }
  | { transport: "json"; config: string };

export function mcpConfigOf(draft: McpConnectionDraft): string | null {
  if (draft.transport === "json") return draft.config.trim() || null;
  const name = draft.name.trim();
  if (!/^[a-z0-9-]{1,40}$/.test(name)) return null;

  if (draft.transport === "http") {
    // Do not interpret unsupported transports as another kind of MCP.
    let url: URL;
    try {
      url = new URL(draft.url.trim());
    } catch {
      return null;
    }
    if (
      !["https:", "http:"].includes(url.protocol) ||
      url.username ||
      url.password ||
      url.hash
    ) {
      return null;
    }
    return JSON.stringify({
      mcpServers: { [name]: { type: "http", url: url.href } },
    });
  }

  const executable = draft.executable.trim();
  if (!executable) return null;
  return JSON.stringify({
    mcpServers: {
      [name]: {
        type: "stdio",
        command: executable,
        args: draft.args.split(/\r?\n/).filter((arg) => arg.length > 0),
      },
    },
  });
}
