import { inboxCopy } from "@/ui-copy/inbox";
import { sessionsCopy } from "@/ui-copy/sessions";
import { shellCopy } from "@/ui-copy/shell";
import { settingsCopy } from "@/ui-copy/settings";
import { browserCopy } from "@/ui-copy/browser";
import { filesCopy } from "@/ui-copy/files";
import { changesCopy } from "@/ui-copy/changes";
import { workspaceCopy } from "@/ui-copy/workspace";
import { terminalCopy } from "@/ui-copy/terminal";
import { usageCopy } from "@/ui-copy/usage";
import { botsCopy } from "@/ui-copy/bots";
import { teamCopy } from "@/ui-copy/team";
import { chatCopy } from "@/ui-copy/chat";
import { emulatorCopy } from "@/ui-copy/emulator";
import { windowsCopy } from "@/ui-copy/windows";
import { workAreaCopy } from "@/ui-copy/work-area";

/** Every user-facing string lives under src/ui-copy, one file per area, so the interface can be translated later. */
export const copy = {
  appName: "Lynx",
  ...workAreaCopy,
  ...inboxCopy,
  ...sessionsCopy,
  ...shellCopy,
  ...settingsCopy,
  ...browserCopy,
  ...filesCopy,
  ...changesCopy,
  ...workspaceCopy,
  ...terminalCopy,
  ...usageCopy,
  ...botsCopy,
  ...teamCopy,
  ...chatCopy,
  ...emulatorCopy,
  ...windowsCopy,
} as const;
