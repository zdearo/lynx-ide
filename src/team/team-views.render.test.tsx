import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { QueryView } from "@/bindings";
import { BotWorkerProgress } from "@/bots/BotWorkerProgress";
import { TeamQueryList } from "@/team/TeamQueryList";
import { TurnChangesList } from "@/team/TurnChangesList";
import {
  isSafeRelativePath,
  carriesTurnChanges,
  reportWorktreeOf,
} from "@/team/team-report";
import type { TurnChanges } from "@/team/turn-changes";

const changes: TurnChanges = {
  startedAt: 1,
  endedAt: 2,
  shared: false,
  truncated: false,
  files: [
    { path: "src/login.ts", originalPath: null, kind: "modified" },
    { path: "src/new-form.tsx", originalPath: null, kind: "added" },
    { path: "docs/old.md", originalPath: null, kind: "deleted" },
    { path: "src/done.ts", originalPath: null, kind: "committed" },
  ],
};

describe("BotWorkerProgress with sample workers", () => {
  it("names each worker's state in words, most urgent first, and shows no output", () => {
    const html = renderToStaticMarkup(
      <BotWorkerProgress
        rows={[
          { memberId: "reviewer", role: "Reviewer", state: "done" },
          { memberId: "builder", role: "Builder", state: "running" },
          { memberId: "researcher", role: "Researcher", state: "needsYou" },
          { memberId: "tester", role: "Tester", state: "turnEnded" },
        ]}
      />,
    );

    expect(html).toContain("Needs you");
    expect(html).toContain("Turn ended, no report");
    expect(html.indexOf("Needs you")).toBeLessThan(html.indexOf("Done"));
    expect(html).toContain('aria-live="polite"');
    expect(html).toContain("1 need you · 1 running");
  });

  it("draws nothing when the thread has no workers", () => {
    expect(renderToStaticMarkup(<BotWorkerProgress rows={[]} />)).toBe("");
  });
});

describe("TurnChangesList with sample files", () => {
  it("opens the files that still differ, and names the deleted and committed ones as text", () => {
    const html = renderToStaticMarkup(
      <TurnChangesList changes={changes} onOpen={() => undefined} />,
    );

    expect(html).toContain('aria-label="Open src/login.ts in Changes"');
    expect(html).toContain('aria-label="Open src/new-form.tsx in Changes"');
    expect(html).not.toContain('aria-label="Open docs/old.md in Changes"');
    expect(html).not.toContain('aria-label="Open src/done.ts in Changes"');
    expect(html).toContain("docs/old.md");
    expect(html).toContain("Committed");
    expect(html).not.toContain("Seen during this turn");
  });

  it("says a shared worktree's changes were seen, not whose they are", () => {
    const html = renderToStaticMarkup(
      <TurnChangesList
        changes={{ ...changes, shared: true }}
        onOpen={() => undefined}
      />,
    );

    expect(html).toContain("This worktree is shared.");
  });

  it("says when the list was cut and when the turn changed nothing", () => {
    const cut = renderToStaticMarkup(
      <TurnChangesList
        changes={{ ...changes, truncated: true }}
        onOpen={() => undefined}
      />,
    );
    const none = renderToStaticMarkup(
      <TurnChangesList
        changes={{ ...changes, files: [] }}
        onOpen={() => undefined}
      />,
    );

    expect(cut).toContain("Only some files are listed");
    expect(none).toContain("No files changed during this turn.");
  });
});

describe("TeamQueryList with sample questions", () => {
  it("shows every state in words, with the two members named", () => {
    const view = (
      id: string,
      state: QueryView["query"]["state"],
      display: QueryView["display"],
    ): QueryView => ({
      query: {
        id,
        worktree: "/work/auth",
        askerId: "builder",
        targetId: "reviewer",
        state,
        question: "Posso fechar?",
        answer: state === "answered" ? "Pode fechar." : null,
        reportAsked: false,
        createdAt: 1,
        answeredAt: null,
      },
      display,
    });
    const html = renderToStaticMarkup(
      <TeamQueryList
        views={[
          view("a", "waiting", "waiting"),
          view("b", "waiting", "needsYou"),
          view("c", "answered", "answered"),
          view("d", "endedWithoutAnswer", "endedWithoutAnswer"),
        ]}
        roleOf={(id) => (id === "builder" ? "Builder" : "Reviewer")}
      />,
    );

    expect(html).toContain("Builder asked Reviewer");
    expect(html).toContain("Waiting for an answer");
    expect(html).toContain("Needs you");
    expect(html).toContain("Answered");
    expect(html).toContain("Ended without an answer");
  });
});

describe("the report's paths and worktree", () => {
  it("accepts only a relative path that stays in its worktree", () => {
    expect(isSafeRelativePath("src/login.ts")).toBe(true);
    expect(isSafeRelativePath("../outside.ts")).toBe(false);
    expect(isSafeRelativePath("src/../../etc")).toBe(false);
    expect(isSafeRelativePath("/etc/passwd")).toBe(false);
    expect(isSafeRelativePath("C:\\win")).toBe(false);
    expect(isSafeRelativePath("a\\b")).toBe(false);
    expect(isSafeRelativePath("")).toBe(false);
    expect(isSafeRelativePath("a//b")).toBe(false);
  });

  it("keeps the changes of the turns that ended, and the worktree they were made in", () => {
    expect(carriesTurnChanges("done")).toBe(true);
    expect(carriesTurnChanges("noReport")).toBe(true);
    expect(carriesTurnChanges("question")).toBe(false);
    expect(
      reportWorktreeOf({
        worktree: "/repo",
        executionWorktree: "/repo-worktrees/task",
      }),
    ).toBe("/repo-worktrees/task");
    expect(
      reportWorktreeOf({ worktree: "/repo", executionWorktree: null }),
    ).toBe("/repo");
  });
});
