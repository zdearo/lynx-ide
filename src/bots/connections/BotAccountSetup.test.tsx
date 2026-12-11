import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import type { CatalogAccountView, CatalogView } from "@/bindings";
import {
  BotAccountDisconnectResult,
  BotAccountSetup,
  ProfileAccountSetup,
} from "./BotAccountSetup";
import { Dialog } from "@/components/ui/dialog";
import { TooltipProvider } from "@/components/ui/tooltip";

const account: CatalogAccountView = {
  id: "fixture",
  provider: "github",
  label: "demo-owner",
  assigned: false,
  officialGithub: true,
  repository: null,
  grants: [],
  usedBy: [],
};

function catalog(overrides: Partial<CatalogView> = {}) {
  return {
    view: {
      accounts: [],
      prompt: null,
      repositories: [],
      officialGithubReady: true,
      remoteRevoked: false,
      ...overrides,
    },
    busy: false,
    problem: "",
    initialError: false,
    run: vi.fn(),
    reopen: vi.fn(),
    clearProblem: vi.fn(),
  };
}

describe("account connections and bot permissions", () => {
  it("never offers a custom GitHub App when the official service is unavailable", () => {
    const markup = renderToStaticMarkup(
      <Dialog open>
        <ProfileAccountSetup
          provider="github"
          catalog={catalog({ officialGithubReady: false })}
          onClose={vi.fn()}
        />
      </Dialog>,
    );
    expect(markup).toContain("GitHub sign-in unavailable");
    expect(markup).not.toContain("GitHub App client ID");
    expect(markup).not.toContain("Connect with GitHub");
  });

  it("asks for a one-time pairing code at profile scope without granting a bot", () => {
    const markup = renderToStaticMarkup(
      <Dialog open>
        <ProfileAccountSetup
          provider="github"
          catalog={catalog({
            prompt: {
              id: "flow",
              provider: "github",
              url: "https://github.com/login/oauth/authorize",
              needsConnectionCode: true,
              retryAfterSecs: 2,
            },
          })}
          onClose={vi.fn()}
        />
      </Dialog>,
    );
    expect(markup).toContain("Connection code");
    expect(markup).toContain("shown in your browser");
    expect(markup).toContain('aria-current="step"');
    expect(markup).toContain("Verify code");
    expect(markup).not.toContain("Grant to this bot");
    expect(markup).not.toContain("GitHub App client ID");
  });

  it("shows how many bots use a global connection, without repository controls", () => {
    const markup = renderToStaticMarkup(
      <Dialog open>
        <ProfileAccountSetup
          provider="github"
          catalog={catalog({
            accounts: [{ ...account, usedBy: ["Lead", "Scout"] }],
          })}
          onClose={vi.fn()}
        />
      </Dialog>,
    );
    expect(markup).toContain("Used by 2 bots");
    expect(markup).toContain("Lead, Scout");
    expect(markup).toContain("Remove account from Lynx");
    expect(markup).not.toContain("GitHub webhooks");
    expect(markup).not.toContain("Grant to this bot");
  });

  it("shows per-repo access on the bot and keeps account removal out of that screen", () => {
    const markup = renderToStaticMarkup(
      <TooltipProvider>
        <Dialog open>
          <BotAccountSetup
            provider="github"
            catalog={catalog({
              accounts: [
                {
                  ...account,
                  assigned: true,
                  repository: "demo/api",
                  grants: [
                    { id: "4:12", label: "demo/api", canComment: true },
                    { id: "4:13", label: "demo/web", canComment: false },
                  ],
                },
              ],
            })}
            onBack={vi.fn()}
            onClose={vi.fn()}
            onGithubEvents={vi.fn()}
            onGithubRelay={vi.fn()}
          />
        </Dialog>
      </TooltipProvider>,
    );
    expect(markup).toContain("Read and comment");
    expect(markup).toContain("Read only");
    expect(markup).toContain("Remove access to demo/api");
    expect(markup).toContain("GitHub webhooks");
    expect(markup).not.toContain("Remove account from Lynx");
  });

  it("guides the user to revoke GitHub authorization after a local disconnect", () => {
    const markup = renderToStaticMarkup(
      <BotAccountDisconnectResult provider="github" remoteRevoked={false} />,
    );
    expect(markup).toContain("Account removed from Lynx.");
    expect(markup).toContain("Authorized GitHub Apps");
    expect(markup).toContain("Open GitHub application settings");
    expect(markup).not.toContain("accepted token revocation");
  });
});
