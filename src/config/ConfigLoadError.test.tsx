import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { ConfigLoadError } from "@/config/ConfigLoadError";
import { copy } from "@/ui-copy";

describe("ConfigLoadError", () => {
  it("says the settings could not be read, shows why, and offers to try again", () => {
    const markup = renderToStaticMarkup(
      createElement(ConfigLoadError, { message: "disk unavailable" }),
    );

    expect(markup).toContain(copy.configLoadError.title);
    expect(markup).toContain("disk unavailable");
    expect(markup).toContain(copy.configLoadError.retry);
  });
});
