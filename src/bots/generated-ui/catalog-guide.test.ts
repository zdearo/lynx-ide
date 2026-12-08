import { describe, expect, it } from "vitest";
import { z } from "zod";

import guide from "@/bots/generated-ui/catalog-guide.txt?raw";
import { COMPONENTS, type ComponentName } from "@/bots/generated-ui/catalog";
import manifest from "@/bots/generated-ui/catalog-manifest.json";
import { parseGeneratedUiSpec } from "@/bots/generated-ui/spec";

/** The samples in the guide: each one sits between a `--- spec` line and a `--- fim` line. */
function samples(): string[] {
  return [...guide.matchAll(/^--- spec\n([\s\S]*?)\n--- fim$/gm)].map(
    (match) => match[1],
  );
}

describe("catalog-guide.txt stays in step with the catalog", () => {
  it("publishes the renderer's contract for every component", () => {
    expect(manifest.components.map(({ name }) => name)).toEqual(
      Object.keys(COMPONENTS),
    );
    for (const component of manifest.components) {
      const definition = COMPONENTS[component.name as ComponentName];
      expect(component.props, component.name).toEqual(
        z.toJSONSchema(definition.props),
      );
    }
  });

  it("only reports SDK adapters the renderer can use", () => {
    for (const entry of manifest.sdk) {
      if (entry.component) {
        expect(manifest.components).toContainEqual(
          expect.objectContaining({
            name: entry.component,
            source: entry.module,
          }),
        );
      }
    }
    expect(
      manifest.sdk.some(({ component }) => component === null),
    ).toBeTruthy();
  });

  it("has samples, and every sample is a spec the renderer accepts", () => {
    const found = samples();
    expect(found.length).toBeGreaterThanOrEqual(4);
    for (const raw of found) {
      expect(parseGeneratedUiSpec(raw), raw.slice(0, 80)).not.toBeNull();
    }
  });
});
