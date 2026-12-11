import { create } from "zustand";

const KEY = "lynx.team.botThreads";
const LIMIT = 128;

function read(): Record<string, string> {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    if (!value || typeof value !== "object" || Array.isArray(value)) return {};
    return Object.fromEntries(
      Object.entries(value)
        .slice(-LIMIT)
        .filter(
          (entry): entry is [string, string] => typeof entry[1] === "string",
        ),
    );
  } catch {
    return {};
  }
}

export const useTeamBotThreads = create<Record<string, string>>(read);

export function bindTeamBotThread(member: string, thread: string) {
  useTeamBotThreads.setState((state) => {
    if (state[member] === thread) return state;
    const entries = Object.entries(state).filter(([id]) => id !== member);
    const next: Record<string, string> = Object.fromEntries(
      [...entries, [member, thread]].slice(-LIMIT),
    );
    try {
      localStorage.setItem(KEY, JSON.stringify(next));
    } catch {
      // A local binding still works without storage.
    }
    return next;
  }, true);
}

export function originThread(
  origin: string | null,
  bot: string,
): string | null {
  if (!origin) return null;
  const [kind, owner, id, extra] = origin.split(":");
  return kind === "bot" &&
    owner === bot &&
    id &&
    !id.startsWith("ch-") &&
    extra === undefined
    ? id
    : null;
}
