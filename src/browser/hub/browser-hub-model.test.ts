import { expect, test } from "vitest";
import { displayUrl, namedProfileProblem } from "./browser-hub-model";

test.each(["default", "temporary", " default "])("reserves %s", (id) => {
  expect(namedProfileProblem(id)).toBe("reserved");
});
test.each(["..", ".", "invalid/path", "bad space", "X", "x".repeat(65)])(
  "refuses invalid named profile %s",
  (id) => {
    expect(namedProfileProblem(id)).toBe("invalid");
  },
);
test.each(["qa-01", "test.site", "_team", "x".repeat(64)])(
  "accepts named profile %s",
  (id) => {
    expect(namedProfileProblem(id)).toBeNull();
  },
);
test("gallery previews omit login material even for live URLs", () => {
  expect(
    displayUrl("https://user:password@example.org/ok?code=synthetic#token"),
  ).toBe("https://example.org/ok");
});
test("the gallery never renders a data document as an address", () => {
  expect(displayUrl("data:text/html,private")).toBe("");
  expect(displayUrl("about:blank")).toBe("");
});
