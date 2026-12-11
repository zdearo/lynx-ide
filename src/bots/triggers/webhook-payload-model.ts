import type {
  WebhookPayloadConfig,
  WebhookFilter,
  WebhookScalar,
} from "@/bindings";

export const maxWebhookFilters = 8;
export const maxWebhookContextFields = 12;
const encoder = new TextEncoder();
const maxStringBytes = 512;

function textFits(value: string, max: number) {
  return !/[\uD800-\uDFFF]/u.test(value) && encoder.encode(value).length <= max;
}

export function validWebhookPointer(path: string) {
  return (
    path.startsWith("/") &&
    textFits(path, 160) &&
    path.split("/").length <= 11 &&
    !/[\p{Cc}]/u.test(path) &&
    !/~(?![01])/u.test(path)
  );
}

type JsonScalar = boolean | number | string | null;
function asScalar(value: unknown): JsonScalar | undefined {
  if (value === null || typeof value === "boolean") return value;
  if (
    typeof value === "number" &&
    Number.isFinite(value) &&
    Math.abs(value) <= Number.MAX_SAFE_INTEGER
  )
    return value;
  if (typeof value === "string" && textFits(value, maxStringBytes))
    return value;
}

function filterValid(filter: WebhookFilter) {
  if (!validWebhookPointer(filter.path)) return false;
  if (filter.op === "exists") return filter.value == null;
  const operand = filter.value;
  if (!operand) return false;
  if (operand.kind === "null") return true;
  return (
    typeof operand.value === operand.kind &&
    asScalar(operand.value) !== undefined
  );
}

export function validWebhookPayload(
  value: WebhookPayloadConfig | null | undefined,
) {
  if (!value) return true;
  return (
    value.filters.length + value.contextPaths.length > 0 &&
    value.filters.length <= maxWebhookFilters &&
    value.contextPaths.length <= maxWebhookContextFields &&
    value.filters.every(filterValid) &&
    value.contextPaths.every(validWebhookPointer) &&
    new Set(value.contextPaths).size === value.contextPaths.length
  );
}

export function compactWebhookPayload(
  value: WebhookPayloadConfig,
): WebhookPayloadConfig | null {
  return value.filters.length || value.contextPaths.length ? value : null;
}

export function parseWebhookSample(
  input: string,
): Record<string, unknown> | undefined {
  if (encoder.encode(input).length > 256 * 1024) return;
  try {
    const value: unknown = JSON.parse(input);
    return value && typeof value === "object" && !Array.isArray(value)
      ? (value as Record<string, unknown>)
      : undefined;
  } catch {
    return;
  }
}

function decodeKey(pointerPart: string) {
  return pointerPart.replaceAll("~1", "/").replaceAll("~0", "~");
}

function encodeKey(key: string) {
  return key.replaceAll("~", "~0").replaceAll("/", "~1");
}

function lookup(payload: Record<string, unknown>, path: string): unknown {
  let value: unknown = payload;
  for (const part of path.slice(1).split("/")) {
    const key = decodeKey(part);
    if (Array.isArray(value)) {
      if (!/^(?:0|[1-9][0-9]{0,9})$/.test(key)) return;
      value = value[Number(key)];
    } else {
      if (!value || typeof value !== "object" || !Object.hasOwn(value, key))
        return;
      value = (value as Record<string, unknown>)[key];
    }
  }
  return value;
}

export function pathInExampleLabel(path: string) {
  return path
    .slice(1)
    .split("/")
    .map(decodeKey)
    .map((key) => (key && !/[.[\]]/.test(key) ? key : JSON.stringify(key)))
    .join(".");
}

export function webhookSamplePaths(
  payload: Record<string, unknown>,
  scalarOnly: boolean,
) {
  const paths: string[] = [];
  function scan(value: unknown, parent: string, depth: number) {
    if (
      paths.length >= 100 ||
      depth > 10 ||
      value === null ||
      typeof value !== "object"
    )
      return;
    for (const [key, child] of Object.entries(value)) {
      if (paths.length >= 100) return;
      const path = `${parent}/${encodeKey(key)}`;
      if (!validWebhookPointer(path)) continue;
      if (!scalarOnly || asScalar(child) !== undefined) paths.push(path);
      scan(child, path, depth + 1);
    }
  }
  scan(payload, "", 1);
  return paths;
}

export function guidedContextFields(
  discovered: readonly string[],
  selected: readonly string[],
) {
  const found = new Set(discovered);
  return [
    ...new Set([...selected.filter((path) => !found.has(path)), ...discovered]),
  ].map((path) => ({ path, present: found.has(path) }));
}

export function previewWebhookPayload(
  payload: Record<string, unknown>,
  config: WebhookPayloadConfig | null | undefined,
) {
  if (!validWebhookPayload(config)) return;
  const match =
    config?.filters.every((filter) => {
      const raw = lookup(payload, filter.path);
      if (filter.op === "exists") return raw !== undefined;
      const actual = asScalar(raw);
      if (actual === undefined || !filter.value) return false;
      const expected = filter.value.kind === "null" ? null : filter.value.value;
      const equal = actual === expected;
      return filter.op === "equals" ? equal : !equal;
    }) ?? true;
  const context: Record<string, JsonScalar> = {};
  if (match) {
    for (const path of config?.contextPaths ?? []) {
      const value = asScalar(lookup(payload, path));
      if (value !== undefined) context[path] = value;
    }
  }
  return { match, context };
}

export function defaultFilterValue(kind: WebhookScalar["kind"]): WebhookScalar {
  switch (kind) {
    case "null":
      return { kind };
    case "boolean":
      return { kind, value: true };
    case "number":
      return { kind, value: 0 };
    default:
      return { kind, value: "" };
  }
}
