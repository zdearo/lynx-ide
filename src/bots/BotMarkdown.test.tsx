import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { ChatMarkdown } from "@/bots/BotMarkdown";
import { TooltipProvider } from "@/components/ui/tooltip";

function render(children: string, wideReplies?: boolean) {
  return renderToStaticMarkup(
    <TooltipProvider>
      <ChatMarkdown wideReplies={wideReplies}>{children}</ChatMarkdown>
    </TooltipProvider>,
  );
}

describe("ChatMarkdown", () => {
  it("keeps the prose measure by default", () => {
    const markup = render("Uma resposta com texto suficiente para medir.");

    expect(markup).toContain("max-w-prose");
    expect(markup).toContain("min-w-0");
    expect(markup).toContain("break-words");
  });

  it("drops only the measure when wide replies are on", () => {
    const markup = render(
      "Uma resposta com texto suficiente para medir.",
      true,
    );

    expect(markup).not.toContain("max-w-prose");
    expect(markup).toContain("min-w-0");
    expect(markup).toContain("break-words");
  });

  it("keeps local horizontal scrolling for code when wide", () => {
    const markup = render(
      "```bash\numa-linha-bem-longa-sem-quebrar\n```",
      true,
    );

    expect(markup).toContain("overflow-x-auto");
  });
});
