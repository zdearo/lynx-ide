import { describe, expect, it } from "vitest";

import {
  hookIdOf,
  normalizePublicOrigin,
  publicCopyUrl,
} from "./public-origin";

describe("public HTTPS origin preference", () => {
  it("normalizes a bare HTTPS origin and accepts empty as unset", () => {
    expect(normalizePublicOrigin("https://hooks.example.com")).toBe(
      "https://hooks.example.com",
    );
    expect(normalizePublicOrigin(" https://hooks.example.com/ ")).toBe(
      "https://hooks.example.com",
    );
    expect(normalizePublicOrigin("")).toBe("");
    expect(normalizePublicOrigin("   ")).toBe("");
  });

  it("rejects plaintext, paths, queries and credentials", () => {
    for (const value of [
      "http://hooks.example.com",
      "https://hooks.example.com/hooks/abc",
      "https://hooks.example.com?q=x",
      "https://user@hooks.example.com",
      "not a url",
    ]) {
      expect(normalizePublicOrigin(value), value).toBeNull();
    }
  });

  it("builds the copy URL from the global origin and falls back per connection", () => {
    const local = "http://127.0.0.1:47180/hooks/abc123";
    expect(publicCopyUrl("https://hooks.example.com", local, local)).toBe(
      "https://hooks.example.com/hooks/abc123",
    );
    expect(
      publicCopyUrl("", local, "https://own.example.com/hooks/abc123"),
    ).toBe("https://own.example.com/hooks/abc123");
    expect(hookIdOf(local)).toBe("abc123");
    expect(hookIdOf(undefined)).toBeUndefined();
    expect(hookIdOf(null)).toBeUndefined();
    expect(publicCopyUrl("https://hooks.example.com", null, local)).toBe(local);
  });
});
