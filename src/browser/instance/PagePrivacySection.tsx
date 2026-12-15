import { EyeSlashIcon } from "@phosphor-icons/react";
import { useId, useState } from "react";

import { commands } from "@/bindings";
import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

interface PagePrivacySectionProps {
  page: number;
  /** False once the person typed, navigated or took the tab, until they share it again. */
  agentReadsPage: boolean;
}

/**
 * The privacy note of an agent's tab, above the page: when the person's input keeps the agent from
 * reading the tab, it says so and offers to share the page with the agent again.
 */
export function PagePrivacySection({
  page,
  agentReadsPage,
}: PagePrivacySectionProps) {
  const titleId = useId();
  const [sharing, setSharing] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const text = copy.browser.privacy;

  if (agentReadsPage) return null;

  const share = async () => {
    setFailure(null);
    setSharing(true);
    try {
      await unwrap(commands.browserPageShare(page));
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setSharing(false);
    }
  };

  return (
    <section
      aria-labelledby={titleId}
      className="shrink-0 border-b border-hairline bg-sidebar"
    >
      <h3 id={titleId} className="sr-only">
        {text.title}
      </h3>
      <div className="flex h-9 items-center gap-2 px-3">
        <p className="flex min-w-0 items-center gap-1.5 text-meta text-muted-foreground">
          <EyeSlashIcon aria-hidden className="size-3.5 shrink-0" />
          <span className="truncate">{text.waits}</span>
        </p>
        <Button
          size="xs"
          variant="outline"
          className="ml-auto shrink-0"
          disabled={sharing}
          onClick={() => void share()}
        >
          {text.share}
        </Button>
      </div>
      {failure !== null && (
        <p role="alert" className="px-3 pb-2 text-meta text-destructive">
          {failure}
        </p>
      )}
    </section>
  );
}
