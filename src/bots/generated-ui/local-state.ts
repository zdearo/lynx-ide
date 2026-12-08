import { z } from "zod";

const STATE_KEY = /^[a-z][a-z0-9-]{0,63}$/;
export const StatePath = z.string().regex(/^\/[a-z][a-z0-9-]{0,63}$/);
export const Scalar = z.union([
  z.number().finite().min(-1e12).max(1e12),
  z.string().max(4000),
  z.boolean(),
]);
export const LocalState = z
  .record(z.string().regex(STATE_KEY), Scalar)
  .refine((state) => Object.keys(state).length <= 80);
export type LocalState = z.infer<typeof LocalState>;
export type Scalar = z.infer<typeof Scalar>;

const stateRef = z.strictObject({ $state: StatePath });
const calculation = z.strictObject({
  $computed: z.enum(["sum", "multiply", "subtract", "divide", "concat"]),
  args: z.array(z.unknown()).min(1).max(40),
});

function compute(
  name: z.infer<typeof calculation>["$computed"],
  args: unknown[],
): Scalar {
  if (name === "concat") {
    const values = z.array(Scalar).parse(args);
    return Scalar.parse(values.join(""));
  }
  const numbers = z.array(z.number().finite()).parse(args);
  let result: number;
  switch (name) {
    case "sum":
      result = numbers.reduce((a, b) => a + b, 0);
      break;
    case "multiply":
      result = numbers.reduce((a, b) => a * b, 1);
      break;
    case "subtract":
    case "divide":
      if (numbers.length !== 2)
        throw new Error("calculation requires two values");
      result =
        name === "subtract" ? numbers[0] - numbers[1] : numbers[0] / numbers[1];
      break;
  }
  return Scalar.parse(result);
}

/** Resolves only the message's own scalar values and registered pure calculations. */
export function resolveProps(
  props: Record<string, unknown>,
  state: LocalState,
): Record<string, unknown> {
  function resolve(value: unknown, depth: number): unknown {
    if (depth > 8) throw new Error("property nesting is too deep");
    if (Array.isArray(value))
      return value.map((item) => resolve(item, depth + 1));
    if (!value || typeof value !== "object") return value;

    if (Object.hasOwn(value, "$state")) {
      const { $state: path } = stateRef.parse(value);
      const key = path.slice(1);
      if (!Object.hasOwn(state, key))
        throw new Error("unknown local state key");
      return state[key];
    }
    if (Object.hasOwn(value, "$computed")) {
      const expression = calculation.parse(value);
      return compute(
        expression.$computed,
        expression.args.map((item) => resolve(item, depth + 1)),
      );
    }
    // Other json-render directives are outside this renderer's contract.
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => {
        if (
          key.startsWith("$") ||
          key === "__proto__" ||
          key === "constructor" ||
          key === "prototype"
        ) {
          throw new Error("unsupported property key");
        }
        return [key, resolve(item, depth + 1)];
      }),
    );
  }
  return Object.fromEntries(
    Object.entries(props).map(([key, value]) => [key, resolve(value, 1)]),
  );
}
