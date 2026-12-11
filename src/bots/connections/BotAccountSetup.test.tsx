import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { BotAccountSetup } from "./BotAccountSetup";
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
    expect(markup).toContain("GitHub App client ID");
    expect(markup).toContain("Do not enter a secret or access token.");
    expect(markup).toContain("Set up GitHub CI webhook");
    expect(markup).toContain("Set up GitHub event webhook");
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
            repository: null,
          },
        ],
        prompt: null,
        repositories: [],
        githubConfigured: false,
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
            repository: "demo/api",
          },
        ],
        prompt: null,
        repositories: [],
        githubConfigured: false,
        remoteRevoked: false,
      },
    });
    expect(markup).toContain("demo/api");
    expect(markup).toContain("Read pull requests, checks and workflows");
    expect(markup).toContain("Read-only in direct bot chats.");
    expect(markup).toContain("Revoke from this bot");
  });
});
