import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { classHighlighter, highlightTree } from "@lezer/highlight";
import { describe, expect, it } from "vitest";

import {
  languageNameFor,
  loadLanguage,
  type LanguageName,
} from "@/editor/file-language";

const files = [
  ["src/App.tsx", "tsx"],
  ["lib/util.MJS", "javascript"],
  ["lib/core.mts", "typescript"],
  ["src/Widget.jsx", "jsx"],
  ["src/page.htm", "html"],
  ["src/base.css", "css"],
  ["bin/setup.py", "python"],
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

describe("automatic language detection", () => {
  it.each(files)("detects %s as %s", (file, expected) => {
    expect(languageNameFor(file)).toBe(expected);
  });
  it("loads all 31 detected languages and reuses a parser load", async () => {
    const detected = new Set(
      files.flatMap(([file]) => languageNameFor(file) ?? []),
    );
    expect(detected.size).toBe(31);
    await Promise.all([...detected].map(loadLanguage));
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
