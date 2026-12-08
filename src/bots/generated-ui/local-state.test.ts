import { describe, expect, it } from "vitest";

import { resolveProps } from "@/bots/generated-ui/local-state";
import { checkGeneratedUiSpec, withNodeIds } from "@/bots/generated-ui/spec";

const spec = {
  root: "cart",
  state: { price: 40, checked: false },
  elements: {
    cart: { type: "Stack", props: {}, children: ["table", "total"] },
    table: {
      type: "Table",
      props: { headers: ["Item", "Price"] },
      children: ["row"],
    },
    row: { type: "TableRow", props: {}, children: ["item-cell", "price-cell"] },
    "item-cell": { type: "TableCell", props: {}, children: ["item"] },
    "price-cell": { type: "TableCell", props: {}, children: ["price"] },
    item: {
      type: "Checkbox",
      props: { label: "Milk", bind: "/checked" },
      children: [],
    },
    price: {
      type: "NumberInput",
      props: { label: "Milk price", bind: "/price" },
      children: [],
    },
    total: {
      type: "Value",
      props: {
        label: "Total",
        value: { $computed: "sum", args: [{ $state: "/price" }, 24] },
      },
      children: [],
    },
  },
};

describe("generated UI local state", () => {
  it("resolves totals again after an input changes, with composed table cells", () => {
    const before = checkGeneratedUiSpec(spec);
    const after = checkGeneratedUiSpec({
      ...spec,
      state: { price: 50, checked: true },
    });
    expect(
      before.ok && withNodeIds(before.spec).elements.total.props.value,
    ).toBe(64);
    expect(after.ok && withNodeIds(after.spec).elements.total.props.value).toBe(
      74,
    );
  });

  it("rejects undeclared and invalid state references", () => {
    for (const state of [
      { checked: false },
      { price: 200, checked: false },
      { price: 12, checked: 1 },
    ]) {
      expect(checkGeneratedUiSpec({ ...spec, state }).ok).toBe(false);
    }
  });

  it("rejects nested, unknown and executable paths, and non-finite calculation results", () => {
    for (const value of [
      { $state: "/price/nested" },
      { $state: "/constructor" },
      { $template: "${/price}" },
      { $computed: "divide", args: [1, 0] },
    ]) {
      expect(() => resolveProps({ value }, spec.state)).toThrow();
    }
  });
});
