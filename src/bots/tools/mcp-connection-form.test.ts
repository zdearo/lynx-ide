import { describe, expect, it } from "vitest";

import { mcpConfigOf } from "./mcp-connection-form";

describe("guided MCP connection forms", () => {
  it("builds a valid Streamable HTTP connection and rejects unsafe or invalid addresses", () => {
    expect(
      mcpConfigOf({
        transport: "http",
        name: "docs",
        url: "https://example.com/mcp",
      }),
    ).toBe(
      '{"mcpServers":{"docs":{"type":"http","url":"https://example.com/mcp"}}}',
    );
    for (const url of [
      "file:///etc/hosts",
      "this-is-not-an-address",
      "https://bot:secret@example.com/",
      "https://example.com/mcp#secret",
    ]) {
      expect(mcpConfigOf({ transport: "http", name: "docs", url })).toBeNull();
    }
  });

  it("passes command arguments separately, including arguments with spaces", () => {
    const config = mcpConfigOf({
      transport: "stdio",
      name: "local-docs",
      executable: "/tool path/server",
      args: "--mode\nlocal docs\n\n",
    });
    expect(config).toBe(
      '{"mcpServers":{"local-docs":{"type":"stdio","command":"/tool path/server","args":["--mode","local docs"]}}}',
    );
    expect(
      mcpConfigOf({
        transport: "stdio",
        name: "Bad",
        executable: "server",
        args: "",
      }),
    ).toBeNull();
  });

  it("does not interpret pasted JSON before the backend review", () => {
    expect(mcpConfigOf({ transport: "json", config: "not JSON" })).toBe(
      "not JSON",
    );
    expect(mcpConfigOf({ transport: "json", config: "   " })).toBeNull();
  });
});
