import type { BotHomeDocument, BotHomeFile } from "@/bindings";

export interface HomeDraft {
  base: BotHomeDocument;
  text: string;
}

/** Remembers only the current renderer session; drafts are never copied to browser storage. */
export function createHomeSession() {
  const drafts = new Map<string, HomeDraft>();
  const locations = new Map<string, BotHomeFile>();
  const key = (bot: string, file: BotHomeFile) =>
    JSON.stringify([bot, homeFileKey(file)]);
  return {
    location: (bot: string) => locations.get(bot),
    select(bot: string, file: BotHomeFile | null) {
      if (file) locations.set(bot, file);
      else locations.delete(bot);
    },
    draft: (bot: string, file: BotHomeFile) => drafts.get(key(bot, file)),
    write(bot: string, file: BotHomeFile, draft: HomeDraft) {
      if (draft.text === draft.base.text) drafts.delete(key(bot, file));
      else drafts.set(key(bot, file), draft);
    },
    clear(bot: string, file: BotHomeFile) {
      drafts.delete(key(bot, file));
    },
  };
}

export function homeFileKey(file: BotHomeFile) {
  switch (file.kind) {
    case "instructions":
    case "memory":
      return file.kind;
    case "topic":
      return `topic:${file.name}`;
    case "report":
      return `report:${file.name}:${file.version}`;
  }
}

export const homeSession = createHomeSession();
