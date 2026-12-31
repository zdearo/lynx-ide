import { useState } from "react";

import { EMPTY_FACE } from "@/bots/bot-face";
import { AvatarStudio } from "@/bots/studio/AvatarStudio";
import { copy } from "@/ui-copy";

/** Where looks are tried on and made; a bot picks its own in its Appearance. */
export function AvatarStudioSettings() {
  const [face, setFace] = useState(EMPTY_FACE);
  return (
    <AvatarStudio
      name={copy.bots.studio.sampleName}
      seed="studio-sample"
      color="sky"
      face={face}
      onChange={setFace}
      manage
    />
  );
}
