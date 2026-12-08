import { describe, expect, it } from "vitest";

import type { AccessRequest, ConfigurationChange } from "@/bindings";
import {
  configurationRows,
  isPending,
  refreshesBotsAfter,
} from "@/bots/access-request-model";

const request = (fields: Partial<AccessRequest>): AccessRequest =>
  ({
    kind: "configuration",
    items: [],
    repoId: null,
    state: "pending",
    ...fields,
  }) as AccessRequest;

describe("configurationRows", () => {
  it("names every field of an MCP command, with its arguments kept apart", () => {
    const change: ConfigurationChange = {
      operation: "addMcpCommand",
      name: "docs",
      command: "npx",
      args: ["-y", "pacote com espaço"],
    };
    expect(configurationRows(change)).toEqual([
      { label: "Name", value: "docs" },
      { label: "Command", value: "npx" },
      { label: "Arguments", value: '["-y","pacote com espaço"]' },
    ]);
  });

  it("says None for a command without arguments", () => {
    const rows = configurationRows({
      operation: "addMcpCommand",
      name: "x",
      command: "y",
      args: [],
    });
    expect(rows[2]).toEqual({ label: "Arguments", value: "None" });
  });

  it("reads a change whose optional fields the bot left out, without failing", () => {
    expect(
      configurationRows({ operation: "addSkill", path: "/skills/review" }),
    ).toEqual([
      { label: "Name", value: "" },
      { label: "Folder", value: "/skills/review" },
    ]);
    expect(
      configurationRows({
        operation: "addMcpCommand",
        name: "x",
        command: "y",
      })[2],
    ).toEqual({
      label: "Arguments",
      value: "None",
    });
  });

  it("shows the folder and the name of a skill, and the URL of an MCP server", () => {
    expect(
      configurationRows({
        operation: "addSkill",
        path: "/skills/review",
        name: "review",
        digest: "d",
      }),
    ).toEqual([
      { label: "Name", value: "review" },
      { label: "Folder", value: "/skills/review" },
    ]);
    expect(
      configurationRows({
        operation: "addMcpUrl",
        name: "docs",
        url: "https://a.test/mcp",
      }),
    ).toEqual([
      { label: "Name", value: "docs" },
      { label: "URL", value: "https://a.test/mcp" },
    ]);
  });

  it("shows the whole new instructions, trimmed, for an update or a new bot", () => {
    expect(
      configurationRows({
        operation: "updateInstructions",
        instructions: "  Linha 1\nLinha 2  ",
      }),
    ).toEqual([{ label: "Instructions", value: "Linha 1\nLinha 2" }]);
    expect(
      configurationRows({
        operation: "createBot",
        name: "Ana",
        instructions: "x ",
      }),
    ).toEqual([
      { label: "Name", value: "Ana" },
      { label: "Instructions", value: "x" },
    ]);
  });
});

describe("decisions on a request", () => {
  it("a request without a state still waits for an answer, as older history saved it", () => {
    expect(isPending({ items: [] } as AccessRequest)).toBe(true);
    expect(isPending(request({ state: "approved" }))).toBe(false);
  });

  it("the bot list is read again only when a bot creation is approved", () => {
    const create = request({
      configuration: { operation: "createBot", name: "Ana", instructions: "x" },
    });
    const update = request({
      configuration: { operation: "updateInstructions", instructions: "x" },
    });
    expect(refreshesBotsAfter(create, true)).toBe(true);
    expect(refreshesBotsAfter(create, false)).toBe(false);
    expect(refreshesBotsAfter(update, true)).toBe(false);
    expect(refreshesBotsAfter(undefined, true)).toBe(false);
  });
});
