import { InfoIcon, TerminalIcon } from "@phosphor-icons/react";

import type { TerminalConfig } from "@/bindings";
import { terminalFontFamily } from "@/terminal/terminal-appearance";
import { resolveTerminalTheme } from "@/terminal/terminal-color-schemes";
import { copy } from "@/ui-copy";

function luminance(hex: string): number {
  const channels = [1, 3, 5].map((index) => {
    const srgb = Number.parseInt(hex.slice(index, index + 2), 16) / 255;
    return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
}

/** Like xterm, keep the sample readable even when text and background use different themes. */
function previewInk(background: string, ...choices: (string | undefined)[]) {
  const bg = luminance(background);
  return (
    [...choices, "#fafafa", "#0a0a0a"].find((hex) => {
      if (!hex) return false;
      const fg = luminance(hex);
      return (Math.max(fg, bg) + 0.05) / (Math.min(fg, bg) + 0.05) >= 4.5;
    }) ?? (bg < 0.179 ? "#ffffff" : "#000000")
  );
}

/** Example output only: follows the exact font and theme resolution used by xterm. */
export function TerminalSettingsPreview({
  terminal,
}: {
  terminal: TerminalConfig;
}) {
  const text = copy.settings.terminal.preview;
  const theme = resolveTerminalTheme(terminal);
  const foreground = previewInk(theme.background, theme.foreground);
  const green = previewInk(
    theme.background,
    theme.green,
    theme.brightGreen,
    foreground,
  );
  const blue = previewInk(
    theme.background,
    theme.blue,
    theme.brightBlue,
    foreground,
  );
  const prompt = (
    <>
      <span style={{ color: green }}>{text.repository}</span>{" "}
      <span style={{ color: blue }}>{text.branch}</span> {text.prompt}
    </>
  );

  return (
    <section aria-label={text.title} className="grid min-w-0 gap-2">
      <div className="flex items-start justify-between gap-2">
        <h3 className="text-ui font-semibold">{text.title}</h3>
        <span className="text-meta text-muted-foreground">{text.sample}</span>
      </div>
      <div className="min-w-0 overflow-hidden rounded-lg border border-hairline bg-sidebar">
        <div className="flex min-h-9 items-center justify-between gap-2 border-b border-hairline px-2.5 py-1.5 text-meta">
          <span className="flex items-center gap-2 whitespace-nowrap text-muted-foreground">
            <TerminalIcon aria-hidden className="size-3.5 shrink-0" />
            {text.window}
          </span>
          <span
            title={copy.settings.terminal.themes[terminal.colorScheme]}
            className="truncate rounded-sm border border-hairline px-1.5 py-0.5"
          >
            {copy.settings.terminal.themes[terminal.colorScheme]}
          </span>
        </div>
        <div
          data-terminal-settings-preview
          aria-hidden
          className="min-h-46 px-3.5 py-4 leading-relaxed wrap-anywhere"
          style={{
            color: foreground,
            backgroundColor: theme.background,
            fontFamily: terminalFontFamily(terminal.fontFamily),
            fontSize: terminal.fontSize,
          }}
        >
          <div>
            {prompt} {text.command}
          </div>
          <div>
            <span style={{ color: blue }}>{"\u00a0M"}</span> {text.modified}
          </div>
          <div>
            <span style={{ color: green }}>??</span> {text.untracked}
          </div>
          <div className="mt-[1lh]">
            {prompt}{" "}
            <span
              className="inline-block h-[1em] w-[0.54em] align-[-0.12em]"
              style={{ backgroundColor: foreground }}
            />
          </div>
        </div>
        <div className="flex items-start gap-1.5 px-2.5 py-2 text-meta text-muted-foreground">
          <InfoIcon aria-hidden className="mt-0.5 size-3.5 shrink-0" />
          <p>{text.applies}</p>
        </div>
      </div>
    </section>
  );
}
