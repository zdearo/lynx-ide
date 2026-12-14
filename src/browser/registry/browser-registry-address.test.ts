import { expect, test } from "vitest";
import { normalizeBrowserAddress } from "./browser-registry-address";

test.each([
  ["localhost:5173", "http://localhost:5173/"],
  ["127.0.0.1:4000/a", "http://127.0.0.1:4000/a"],
  ["[::1]:8080", "http://[::1]:8080/"],
  ["example.org", "https://example.org/"],
  ["about:blank", "about:blank"],
])("normalizes %s", (input, expected) => {
  expect(normalizeBrowserAddress(input)).toBe(expected);
});

test.each([
  "javascript:alert(1)",
  "file:///tmp/test",
  "data:text/html,test",
  "about:config",
  "java\nscript:alert(1)",
  "",
])("refuses %j", (input) => {
  expect(() => normalizeBrowserAddress(input)).toThrow();
});

test("search keeps the full query as a single parameter", () => {
  const input = "são paulo & café #1";
  const url = new URL(normalizeBrowserAddress(input));
  expect(url.protocol).toBe("https:");
  expect([...url.searchParams.values()]).toEqual([input]);
});
