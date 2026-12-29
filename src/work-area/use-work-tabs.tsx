import type { ReactNode } from "react";
import { FileCodeIcon, TerminalWindowIcon } from "@phosphor-icons/react";

import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { requestCloseFile } from "@/editor/editor-actions";
import { useEditorStore } from "@/editor/editor-store";
import { requestCloseTerminal } from "@/terminal/terminal-actions";
import { useTerminalStore } from "@/terminal/terminal-store";
import { tabTitles } from "@/terminal/terminal-tab-title";

import { useWorkAreaStore, type TabKey } from "./work-area-store";
import { WORK_SECTIONS } from "./work-sections";

export interface WorkTab {
  key: TabKey;
  label: string;
  icon: ReactNode;
  title?: string;
  /** A temporary file tab. */
  preview?: boolean;
  dirty?: boolean;
  select: () => void;
  close: () => void;
  pin?: () => void;
}

/** Every tab of a worktree: its terminals, its open files and the sections opened. */
export function useWorkTabs(worktree: string): WorkTab[] {
  const sessions = useTerminalStore((state) => state.sessions);
  const files = useEditorStore((state) => state.files[worktree]);
  const sections = useWorkAreaStore((state) => state.sections);
  const own = sessions.filter((session) => session.worktreePath === worktree);
  const titles = tabTitles(own);
  const reveal = (key: TabKey) =>
    useWorkAreaStore.getState().reveal(worktree, key);
  return [
    ...own.map<WorkTab>((session) => ({
      key: `terminal:${session.id}`,
      label: titles.get(session.id) ?? session.shell,
      icon: session.harness ? (
        <AgentBrandIcon harness={session.harness} />
      ) : (
        <TerminalWindowIcon aria-hidden />
      ),
      select: () => useTerminalStore.getState().setActive(worktree, session.id),
      close: () => requestCloseTerminal(session.id),
    })),
    ...(files ?? []).map<WorkTab>((file) => ({
      key: `file:${file.path}`,
      label: file.name,
      title: file.path,
      preview: file.preview,
      dirty: file.dirty,
      icon: <FileCodeIcon aria-hidden />,
      select: () => useEditorStore.getState().show(worktree, file.path),
      close: () => requestCloseFile(worktree, file.path),
      pin: () => useEditorStore.getState().pin(worktree, file.path),
    })),
    ...sections.map<WorkTab>((id) => {
      const section = WORK_SECTIONS.find((entry) => entry.id === id)!;
      return {
        key: `section:${id}`,
        label: section.label,
        icon: <section.icon aria-hidden />,
        select: () => reveal(`section:${id}`),
        close: () => useWorkAreaStore.getState().closeSection(id),
      };
    }),
  ];
}
