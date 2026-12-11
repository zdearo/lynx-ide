import { commands } from "@/bindings";
import type { TriggerApi } from "@/bots/triggers/trigger-model";
import { unwrap } from "@/lib/ipc-result";

export const botTriggerApi: TriggerApi = (botId, request) =>
  unwrap(commands.botsTriggers(botId, request));
