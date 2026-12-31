import { describe, expect, it } from "vitest";

import type { ToolActivity } from "@/bindings";

import { activityPhrase, permissionPhrase } from "./activity-phrase";

const tool = (title: string, kind: string | null = null): ToolActivity => ({
  id: "1",
  title,
  kind,
  status: null,
  diffs: [],
});

describe("activityPhrase", () => {
  it.each([
    ["Read: /a/b/app.ts", "Reading app.ts"],
    ["Read: /a/.env.local", "Reading secrets in .env.local"],
    ["Bash: gh pr view 42 --repo me/x", "Reading pull request #42 of me/x"],
    ["Bash: cd x && git push origin main", "Pushing to the remote"],
    ["Bash: echo warm-up", "Running a command"],
    ["Bash: \"/opt/lynx\" --cli lynx_check '{}'", "Checking on the workers"],
    [
      "Bash: /opt/lynx --cli bot_github_read_pull_request '{\"number\":7}'",
      "Reading a pull request from GitHub #7",
    ],
    ["Bash: /opt/lynx --cli lynx_new_thing '{}'", "Using a Lynx tool"],
    ["mcp__linear__list: x", "Using linear"],
    ["SomethingNew", "Working on a step"],
  ])("%s", (title, phrase) => {
    expect(activityPhrase(tool(title))).toBe(phrase);
  });

  it("never shows the raw command", () => {
    expect(activityPhrase(tool("Bash: curl -H 'token: abc' x"))).not.toContain(
      "abc",
    );
  });
});

describe("permissionPhrase", () => {
  it.each([
    ["Bash: rm -rf build", "Delete files on this computer?"],
    ["Bash: cat .env", "Read secrets such as .env?"],
    ["Bash: ls && git push", "Push to the remote?"],
    ["Read: /p/.env", "Read secrets such as .env?"],
    ["Bash: make", "Run a command on this computer?"],
  ])("%s", (title, phrase) => {
    expect(permissionPhrase(tool(title))).toBe(phrase);
  });
});
