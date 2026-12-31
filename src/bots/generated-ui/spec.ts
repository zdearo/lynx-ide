import { z } from "zod";

import { COMPONENTS, type ComponentName } from "@/bots/generated-ui/catalog";
import { LocalState, resolveProps } from "@/bots/generated-ui/local-state";

/** The Markdown fence info string that carries a UI spec in a bot reply. */
export const GENERATED_UI_FENCE = "lynx-ui";

export const LIMITS = {
  /** Characters of raw JSON accepted for one spec. */
  rawChars: 64_000,
  elements: 80,
  /** Levels of nesting, the root counting as 1. */
  depth: 8,
  children: 40,
  /** Characters of text across every string prop in one spec. */
  textChars: 12_000,
} as const;

const BLOCK: readonly ComponentName[] = [
  "Stack",
  "Row",
  "Card",
  "Heading",
  "Text",
  "Table",
  "Svg",
  "Form",
  "Checkbox",
  "Input",
  "Select",
  "Collapsible",
  "Switch",
  "Slider",
  "NumberInput",
  "Value",
  "Copy",
  "Divider",
  "Grid",
  "Icon",
  "Stat",
  "Badge",
  "Progress",
  "Timeline",
  "LinkCards",
];
const FIELD: readonly ComponentName[] = ["ChoiceField", "TextField"];
const GRAPHIC: readonly ComponentName[] = ["Line", "Rect", "Circle", "Label"];

/** Which component may hold which. Leaves hold nothing. */
const CHILDREN: Partial<Record<ComponentName, readonly ComponentName[]>> = {
  Stack: [...BLOCK, ...FIELD],
  Grid: [...BLOCK, ...FIELD],
  Row: [...BLOCK, ...FIELD],
  Card: [...BLOCK, ...FIELD],
  Collapsible: [...BLOCK, ...FIELD],
  Form: [...BLOCK, ...FIELD],
  Svg: GRAPHIC,
  Table: ["TableRow"],
  TableRow: ["TableCell"],
  TableCell: [...BLOCK, ...FIELD],
};

/** ASCII camelCase (no case folding), digits and hyphen. The form values are a plain object keyed by this. */
const ELEMENT_KEY = /^[a-z0-9-][a-zA-Z0-9-]{0,63}$/;

// Names like `constructor` or `toString` would read the built-in property, not a value, in the form state.
const ElementKey = z
  .string()
  .regex(ELEMENT_KEY)
  .refine((key) => !Object.hasOwn(Object.prototype, key), "name is reserved");

const ElementSchema = z.strictObject({
  type: z.string(),
  props: z.record(z.string(), z.unknown()),
  children: z.array(ElementKey).max(LIMITS.children),
});

const SpecSchema = z.strictObject({
  root: ElementKey,
  state: LocalState.optional(),
  elements: z.record(ElementKey, ElementSchema),
});

export interface GeneratedUiElement {
  type: ComponentName;
  props: Record<string, unknown>;
  children: string[];
}

/** A checked spec. Reactive properties are revalidated when local state changes. */
export interface GeneratedUiSpec {
  root: string;
  state?: LocalState;
  elements: Record<string, GeneratedUiElement>;
}

export type SpecCheck =
  { ok: true; spec: GeneratedUiSpec } | { ok: false; reason: string };

/** Sums every string in props, so one spec cannot carry an unbounded amount of text. */
function textLength(value: unknown): number {
  if (typeof value === "string") return value.length;
  if (Array.isArray(value))
    return value.reduce<number>((sum, item) => sum + textLength(item), 0);
  if (value && typeof value === "object") {
    return Object.values(value).reduce<number>(
      (sum, item) => sum + textLength(item),
      0,
    );
  }
  return 0;
}

function isComponent(type: string): type is ComponentName {
  return Object.prototype.hasOwnProperty.call(COMPONENTS, type);
}

/** Checks one spec value (already parsed from JSON). Fail-closed: any doubt is a reason to refuse. */
export function checkGeneratedUiSpec(value: unknown): SpecCheck {
  const shape = SpecSchema.safeParse(value);
  if (!shape.success)
    return {
      ok: false,
      reason: `shape: ${shape.error.issues[0]?.message ?? "invalid"}`,
    };
  const { root, state, elements: raw } = shape.data;
  const keys = Object.keys(raw);
  if (keys.length > LIMITS.elements)
    return { ok: false, reason: "too many elements" };
  if (!Object.hasOwn(raw, root))
    return { ok: false, reason: `root "${root}" is not an element` };

  const elements: Record<string, GeneratedUiElement> = Object.create(null);
  let characters = 0;
  for (const key of keys) {
    const element = raw[key];
    if (!element || !isComponent(element.type)) {
      return { ok: false, reason: `element "${key}": unknown type` };
    }
    let resolved: Record<string, unknown>;
    try {
      resolved = resolveProps(element.props, state ?? {});
    } catch {
      return {
        ok: false,
        reason: `element "${key}": invalid state expression`,
      };
    }
    const props = COMPONENTS[element.type].props.safeParse(resolved);
    if (!props.success) {
      const issue = props.error.issues[0];
      const where = issue?.path.length ? issue.path.join(".") : "props";
      return {
        ok: false,
        reason: `element "${key}" (${element.type}): ${where}: ${issue?.message ?? "invalid"}`,
      };
    }
    const values = props.data as Record<string, unknown>;
    const bind = values.bind;
    if (typeof bind === "string") {
      const data = state && state[bind.slice(1)];
      const valid = (() => {
        switch (element.type) {
          case "Checkbox":
          case "Switch":
            return typeof data === "boolean";
          case "Input":
            return typeof data === "string";
          case "Select":
            return (
              typeof data === "string" &&
              (data === "" || (values.options as string[]).includes(data))
            );
          default:
            return (
              typeof data === "number" &&
              data >= Number(values.min) &&
              data <= Number(values.max)
            );
        }
      })();
      if (!state || !Object.hasOwn(state, bind.slice(1)) || !valid) {
        return {
          ok: false,
          reason: `element "${key}": invalid control binding`,
        };
      }
    }
    characters += textLength(values);
    elements[key] = {
      type: element.type,
      props: state ? element.props : values,
      children: element.children,
    };
  }

  if (characters + textLength(state) > LIMITS.textChars)
    return { ok: false, reason: "too much text" };
  if (!BLOCK.includes(elements[root].type))
    return { ok: false, reason: "root must be a block" };

  // Walks from the root: each element reached once, no cycles, allowed parents, bounded depth.
  const reached = new Set<string>();
  const walk = (
    key: string,
    parent: ComponentName | null,
    depth: number,
    inForm: boolean,
    path: Set<string>,
  ): string | null => {
    if (path.has(key)) return `cycle through "${key}"`;
    if (reached.has(key))
      return `"${key}" is referenced by more than one element`;
    if (depth > LIMITS.depth) return "nesting too deep";
    const element = elements[key];
    const type = element.type;
    const allowed =
      parent === null
        ? BLOCK.includes(type)
        : (CHILDREN[parent]?.includes(type) ?? false);
    if (!allowed) return `${type} cannot be inside ${parent ?? "the root"}`;
    if (FIELD.includes(type) && !inForm) return `${type} must be inside a Form`;
    if (type === "Form" && inForm) return "a Form cannot be inside a Form";
    reached.add(key);
    path.add(key);
    for (const child of element.children) {
      if (!elements[child]) return `"${child}" does not exist`;
      const reason = walk(
        child,
        type,
        depth + 1,
        inForm || type === "Form",
        path,
      );
      if (reason) return reason;
    }
    path.delete(key);
    return null;
  };

  const reason = walk(root, null, 1, false, new Set());
  if (reason) return { ok: false, reason };
  if (reached.size !== keys.length)
    return { ok: false, reason: "elements not reachable from the root" };
  return { ok: true, spec: { root, elements, ...(state && { state }) } };
}

/** Types whose behaviour depends on their element key: a Form's reply and its fields' values. */
const IDENTIFIED: readonly ComponentName[] = [
  "Form",
  "ChoiceField",
  "TextField",
];

/**
 * A checked spec with an internal `nodeId` prop on each identified element, taken from its key in the
 * record. The bot never writes it: the schema refuses unknown props, so this is the only source.
 */
export function withNodeIds(spec: GeneratedUiSpec): GeneratedUiSpec {
  const elements: Record<string, GeneratedUiElement> = Object.create(null);
  for (const [key, element] of Object.entries(spec.elements)) {
    const schema = COMPONENTS[element.type].props;
    const props = spec.state
      ? schema.parse(resolveProps(element.props, spec.state))
      : element.props;
    elements[key] = {
      ...element,
      props: IDENTIFIED.includes(element.type)
        ? { ...props, nodeId: key }
        : props,
    };
  }
  return { root: spec.root, elements };
}

/** Parses a raw `lynx-ui` fence body. Returns null for anything that is not a valid spec. */
export function parseGeneratedUiSpec(raw: string): GeneratedUiSpec | null {
  if (raw.length > LIMITS.rawChars) return null;
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return null;
  }
  const check = checkGeneratedUiSpec(value);
  return check.ok ? check.spec : null;
}
