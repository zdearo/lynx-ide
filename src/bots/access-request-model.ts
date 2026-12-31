import type {
  AccessRequest,
  ChatMessage,
  ConfigurationChange,
} from "@/bindings";
import { copy } from "@/ui-copy";

/** One labeled field of a configuration change, as the person reviews it before approving. */
export interface DetailRow {
  label: string;
  value: string;
}

/** The fields of a configuration change, read from the change itself, not from the preview list. */
export function configurationRows(change: ConfigurationChange): DetailRow[] {
  const fields = copy.bots.access.configuration.fields;
  switch (change.operation) {
    case "updateInstructions":
      return [
        { label: fields.instructions, value: change.instructions.trim() },
      ];
    case "addSkill":
      return [
        // The bot may leave the name out; the folder below still says what is installed.
        { label: fields.name, value: change.name ?? "" },
        { label: fields.folder, value: change.path },
      ];
    case "addMcpUrl":
      return [
        { label: fields.name, value: change.name },
        { label: fields.url, value: change.url },
      ];
    case "addMcpCommand":
      return [
        { label: fields.name, value: change.name },
        { label: fields.command, value: change.command },
        {
          label: fields.arguments,
          // JSON keeps the boundaries of each argument visible, so a space inside one is not mistaken for two.
          value:
            (change.args ?? []).length > 0
              ? JSON.stringify(change.args)
              : fields.noArguments,
        },
      ];
    case "createBot":
      return [
        { label: fields.name, value: change.name },
        { label: fields.instructions, value: change.instructions.trim() },
      ];
    case "forBot":
      return [
        { label: fields.bot, value: change.bot },
        ...configurationRows(change.change),
      ];
    case "updateProfile":
      return [
        { label: fields.name, value: change.name ?? "" },
        { label: fields.title, value: change.title ?? "" },
        { label: fields.model, value: change.model ?? "" },
        {
          label: fields.face,
          value: [
            change.face?.shape,
            change.face?.color,
            change.face?.mood,
            change.face?.eyes,
          ]
            .filter(Boolean)
            .join(", "),
        },
      ].filter((row) => row.value !== "");
    case "updateSkill":
      return [
        { label: fields.name, value: change.name },
        { label: fields.description, value: change.description },
        { label: fields.body, value: change.body },
      ];
    case "removeSkill":
      return [{ label: fields.name, value: change.name }];
    case "deleteBot":
      return [];
    case "setSetting":
      return [{ label: change.key, value: change.value }];
  }
}

/** A stored request waits for its exact reply's text to finish visibly drawing. */
export function visibleDecisionMessages(
  messages: ChatMessage[],
  draining: Readonly<Record<string, number>>,
): ChatMessage[] {
  if (!Object.keys(draining).length) return messages;
  return messages.filter(({ request }) => {
    const after = request?.afterReply;
    return !after || typeof draining[after] !== "number";
  });
}

/** Whether the request still waits for an answer. A request without a state is one that waits. */
export function isPending(request: AccessRequest): boolean {
  return (request.state ?? "pending") === "pending";
}

/** A new bot appears in the list only after the approval, so the list is read again then. */
export function refreshesBotsAfter(
  request: AccessRequest | null | undefined,
  approve: boolean,
): boolean {
  return approve && request?.configuration?.operation === "createBot";
}
