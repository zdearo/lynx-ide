import { type ReactNode } from "react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/error-message";
import { copyDiagnostics } from "@/remote/machine-diagnostics";
import { machineCopy as copy } from "@/ui-copy/machines";

/** What happened, what is intact, the button that solves it and the diagnostics. */
export function MachineProblem({
  alias,
  status,
  message,
  detail,
  children,
}: {
  alias: string;
  status: string;
  message: string;
  detail?: string | null;
  children?: ReactNode;
}) {
  return (
    <div role="alert" className="grid gap-1 rounded-md bg-muted px-3 py-2">
      <p className="text-ui break-words text-destructive">{message}</p>
      {detail && (
        <p className="text-meta break-words text-muted-foreground">{detail}</p>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <p className="min-w-0 flex-1 text-meta text-muted-foreground">
          {copy.intact}
        </p>
        {children}
        <Button
          variant="ghost"
          size="xs"
          onClick={() =>
            void copyDiagnostics(alias, status, detail ?? message).then(
              () => toast.success(copy.diagnosticsCopied),
              (error: unknown) => toast.error(errorMessage(error)),
            )
          }
        >
          {copy.diagnostics}
        </Button>
      </div>
    </div>
  );
}
