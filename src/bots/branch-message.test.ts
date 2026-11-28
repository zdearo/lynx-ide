import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { Dialog } from "@/components/ui/dialog";
import { BranchMessageContent } from "@/bots/BranchMessageDialog";
import { branchBlock, newBranchRequest } from "@/bots/branch-message";
import { copy } from "@/ui-copy";

describe("branchBlock", () => {
  it("allows a person's or the bot's message when the bot is not confidential", () => {
    expect(branchBlock({ author: "user" }, false)).toBeNull();
    expect(branchBlock({ author: "bot" }, false)).toBeNull();
  });

  it("never starts a branch from a reply that did not come", () => {
    expect(branchBlock({ author: "error" }, false)).toBe("errorMessage");
    expect(branchBlock({ author: "error" }, true)).toBe("errorMessage");
  });

  it("refuses every message of a confidential bot", () => {
    expect(branchBlock({ author: "user" }, true)).toBe("confidential");
    expect(branchBlock({ author: "bot" }, true)).toBe("confidential");
  });
});

describe("BranchMessageContent", () => {
  // Radix titles need their Dialog root above them; the portal itself is not rendered on the server.
  const render = (props: Partial<Parameters<typeof BranchMessageContent>[0]>) =>
    renderToStaticMarkup(
      createElement(
        Dialog,
        { open: true, onOpenChange: () => undefined },
        createElement(BranchMessageContent, {
          onOpenChange: () => undefined,
          onConfirm: () => undefined,
          busy: false,
          failed: false,
          ...props,
        }),
      ),
    );

  it("says what the branch keeps and offers to confirm or cancel", () => {
    const markup = render({});

    expect(markup).toContain(copy.bots.branch.title);
    expect(markup).toContain(copy.bots.branch.body);
    expect(markup).toContain(copy.bots.branch.confirm);
    expect(markup).toContain(copy.bots.branch.cancel);
    expect(markup).not.toContain('role="alert"');
  });

  it("disables the confirm button while the branch is written", () => {
    expect(render({ busy: true })).toMatch(/<button[^>]*disabled=""/);
    expect(render({ busy: false })).not.toMatch(/<button[^>]*disabled=""/);
  });

  it("shows a failure as an alert the screen reader announces", () => {
    const markup = render({ failed: true });

    expect(markup).toContain('role="alert"');
    expect(markup).toContain(copy.bots.branch.failed);
  });
});

describe("newBranchRequest", () => {
  it("makes a plain id the backend accepts, and a new one each time", () => {
    const first = newBranchRequest();
    expect(first).toMatch(/^[A-Za-z0-9-]{1,64}$/);
    expect(newBranchRequest()).not.toBe(first);
  });
});
