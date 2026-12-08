/** Refresh the bot's catalog tool after adding or changing components. */
import { writeFileSync } from "node:fs";
import uiSdk from "@ui-sdk/react/package.json";
import { z } from "zod";

import { COMPONENTS } from "../src/bots/generated-ui/catalog";

const adapters: Record<string, string> = {
  Checkbox: "checkbox",
  Collapsible: "collapsible",
  Divider: "separator",
  Input: "input",
  NumberInput: "number-input",
  Select: "select",
  Slider: "slider",
  Switch: "switch",
};

const components = Object.entries(COMPONENTS).map(([name, definition]) => ({
  name,
  description: definition.description,
  source: adapters[name] ? `@ui-sdk/react/${adapters[name]}` : "Lynx",
  props: z.toJSONSchema(definition.props),
}));

const sdk = Object.keys(uiSdk.exports)
  .filter((path) => path.startsWith("./") && !path.endsWith(".json"))
  .map((path) => {
    const entry = path.slice(2);
    return {
      module: `@ui-sdk/react/${entry}`,
      component:
        Object.keys(adapters).find((name) => adapters[name] === entry) ?? null,
    };
  })
  .sort((a, b) => a.module.localeCompare(b.module));

writeFileSync(
  new URL("../src/bots/generated-ui/catalog-manifest.json", import.meta.url),
  JSON.stringify({ components, sdk }, null, 2) + "\n",
);
