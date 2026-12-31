import { useHomeBotsStore } from "@/bots/home-bots-store";
import { useBotsStore } from "@/bots/bots-store";
import { botOfChat, channelOfChat, useChatStore } from "@/chat/chat-store";
import { pairOf } from "@/chat/chat-transcript";
import { useBrowserStore } from "@/browser/browser-store";
import { useEditorStore } from "@/editor/editor-store";
import { useInboxStore } from "@/inbox/inbox-store";
import { useTerminalStore } from "@/terminal/terminal-store";
import { useNavigationStore } from "@/navigation/navigation-store";
import { useWindowStore } from "@/windows/window-store";
import { ownerOfWorktree } from "@/windows/window-ownership";
import { projectScopes } from "@/workspace/projects/project-scopes";
import { useWorkspaceStore } from "@/workspace/workspace-store";

/** Takes the user to where an inbox item happened: its workspace, worktree and terminal. */
export function revealInProject(
  path: string,
  { sessionId, chatId }: { sessionId?: string; chatId?: string } = {},
) {
  const bot = chatId ? botOfChat(chatId) : undefined;
  if (bot) {
    useInboxStore.getState().select(null);
    useNavigationStore.getState().showProjects(true, true);
    useHomeBotsStore.getState().show(bot);
    const thread = chatId!.split(":")[2];
    if (thread) useBotsStore.getState().selectThread(bot, thread);
    return;
  }
  const channel = chatId ? channelOfChat(chatId) : undefined;
  const pair = pairOf(channel ?? "");
  if (pair) {
    // It opens over the first bot's conversation, whichever thread that is.
    revealInProject(path, { chatId: `bot:${pair[0]}:` });
    useChatStore.getState().openPrivate(`bot:${pair[0]}:`, pair);
    return;
  }
  if (channel) {
    useInboxStore.getState().select(null);
    useNavigationStore.getState().showProjects(true, true);
    useHomeBotsStore.getState().showChannel(channel);
    return;
  }
  const { repos, folders, worktrees } = useWorkspaceStore.getState();
  const windows = useWindowStore.getState();
  const owner = ownerOfWorktree(
    windows.windows,
    { repos, folders, worktrees },
    path,
  );
  if (owner !== windows.label) {
    void windows.focus(owner).catch(() => undefined);
    return;
  }
  useInboxStore.getState().select(null);
  useNavigationStore.getState().showProjects(true, true);
  useBrowserStore.getState().setOpen(false);
  useEditorStore.getState().show(path, null);
  const repo = repos.find((entry) =>
    worktrees[entry.id]?.some((worktree) => worktree.path === path),
  );
  if (repo) {
    const scope = projectScopes(folders, repos).byRepo.get(repo.id) ?? null;
    useWorkspaceStore.getState().switchWorkspace(scope);
  }
  useWorkspaceStore.getState().selectWorktree(path);
  useHomeBotsStore.getState().leave();
  const chats = useChatStore.getState();
  const chat = chats.chats.find((entry) => entry.id === chatId);
  if (chat) chats.open(chat);
  else if (chatId && chats.workers[chatId])
    chats.open({ id: chatId, worktree: path });
  if (sessionId) {
    useTerminalStore.getState().setActive(path, sessionId);
  }
}
