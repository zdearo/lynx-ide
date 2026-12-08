import { describe, expect, it } from "vitest";

import {
  checkGeneratedUiSpec,
  LIMITS,
  parseGeneratedUiSpec,
} from "@/bots/generated-ui/spec";

/** A small valid spec: a Form with one choice field. */
function formSpec(): Record<string, unknown> {
  return {
    root: "main",
    elements: {
      main: {
        type: "Form",
        props: { submitLabel: "Send" },
        children: ["prazo"],
      },
      prazo: {
        type: "ChoiceField",
        props: { label: "Prazo", options: ["Hoje", "Sexta"] },
        children: [],
      },
    },
  };
}

function reasonOf(value: unknown): string {
  const check = checkGeneratedUiSpec(value);
  if (check.ok) throw new Error("expected the spec to be refused");
  return check.reason;
}

/** A root Stack holding `children`, plus the extra elements the test needs. */
function withRoot(children: string[], elements: Record<string, unknown>) {
  return {
    root: "root",
    elements: { root: { type: "Stack", props: {}, children }, ...elements },
  };
}

const leaf = (type: string, props: Record<string, unknown>) => ({
  type,
  props,
  children: [],
});

describe("checkGeneratedUiSpec: accepts", () => {
  it("a valid form, filling the defaults into the props", () => {
    const check = checkGeneratedUiSpec(formSpec());
    expect(check.ok).toBe(true);
    if (check.ok) {
      expect(check.spec.elements.prazo.props).toEqual({
        label: "Prazo",
        options: ["Hoje", "Sexta"],
        multiple: false,
      });
    }
  });

  it("graphics inside an Svg, and a table whose rows match its headers", () => {
    const check = checkGeneratedUiSpec({
      root: "g",
      elements: {
        g: {
          type: "Svg",
          props: { label: "Dia", width: 100, height: 80 },
          children: ["r", "l"],
        },
        r: leaf("Rect", { x: 1, y: 2, width: 3, height: 4 }),
        l: leaf("Line", { x1: 0, y1: 0, x2: 9, y2: 9 }),
      },
    });
    expect(check.ok).toBe(true);
    expect(
      checkGeneratedUiSpec(
        withRoot(["t"], {
          t: leaf("Table", { headers: ["a", "b"], rows: [["1", "2"]] }),
        }),
      ).ok,
    ).toBe(true);
  });
});

describe("checkGeneratedUiSpec: refuses", () => {
  it("a shape outside root, elements and optional local state", () => {
    expect(reasonOf({ ...formSpec(), state: { price: [] } })).toMatch(/shape/);
    expect(reasonOf({ root: "main" })).toMatch(/shape/);
  });

  it("an element with extra keys (slots, visible, repeat)", () => {
    const spec = formSpec() as {
      elements: Record<string, Record<string, unknown>>;
    };
    spec.elements.prazo.visible = { $state: "/x" };
    expect(reasonOf(spec)).toMatch(/shape/);
  });

  it("an unknown component type", () => {
    expect(
      reasonOf(withRoot(["b"], { b: leaf("Button", { label: "x" }) })),
    ).toMatch(/unknown type/);
  });

  it("props outside the schema, and unknown props on known types", () => {
    expect(
      reasonOf(
        withRoot(["h"], { h: leaf("Heading", { text: "Oi", onClick: "x" }) }),
      ),
    ).toMatch(/Heading/);
    expect(
      reasonOf(
        withRoot(["h"], { h: leaf("Heading", { text: "Oi", level: 4 }) }),
      ),
    ).toMatch(/level/);
  });

  it("a state reference that was never declared by this message", () => {
    expect(
      reasonOf(
        withRoot(["h"], { h: leaf("Text", { text: { $state: "/secret" } }) }),
      ),
    ).toMatch(/invalid state expression/);
  });

  it("a missing root, or a root that is not an element", () => {
    expect(reasonOf({ root: "nope", elements: formSpec().elements })).toMatch(
      /root/,
    );
  });

  it("a child that does not exist", () => {
    expect(reasonOf(withRoot(["ghost"], {}))).toMatch(/does not exist/);
  });

  it("a cycle", () => {
    const spec = withRoot(["a"], {
      a: { type: "Card", props: {}, children: ["root"] },
    });
    expect(reasonOf(spec)).toMatch(/cycle|more than one/);
  });

  it("an element that is referenced by two parents", () => {
    const spec = withRoot(["a", "b"], {
      a: { type: "Card", props: {}, children: ["t"] },
      b: { type: "Card", props: {}, children: ["t"] },
      t: leaf("Text", { text: "x" }),
    });
    expect(reasonOf(spec)).toMatch(/more than one/);
  });

  it("an element nothing reaches from the root", () => {
    expect(
      reasonOf(withRoot([], { orfao: leaf("Text", { text: "x" }) })),
    ).toMatch(/not reachable/);
  });

  it("a field outside a Form", () => {
    expect(
      reasonOf(withRoot(["c"], { c: leaf("TextField", { label: "x" }) })),
    ).toMatch(/must be inside a Form/);
  });

  it("a Form inside a Form", () => {
    const spec = withRoot(["f"], {
      f: { type: "Form", props: { submitLabel: "a" }, children: ["g"] },
      g: { type: "Form", props: { submitLabel: "b" }, children: [] },
    });
    expect(reasonOf(spec)).toMatch(/Form cannot be inside a Form/);
  });

  it("a block placed inside an Svg, and a graphic outside an Svg", () => {
    expect(
      reasonOf(
        withRoot(["g"], {
          g: {
            type: "Svg",
            props: { label: "x", width: 50, height: 50 },
            children: ["t"],
          },
          t: leaf("Text", { text: "x" }),
        }),
      ),
    ).toMatch(/Text cannot be inside Svg/);
    expect(
      reasonOf(
        withRoot(["r"], {
          r: leaf("Rect", { x: 1, y: 1, width: 1, height: 1 }),
        }),
      ),
    ).toMatch(/Rect cannot be inside Stack/);
  });

  it("a leaf that lists children", () => {
    expect(
      reasonOf(
        withRoot(["t"], {
          t: { type: "Text", props: { text: "x" }, children: ["u"] },
          u: leaf("Text", { text: "y" }),
        }),
      ),
    ).toMatch(/Text cannot be inside Text/);
  });

  it("a root that is not a block", () => {
    expect(
      reasonOf({
        root: "r",
        elements: { r: leaf("Label", { x: 1, y: 1, text: "x" }) },
      }),
    ).toMatch(/root must be a block/);
  });

  it("a table row with the wrong number of cells", () => {
    expect(
      reasonOf(
        withRoot(["t"], {
          t: leaf("Table", { headers: ["a", "b"], rows: [["1"]] }),
        }),
      ),
    ).toMatch(/every row/);
  });

  it("a choice with duplicate options", () => {
    expect(
      reasonOf(
        withRoot(["f"], {
          f: { type: "Form", props: { submitLabel: "a" }, children: ["c"] },
          c: leaf("ChoiceField", { label: "x", options: ["a", "a"] }),
        }),
      ),
    ).toMatch(/distinct/);
  });

  it("coordinates and sizes outside their range, and non-integer sizes", () => {
    expect(
      reasonOf(
        withRoot(["g"], {
          g: {
            type: "Svg",
            props: { label: "x", width: 900, height: 50 },
            children: [],
          },
        }),
      ),
    ).toMatch(/width/);
    expect(
      reasonOf(
        withRoot(["g"], {
          g: {
            type: "Svg",
            props: { label: "x", width: 50.5, height: 50 },
            children: [],
          },
        }),
      ),
    ).toMatch(/height|width/);
    expect(
      reasonOf(
        withRoot(["g"], {
          g: {
            type: "Svg",
            props: { label: "x", width: 50, height: 50 },
            children: ["c"],
          },
          c: leaf("Circle", { cx: NaN, cy: 1, r: 1 }),
        }),
      ),
    ).toMatch(/cx|Circle/);
  });

  it("a key with characters outside the allowed set", () => {
    expect(
      reasonOf(
        withRoot(["Bad Key"], { "Bad Key": leaf("Text", { text: "x" }) }),
      ),
    ).toMatch(/shape/);
  });

  it("camelCase keys, as the root and as children, unchanged", () => {
    const spec = {
      root: "mainCard",
      elements: {
        mainCard: {
          type: "Card",
          props: { title: "Divisor" },
          children: ["porPessoa"],
        },
        porPessoa: leaf("Text", { text: "x" }),
      },
    };
    const check = checkGeneratedUiSpec(spec);
    expect(check.ok).toBe(true);
    if (check.ok)
      expect(Object.keys(check.spec.elements)).toEqual([
        "mainCard",
        "porPessoa",
      ]);
  });

  it("keys outside camelCase: a leading capital, an underscore, a dot", () => {
    for (const key of ["PorPessoa", "por_pessoa", "por.pessoa"]) {
      expect(
        reasonOf(withRoot([key], { [key]: leaf("Text", { text: "x" }) })),
        key,
      ).toMatch(/shape/);
    }
  });

  it("a key of 64 characters is accepted, 65 is refused", () => {
    const at = (size: number) => "a".repeat(size);
    expect(
      checkGeneratedUiSpec(
        withRoot([at(64)], { [at(64)]: leaf("Text", { text: "x" }) }),
      ).ok,
    ).toBe(true);
    expect(
      reasonOf(withRoot([at(65)], { [at(65)]: leaf("Text", { text: "x" }) })),
    ).toMatch(/shape/);
  });

  it("names built into JavaScript objects are refused as keys", () => {
    for (const key of ["constructor", "toString", "hasOwnProperty"]) {
      expect(
        reasonOf(withRoot([key], { [key]: leaf("Text", { text: "x" }) })),
        key,
      ).toMatch(/reserved/);
    }
  });

  it("more elements, more depth, or more text than the limits", () => {
    // LIMITS.elements texts in groups of 20 (each element takes at most 40 children), plus the groups and the root.
    const many: Record<string, unknown> = {};
    const groups: string[] = [];
    for (let group = 0; group * 20 < LIMITS.elements; group += 1) {
      const texts: string[] = [];
      for (let index = 0; index < 20; index += 1) {
        const name = `t${group}-${index}`;
        texts.push(name);
        many[name] = leaf("Text", { text: "x" });
      }
      many[`g${group}`] = { type: "Stack", props: {}, children: texts };
      groups.push(`g${group}`);
    }
    expect(reasonOf(withRoot(groups, many))).toMatch(/too many elements/);

    // Cards nested LIMITS.depth deep, under a Stack root: one level past the limit.
    const chain: Record<string, unknown> = { d0: leaf("Text", { text: "x" }) };
    for (let index = 1; index <= LIMITS.depth; index += 1) {
      chain[`d${index}`] = {
        type: "Card",
        props: {},
        children: [`d${index - 1}`],
      };
    }
    expect(reasonOf(withRoot([`d${LIMITS.depth}`], chain))).toMatch(/too deep/);

    // Four texts of the maximum size are 16 000 characters, over the 12 000 budget.
    const big: Record<string, unknown> = {};
    const bigNames = ["t0", "t1", "t2", "t3"];
    for (const name of bigNames)
      big[name] = leaf("Text", { text: "x".repeat(4000) });
    expect(reasonOf(withRoot(bigNames, big))).toMatch(/too much text/);
    expect(
      checkGeneratedUiSpec(
        withRoot(["t0"], { t0: leaf("Text", { text: "x".repeat(4000) }) }),
      ).ok,
    ).toBe(true);
  });
});

describe("parseGeneratedUiSpec", () => {
  it("parses a valid raw spec", () => {
    expect(parseGeneratedUiSpec(JSON.stringify(formSpec()))?.root).toBe("main");
  });

  it("returns null for bad JSON, oversized input, and anything refused", () => {
    expect(parseGeneratedUiSpec("{not json")).toBeNull();
    expect(parseGeneratedUiSpec("x".repeat(LIMITS.rawChars + 1))).toBeNull();
    expect(
      parseGeneratedUiSpec(
        JSON.stringify(withRoot(["b"], { b: leaf("Button", {}) })),
      ),
    ).toBeNull();
  });
});
