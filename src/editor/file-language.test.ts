import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { classHighlighter, highlightTree } from "@lezer/highlight";
import { describe, expect, it } from "vitest";

import {
  LANGUAGE_OPTIONS,
  languageNameFor,
  loadLanguage,
  resolveLanguage,
  type LanguageName,
} from "@/editor/file-language";
import { useEditorLanguageModes } from "@/editor/editor-language-modes";

const files = [
  ["src/App.tsx", "tsx"],
  ["lib/util.MJS", "javascript"],
  ["README.md", "markdown"],
  ["src-tauri/src/lib.rs", "rust"],
  ["app/Http/UserController.PHP", "php"],
  [".github/workflows/build.yml", "yaml"],
  ["Cargo.toml", "toml"],
  ["tools/setup.sh", "bash"],
  [".zshrc", "bash"],
  [".envrc", "bash"],
  ["deploy/Dockerfile.dev", "dockerfile"],
  ["dir/containerfile", "dockerfile"],
  [".env.example", "dotenv"],
  [".ENV.LOCAL", "dotenv"],
  ["GNUmakefile", "makefile"],
  ["db/init.SQL", "sql"],
  ["schema.xsd", "xml"],
  ["resources/views/welcome.BLADE.PHP", "blade"],
  ["src/Card.vue", "vue"],
  ["src/ui.scss", "scss"],
  ["project/tsconfig.test.json", "jsonc"],
  ["C:\\repo\\.vscode\\settings.json", "jsonc"],
  ["src/site.json", "json"],
  ["app/config.jsonc", "jsonc"],
  ["main.go", "go"],
  ["Main.java", "java"],
  ["src/driver.h", "c"],
  ["src/driver.cc", "cpp"],
  ["Gemfile", "ruby"],
  ["init.lua", "lua"],
  ["build.gradle.kts", "kotlin"],
  ["Program.cs", "csharp"],
  ["notes.txt", null],
  [".gitignore", null],
  ["README", null],
] as const;

const examples = {
  bash: 'echo "hello" # comment',
  c: "int total = 42;",
  cpp: "auto total = 42;",
  csharp: "namespace Hello { public class Sample {} }",
  dockerfile: "FROM debian:stable\nRUN echo hello",
  dotenv: 'APP_NAME="Owl # Studio"\n# comment\nPORT=3000',
  go: "package main\nfunc main() {}",
  java: "class Main { int total = 42; }",
  jsonc: '{\n  // comment\n  "name": "hello",\n}',
  kotlin: "fun main() { val total = 42 }",
  lua: "local total = 42",
  makefile: "NAME := lynx\nbuild:\n\t@echo $(NAME)",
  ruby: 'def run\n  puts "hello"\nend',
  scss: "$accent: red; .card { color: $accent; }",
  sql: "SELECT id FROM users WHERE id = 1;",
  toml: '[app]\nname = "lynx"',
  vue: '<template><p>{{ name }}</p></template><script setup lang="ts">const name: string = "Hello"</script>',
  xml: '<config title="lynx"/>',
  yaml: "jobs:\n  test:\n    runs-on: ubuntu-latest",
} satisfies Partial<Record<LanguageName, string>>;

async function tokens(name: LanguageName, text: string) {
  const state = EditorState.create({
    doc: text,
    extensions: [await loadLanguage(name)],
  });
  const tree = ensureSyntaxTree(state, text.length, 250);
  expect(tree).not.toBeNull();
  const highlighted: { value: string; style: string }[] = [];
  highlightTree(tree!, classHighlighter, (from, to, style) => {
    highlighted.push({ value: text.slice(from, to), style });
  });
  return highlighted;
}

describe("language modes", () => {
  it.each(files)("detects %s as %s", (file, expected) => {
    expect(languageNameFor(file)).toBe(expected);
  });
  it("overrides auto-detection without changing any other worktree's choice", () => {
    const { setMode } = useEditorLanguageModes.getState();
    setMode("/work/one", "app.ts", "plain");
    setMode("/work/two", "app.ts", "ruby");
    const modes = useEditorLanguageModes.getState().modes;
    expect(
      resolveLanguage("app.ts", modes["/work/one\u0000app.ts"]),
    ).toBeNull();
    expect(resolveLanguage("app.ts", modes["/work/two\u0000app.ts"])).toBe(
      "ruby",
    );
    setMode("/work/one", "app.ts", "auto");
    expect(
      useEditorLanguageModes.getState().modes["/work/one\u0000app.ts"],
    ).toBeUndefined();
    expect(resolveLanguage("app.ts", "auto")).toBe("typescript");
    setMode("/work/two", "app.ts", "auto");
  });
  it("can load every option and shares a parser load", async () => {
    expect(LANGUAGE_OPTIONS).toHaveLength(31);
    await Promise.all(LANGUAGE_OPTIONS.map(({ id }) => loadLanguage(id)));
    expect(loadLanguage("yaml")).toBe(loadLanguage("yaml"));
  });
  it.each(Object.entries(examples))(
    "highlights real %s content",
    async (id, sample) => {
      expect((await tokens(id as LanguageName, sample)).length).toBeGreaterThan(
        1,
      );
    },
  );
  it("does not use JSON's strict lexer for JSONC comments", async () => {
    const sample = '{\n // why\n "value": 12,\n}';
    const comment = (token: { style: string }) =>
      token.style.includes("comment");
    expect((await tokens("jsonc", sample)).some(comment)).toBe(true);
    expect((await tokens("json", sample)).some(comment)).toBe(false);
  });
});
