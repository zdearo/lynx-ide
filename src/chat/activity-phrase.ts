import type { ToolActivity } from "@/bindings";
import { copy } from "@/ui-copy";

/** A tool's title is `Name: detail`; the detail is its command, path, pattern or address. */
export function toolParts(tool: ToolActivity) {
  const title = tool.title ?? tool.kind ?? "";
  const at = title.indexOf(": ");
  return at < 0
    ? { name: title, detail: "" }
    : { name: title.slice(0, at), detail: title.slice(at + 2) };
}

const fileName = (path: string) => path.split(/[/\\]/).pop() || path;

const SECRET =
  /(^|[/\\])(\.env(\.[\w-]+)?|id_rsa|id_ed25519)$|credential|secret|\.pem$/i;

/** `<app> --cli <tool> '<json>'`, how a bot reaches Lynx's own tools. */
const CLI = /\s--cli\s+([a-z0-9_]+)(?:\s+'([\s\S]*)')?/;

const at = (command: string) => (word: string) =>
  new RegExp(`(?:^|[;&|(]\\s*|\\$\\(\\s*)${word}(?:\\s|$)`).test(command);

/** What a shell command does, the hardest to undo first. */
function commandKind(command: string) {
  const runs = at(command);
  if (runs("(?:rm|rmdir|shred)") || runs("git\\s+clean")) return "delete";
  if (runs("git(?:\\s+-C\\s+\\S+)?\\s+push")) return "push";
  if (runs("(?:git\\s+merge|gh\\s+pr\\s+merge)")) return "merge";
  if (
    runs("(?:npm|bun|pnpm|yarn|cargo)\\s+publish") ||
    runs("gh\\s+release\\s+create")
  )
    return "publish";
  if (/(?:^|[\s/])\.env(?:\.[\w-]+)?(?:\s|$)/.test(command)) return "secrets";
  return null;
}

/** The pull request or issue a `gh` command names, with its repository when it says one. */
function github(command: string) {
  const found =
    /\bgh\s+(pr|issue)\s+(view|diff|checks|create|comment|list)\b\s*#?(\d+)?/.exec(
      command,
    );
  if (!found) return null;
  const [, what, verb, number] = found;
  const repo = /(?:--repo|-R)[=\s]+(\S+)/.exec(command)?.[1];
  return { what, verb, number, repo };
}

function cliPhrase(tool: string, args: string) {
  const text = copy.chat.activity;
  if (tool.startsWith("browser_")) return text.browser;
  const known = (text.tools as Record<string, string>)[tool];
  if (known) {
    const number = /"number"\s*:\s*(\d+)/.exec(args)?.[1];
    return number ? `${known} #${number}` : known;
  }
  return text.lynxTool;
}

/** What the bot is doing, in a sentence made here from the tool call, never by the model. */
export function activityPhrase(tool: ToolActivity): string {
  const text = copy.chat.activity;
  if (tool.kind === "image") return text.image;
  const { name, detail } = toolParts(tool);
  if (name === "Bash") {
    const cli = CLI.exec(detail);
    if (cli) return cliPhrase(cli[1]!, cli[2] ?? "");
    const kind = commandKind(detail);
    if (kind) return text[kind];
    const gh = github(detail);
    if (gh) return text.github(gh);
    if (at(detail)("git\\s+commit")) return text.commit;
    if (at(detail)("git\\s+(?:log|status|diff|show)")) return text.history;
    return text.command;
  }
  if (name === "Read")
    return detail && SECRET.test(detail)
      ? text.secretsIn(fileName(detail))
      : text.read(fileName(detail));
  if (name === "Edit" || name === "Write") return text.edit(fileName(detail));
  if (name === "Grep" || name === "Glob") return text.search;
  if (name === "WebSearch") return text.webSearch;
  if (name === "WebFetch")
    return text.fetch(/^https?:\/\/([^/]+)/.exec(detail)?.[1]);
  if (name === "Skill") return text.skill;
  if (name === "TodoWrite") return text.plan;
  const mcp = /^mcp__(.+?)__/.exec(name);
  if (mcp) return text.mcp(mcp[1]!);
  return text.other;
}

/** What the person is asked to allow. The exact command or path goes in the card's details. */
export function permissionPhrase(tool: ToolActivity): string {
  const ask = copy.chat.activity.ask;
  const { name, detail } = toolParts(tool);
  if (name === "Bash") {
    const kind = commandKind(detail);
    return kind ? ask[kind] : ask.command;
  }
  if (name === "Read" && SECRET.test(detail)) return ask.secrets;
  if (name === "Edit" || name === "Write") return ask.edit(fileName(detail));
  const mcp = /^mcp__(.+?)__/.exec(name);
  return mcp ? ask.mcp(mcp[1]!) : ask.other;
}
