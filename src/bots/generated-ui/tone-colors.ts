import type { PropsOf } from "@/bots/generated-ui/catalog";

/** Tokens for graphics and text tones. Colours come from the theme, never raw values. */
export const TONE_COLOR: Record<PropsOf<"Rect">["tone"], string> = {
  default: "var(--foreground)",
  muted: "var(--muted-foreground)",
  added: "var(--diff-added)",
  modified: "var(--diff-modified)",
  removed: "var(--diff-removed)",
  agent: "var(--agent)",
  grid: "var(--border)",
};
