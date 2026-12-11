import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { BotAccountDisconnectResult, BotAccountSetup } from "./BotAccountSetup";
import { Dialog } from "@/components/ui/dialog";

function renderFixture(
  props: Pick<React.ComponentProps<typeof BotAccountSetup>, "provider"> &
    Partial<React.ComponentProps<typeof BotAccountSetup>["catalog"]>,
) {
  const { provider, ...catalog } = props;
  return renderToStaticMarkup(
    <Dialog open>
      <BotAccountSetup
        provider={provider}
        catalog={{
          view: {
            accounts: [],
            prompt: null,
            repositories: [],
            githubConfigured: false,
            officialGithubReady: false,
            remoteRevoked: false,
          },
          busy: false,
          problem: "",
          initialError: false,
          run: vi.fn(),
          reopen: vi.fn(),
          clearProblem: vi.fn(),
          ...catalog,
        }}
        onBack={vi.fn()}
        onClose={vi.fn()}
        onGithubRelay={vi.fn()}
        onGithubEvents={vi.fn()}
      />
    </Dialog>,
  );
}

describe("account permissions in bot setup", () => {
  it("distinguishes GitHub App public setup from the separate CI webhook", () => {
    const markup = renderFixture({ provider: "github" });
    expect(markup).toContain(
      "The official Lynx GitHub service is not configured.",
    );
    expect(markup).toContain("GitHub App client ID");
    expect(markup).toContain("Do not enter a secret or access token.");
    expect(markup).toContain("Set up GitHub CI webhook");
    expect(markup).toContain("Set up GitHub event webhook");
  });

  it("shows the official app as default with comment permission and no key input", () => {
    const markup = renderFixture({
      provider: "github",
      view: {
        accounts: [],
        prompt: null,
        repositories: [],
        githubConfigured: false,
        officialGithubReady: true,
        remoteRevoked: false,
      },
    });
    expect(markup).toContain("review comments as Lynx");
    expect(markup).not.toContain(
      "The official Lynx GitHub service is not configured.",
    );
    expect(markup).toContain("Use your own read-only GitHub App");
    expect(markup).not.toContain("GitHub App client ID");
  });

  it("asks for an official app pairing code, not a Client Secret or GitHub token", () => {
    const markup = renderFixture({
      provider: "github",
      view: {
        accounts: [],
        prompt: {
          id: "flow",
          provider: "github",
          url: "https://github.com/login/oauth/authorize",
          code: null,
          needsConnectionCode: true,
          retryAfterSecs: 2,
        },
        repositories: [],
        githubConfigured: false,
        officialGithubReady: true,
        remoteRevoked: false,
      },
    });
    expect(markup).toContain("Connection code");
    expect(markup).toContain("shown in your browser");
    expect(markup).not.toContain("GitHub App client ID");
  });

  it("shows a connected but unassigned account as not granted", () => {
    const markup = renderFixture({
      provider: "linear",
      view: {
        accounts: [
          {
            id: "fixture",
            provider: "linear",
            label: "Demo",
            assigned: false,
            officialGithub: false,
            repository: null,
          },
        ],
        prompt: null,
        repositories: [],
        githubConfigured: false,
        officialGithubReady: false,
        remoteRevoked: false,
      },
    });
    expect(markup).toContain("No access for this bot");
    expect(markup).toContain("Grant to this bot");
    expect(markup).toContain("cannot limit access to one project or team");
  });

  it("shows the selected GitHub repository, read-only scope and bot-only revoke", () => {
    const markup = renderFixture({
      provider: "github",
      view: {
        accounts: [
          {
            id: "fixture",
            provider: "github",
            label: "Demo",
            assigned: true,
            officialGithub: false,
            repository: "demo/api",
          },
        ],
        prompt: null,
        repositories: [],
        githubConfigured: false,
        officialGithubReady: false,
        remoteRevoked: false,
      },
    });
    expect(markup).toContain("demo/api");
    expect(markup).toContain("Read pull requests, checks and workflows");
    expect(markup).toContain("Read-only in direct bot chats.");
    expect(markup).toContain("Revoke from this bot");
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

  it("reports provider revocation only when the provider accepted it", () => {
    const sentry = renderToStaticMarkup(
      <BotAccountDisconnectResult provider="sentry" remoteRevoked={true} />,
    );
    expect(sentry).toContain("The provider accepted token revocation.");
    const linear = renderToStaticMarkup(
      <BotAccountDisconnectResult provider="linear" remoteRevoked={false} />,
    );
    expect(linear).toContain("The provider did not confirm revocation.");
    expect(linear).not.toContain("accepted token revocation");
  });
});
