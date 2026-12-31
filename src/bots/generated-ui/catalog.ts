import { defineCatalog } from "@json-render/core";
import { schema } from "@json-render/react/schema";
import { z } from "zod";

import { ICON_NAMES } from "@/bots/generated-ui/icon-names";
import { StatePath } from "@/bots/generated-ui/local-state";

/** Colour choices for graphics and text. The names map to Lynx tokens, never to raw colours. */
const TONE = z.enum([
  "default",
  "muted",
  "added",
  "modified",
  "removed",
  "agent",
  "grid",
]);
const GAP = z.enum(["sm", "md", "lg"]);
const SHORT = (max: number) => z.string().min(1).max(max);
const COORD = z.number().min(0).max(800);
const BIND = { label: SHORT(120), bind: StatePath };
const NUMERIC = {
  ...BIND,
  min: z.number().finite().default(0),
  max: z.number().finite().default(100),
  step: z.number().positive().default(1),
};
const rangeWorks = ({ min, max }: { min: number; max: number }) => max > min;
const MARK_DETAIL = z
  .strictObject({ label: SHORT(120), value: SHORT(80) })
  .optional();

function distinct(values: string[]) {
  return new Set(values).size === values.length;
}

/**
 * The components a bot may use. Every prop is listed; anything else is refused.
 * The schemas validate plain values after any local state references are resolved.
 */
const ICON = z.enum(ICON_NAMES);
const HTTPS = z
  .string()
  .max(2000)
  .regex(/^https:\/\/[^\s]+$/);

export const COMPONENTS = {
  Grid: {
    props: z.strictObject({
      columns: z.number().int().min(2).max(4).default(2),
      gap: GAP.default("md"),
    }),
    description: "Blocks in equal columns.",
  },
  Icon: {
    props: z.strictObject({
      name: ICON,
      tone: TONE.default("default"),
      size: z.enum(["sm", "md", "lg"]).default("md"),
    }),
    description: "A decorative icon from the fixed list.",
  },
  Stat: {
    props: z.strictObject({
      label: SHORT(80),
      value: z.union([z.number().finite(), SHORT(24)]),
      hint: SHORT(120).optional(),
      icon: ICON.optional(),
      tone: TONE.default("default"),
    }),
    description: "One big number or word with a label.",
  },
  Badge: {
    props: z.strictObject({ text: SHORT(40), tone: TONE.default("muted") }),
    description: "A small coloured tag.",
  },
  Progress: {
    props: z.strictObject({
      label: SHORT(120),
      value: z.number().min(0).max(100),
      tone: TONE.default("agent"),
    }),
    description: "A labelled bar from 0 to 100.",
  },
  LinkCards: {
    props: z.strictObject({
      items: z
        .array(
          z.strictObject({
            title: SHORT(200),
            url: HTTPS,
            image: HTTPS.optional(),
            source: SHORT(60).optional(),
            summary: SHORT(300).optional(),
          }),
        )
        .min(1)
        .max(8),
    }),
    description:
      "Clickable cards with an optional image, for pages the person may open.",
  },
  Timeline: {
    props: z.strictObject({
      items: z
        .array(
          z.strictObject({
            title: SHORT(120),
            time: SHORT(40).optional(),
            detail: SHORT(300).optional(),
            tone: TONE.default("muted"),
          }),
        )
        .min(1)
        .max(20),
    }),
    description: "Ordered events or steps.",
  },
  Stack: {
    props: z.strictObject({ gap: GAP.default("md") }),
    description: "Vertical list of blocks.",
  },
  Row: {
    props: z.strictObject({
      gap: GAP.default("md"),
      wrap: z.boolean().default(false),
    }),
    description: "Horizontal list of blocks.",
  },
  Card: {
    props: z.strictObject({ title: SHORT(120).optional() }),
    description: "Bordered surface grouping blocks, with an optional title.",
  },
  Heading: {
    props: z.strictObject({
      text: SHORT(200),
      level: z.union([z.literal(2), z.literal(3)]).default(2),
    }),
    description: "A heading, level 2 or 3.",
  },
  Text: {
    props: z.strictObject({
      text: SHORT(4000),
      tone: z.enum(["default", "muted"]).default("default"),
    }),
    description: "A paragraph of plain text.",
  },
  Table: {
    props: z
      .strictObject({
        headers: z.array(SHORT(80)).max(8).default([]),
        rows: z
          .array(z.array(z.string().max(200)).max(8))
          .max(50)
          .default([]),
      })
      .superRefine((table, ctx) => {
        if (table.rows.some((row) => row.length !== table.headers.length)) {
          ctx.addIssue({
            code: "custom",
            message: "every row needs one cell per header",
          });
        }
      }),
    description:
      "Table with headers and TableRow children, or static text rows for older replies.",
  },
  TableRow: {
    props: z.strictObject({}),
    description: "A row inside a Table. Contains TableCell children.",
  },
  TableCell: {
    props: z.strictObject({
      heading: z.boolean().default(false),
      align: z.enum(["left", "right"]).default("left"),
    }),
    description:
      "A cell inside a TableRow. Compose text, checkboxes, inputs, and other blocks.",
  },
  Checkbox: {
    props: z.strictObject(BIND),
    description: "UI SDK checkbox bound to a boolean in this message.",
  },
  Switch: {
    props: z.strictObject(BIND),
    description: "UI SDK switch bound to a boolean in this message.",
  },
  Input: {
    props: z.strictObject({ ...BIND, placeholder: SHORT(120).optional() }),
    description: "UI SDK text input bound to text in this message.",
  },
  Select: {
    props: z.strictObject({
      ...BIND,
      options: z.array(SHORT(80)).min(1).max(24).refine(distinct),
    }),
    description:
      "UI SDK dropdown bound to one of its options. Empty text means nothing is selected.",
  },
  Collapsible: {
    props: z.strictObject({
      label: SHORT(120),
      initiallyOpen: z.boolean().default(false),
    }),
    description: "UI SDK disclosure containing arbitrary blocks.",
  },
  NumberInput: {
    props: z.strictObject(NUMERIC).refine(rangeWorks, "max must exceed min"),
    description: "UI SDK number input bound to a number in this message.",
  },
  Slider: {
    props: z
      .strictObject({ ...NUMERIC, unit: z.string().max(24).optional() })
      .refine(rangeWorks, "max must exceed min"),
    description: "UI SDK slider bound to a number in this message.",
  },
  Value: {
    props: z.strictObject({
      label: SHORT(120),
      value: z.union([z.number().finite(), z.string().max(200)]),
      currency: z.enum(["BRL", "USD", "EUR", "GBP"]).optional(),
      locale: z.enum(["pt-BR", "en-US", "es-ES", "fr-FR"]).default("en-US"),
      unit: z.string().max(24).optional(),
      digits: z.number().int().min(0).max(4).default(2),
    }),
    description:
      "Displays a value, optionally formatted as currency or with a unit. Can show a calculation.",
  },
  Copy: {
    props: z.strictObject({ label: SHORT(100), text: SHORT(4000) }),
    description:
      "Copies its (possibly calculated) text when the person clicks.",
  },
  Divider: {
    props: z.strictObject({}),
    description: "A horizontal separator built with UI SDK.",
  },
  Form: {
    props: z.strictObject({
      title: SHORT(120).optional(),
      submitLabel: SHORT(40),
    }),
    description:
      "Groups fields and one button; the button sends the chosen values as text.",
  },
  ChoiceField: {
    props: z
      .strictObject({
        label: SHORT(120),
        options: z.array(SHORT(80)).min(1).max(12),
        multiple: z.boolean().default(false),
      })
      .refine((field) => distinct(field.options), {
        message: "options must be distinct",
      }),
    description:
      "Pick one option (or several with multiple). Only inside Form.",
  },
  TextField: {
    props: z.strictObject({
      label: SHORT(120),
      placeholder: SHORT(120).optional(),
      multiline: z.boolean().default(false),
    }),
    description: "A text answer. Only inside Form.",
  },
  Svg: {
    props: z.strictObject({
      label: SHORT(120),
      width: z.number().int().min(40).max(800),
      height: z.number().int().min(40).max(600),
    }),
    description:
      "A drawing area; children are only Line, Rect, Circle and Label.",
  },
  Line: {
    props: z.strictObject({
      x1: COORD,
      y1: COORD,
      x2: COORD,
      y2: COORD,
      tone: TONE.default("default"),
      width: z.number().min(1).max(4).default(1),
    }),
    description: "A straight line inside Svg.",
  },
  Rect: {
    props: z.strictObject({
      x: COORD,
      y: COORD,
      width: COORD,
      height: COORD,
      tone: TONE.default("default"),
      detail: MARK_DETAIL,
    }),
    description: "A filled rectangle inside Svg, optionally inspectable.",
  },
  Circle: {
    props: z.strictObject({
      cx: COORD,
      cy: COORD,
      r: z.number().min(1).max(400),
      tone: TONE.default("default"),
      detail: MARK_DETAIL,
    }),
    description: "A filled circle inside Svg, optionally inspectable.",
  },
  Label: {
    props: z.strictObject({
      x: COORD,
      y: COORD,
      text: SHORT(80),
      tone: TONE.default("muted"),
    }),
    description: "A short text placed inside Svg.",
  },
} as const;

export type ComponentName = keyof typeof COMPONENTS;
export type PropsOf<K extends ComponentName> = z.infer<
  (typeof COMPONENTS)[K]["props"]
>;

/** The json-render catalog built from COMPONENTS; its component names are the list the guide documents. */
export const catalog = defineCatalog(schema, {
  components: COMPONENTS,
  actions: {},
});
