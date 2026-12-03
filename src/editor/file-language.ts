import { StreamLanguage, type StreamParser } from "@codemirror/language";
import type { Extension } from "@codemirror/state";

function legacy(parser: StreamParser<unknown>): Extension {
  return StreamLanguage.define(parser);
}

const loaders = {
  javascript: async () =>
    (await import("@codemirror/lang-javascript")).javascript(),
  typescript: async () =>
    (await import("@codemirror/lang-javascript")).javascript({
      typescript: true,
    }),
  jsx: async () =>
    (await import("@codemirror/lang-javascript")).javascript({ jsx: true }),
  tsx: async () =>
    (await import("@codemirror/lang-javascript")).javascript({
      jsx: true,
      typescript: true,
    }),
  json: async () => (await import("@codemirror/lang-json")).json(),
  jsonc: async () => {
    const { json } = await import("@codemirror/legacy-modes/mode/javascript");
    return legacy({
      ...json,
      name: "jsonc",
      languageData: {
        commentTokens: { line: "//", block: { open: "/*", close: "*/" } },
      },
    });
  },
  css: async () => (await import("@codemirror/lang-css")).css(),
  scss: async () => (await import("@codemirror/lang-sass")).sass(),
  html: async () => (await import("@codemirror/lang-html")).html(),
  markdown: async () => (await import("@codemirror/lang-markdown")).markdown(),
  php: async () => (await import("@codemirror/lang-php")).php(),
  blade: async () => (await import("@/editor/blade-language")).blade(),
  python: async () => (await import("@codemirror/lang-python")).python(),
  rust: async () => (await import("@codemirror/lang-rust")).rust(),
  yaml: async () => (await import("@codemirror/lang-yaml")).yaml(),
  toml: async () =>
    legacy((await import("@codemirror/legacy-modes/mode/toml")).toml),
  bash: async () =>
    legacy((await import("@codemirror/legacy-modes/mode/shell")).shell),
  dockerfile: async () =>
    legacy(
      (await import("@codemirror/legacy-modes/mode/dockerfile")).dockerFile,
    ),
  sql: async () => (await import("@codemirror/lang-sql")).sql(),
  xml: async () => (await import("@codemirror/lang-xml")).xml(),
  dotenv: async () => (await import("@/editor/dotenv-language")).dotenv(),
  makefile: async () => (await import("@/editor/makefile-language")).makefile(),
  vue: async () => (await import("@codemirror/lang-vue")).vue(),
  go: async () => (await import("@codemirror/lang-go")).go(),
  java: async () => (await import("@codemirror/lang-java")).java(),
  c: async () => (await import("@codemirror/lang-cpp")).cpp(),
  cpp: async () => (await import("@codemirror/lang-cpp")).cpp(),
  ruby: async () =>
    legacy((await import("@codemirror/legacy-modes/mode/ruby")).ruby),
  lua: async () =>
    legacy((await import("@codemirror/legacy-modes/mode/lua")).lua),
  kotlin: async () =>
    legacy((await import("@codemirror/legacy-modes/mode/clike")).kotlin),
  csharp: async () =>
    legacy((await import("@codemirror/legacy-modes/mode/clike")).csharp),
} satisfies Record<string, () => Promise<Extension>>;

export type LanguageName = keyof typeof loaders;
export type LanguageMode = LanguageName | "auto" | "plain";

const languages = {
  bash: ["Shell / Bash", "bash sh zsh"],
  blade: ["Blade", ""],
  c: ["C", "c h"],
  cpp: ["C++", "cpp cc cxx c++ hpp hh hxx h++"],
  csharp: ["C#", "cs csx"],
  css: ["CSS", "css"],
  dockerfile: ["Dockerfile", "dockerfile"],
  dotenv: ["Dotenv", "env"],
  go: ["Go", "go"],
  html: ["HTML", "html htm xhtml"],
  java: ["Java", "java"],
  javascript: ["JavaScript", "js mjs cjs"],
  json: ["JSON", "json"],
  jsonc: ["JSON with Comments", "jsonc code-workspace"],
  jsx: ["JSX", "jsx"],
  kotlin: ["Kotlin", "kt kts"],
  lua: ["Lua", "lua"],
  makefile: ["Makefile", "mk"],
  markdown: ["Markdown", "md markdown"],
  php: ["PHP", "php"],
  python: ["Python", "py pyi pyw"],
  ruby: ["Ruby", "rb rake gemspec"],
  rust: ["Rust", "rs"],
  scss: ["SCSS", "scss"],
  sql: ["SQL", "sql"],
  toml: ["TOML", "toml"],
  tsx: ["TSX", "tsx"],
  typescript: ["TypeScript", "ts mts cts"],
  vue: ["Vue", "vue"],
  xml: ["XML", "xml svg xsd xsl xslt"],
  yaml: ["YAML", "yaml yml"],
} satisfies Record<LanguageName, [string, string]>;

export const LANGUAGE_OPTIONS = (Object.keys(languages) as LanguageName[])
  .map((id) => ({ id, label: languages[id][0] }))
  .sort((a, b) => a.label.localeCompare(b.label, "en"));

export function languageLabel(name: LanguageName): string {
  return languages[name][0];
}

const BY_NAME = new Map<string, LanguageName>([
  ["dockerfile", "dockerfile"],
  ["containerfile", "dockerfile"],
  ["makefile", "makefile"],
  ["gnumakefile", "makefile"],
  [".env", "dotenv"],
  [".bashrc", "bash"],
  [".bash_profile", "bash"],
  [".zshrc", "bash"],
  [".zprofile", "bash"],
  [".profile", "bash"],
  [".envrc", "bash"],
  ["gemfile", "ruby"],
  ["rakefile", "ruby"],
  ["brewfile", "ruby"],
  ["tsconfig.json", "jsonc"],
  ["jsconfig.json", "jsonc"],
  ["deno.jsonc", "jsonc"],
]);

const BY_EXTENSION = new Map<string, LanguageName>();
for (const { id } of LANGUAGE_OPTIONS)
  for (const ext of languages[id][1].split(" ").filter(Boolean))
    BY_EXTENSION.set(ext, id);

export function languageNameFor(path: string): LanguageName | null {
  const name = (path.split(/[\\/]/).pop() ?? "").toLowerCase();
  const exact = BY_NAME.get(name);
  if (exact) return exact;
  if (name.endsWith(".blade.php")) return "blade";
  if (/^(?:dockerfile|containerfile)\..+/.test(name)) return "dockerfile";
  if (/^\.env\..+/.test(name)) return "dotenv";
  if (/^(?:ts|js)config\..+\.json$/.test(name)) return "jsonc";
  if (/(?:^|\/)\.vscode\/[^/]+\.json$/i.test(path.replaceAll("\\", "/")))
    return "jsonc";
  const dot = name.lastIndexOf(".");
  return dot <= 0 ? null : (BY_EXTENSION.get(name.slice(dot + 1)) ?? null);
}

export function resolveLanguage(
  path: string,
  mode: LanguageMode,
): LanguageName | null {
  return mode === "auto"
    ? languageNameFor(path)
    : mode === "plain"
      ? null
      : mode;
}

const loaded = new Map<LanguageName, Promise<Extension>>();

/** Load each mode on first use, sharing the result across both diff panes and edits. */
export function loadLanguage(name: LanguageName): Promise<Extension> {
  const cached = loaded.get(name);
  if (cached) return cached;
  const pending = loaders[name]().catch((error: unknown) => {
    loaded.delete(name);
    throw error;
  });
  loaded.set(name, pending);
  return pending;
}
