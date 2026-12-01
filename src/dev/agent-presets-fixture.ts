import type { TerminalPreset } from "@/bindings";

/**
 * The presets the backend sends (`agents/terminal_presets.rs`), for the mock and the tests. Keep it
 * in step with the Rust list: the same ids, labels, commands and YOLO flags.
 */
export const AGENT_PRESETS_FIXTURE: readonly TerminalPreset[] = [
  {
    id: "shell",
    label: "Shell",
    command: null,
    kind: "shell",
    harness: null,
    yolo: null,
  },
  {
    id: "claude",
    label: "Claude Code",
    command: "claude",
    kind: "agent",
    harness: "claude",
    yolo: "--dangerously-skip-permissions",
  },
  {
    id: "codex",
    label: "Codex",
    command: "codex",
    kind: "agent",
    harness: "codex",
    yolo: "--dangerously-bypass-approvals-and-sandbox",
  },
  {
    id: "opencode",
    label: "OpenCode",
    command: "opencode",
    kind: "agent",
    harness: "opencode",
    yolo: "--auto",
  },
  {
    id: "omp",
    label: "OMP",
    command: "omp",
    kind: "agent",
    harness: "omp",
    yolo: "--auto-approve",
  },
];
