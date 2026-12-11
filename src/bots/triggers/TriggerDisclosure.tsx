import type { ReactNode, Ref } from "react";
import { Collapsible } from "radix-ui";
import { CaretRightIcon } from "@/components/icons/line-icons";

export function TriggerDisclosure({
  title,
  summary,
  open,
  onOpenChange,
  triggerRef,
  children,
}: {
  title: string;
  summary?: string;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  triggerRef?: Ref<HTMLButtonElement>;
  children: ReactNode;
}) {
  return (
    <Collapsible.Root
      className="min-w-0"
      open={open}
      onOpenChange={onOpenChange}
    >
      <Collapsible.Trigger
        ref={triggerRef}
        className="group/trigger-disclosure flex min-h-9 w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-nested transition-colors hover:bg-muted/50 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
      >
        <CaretRightIcon
          aria-hidden="true"
          className="size-3.5 shrink-0 text-muted-foreground transition-transform group-aria-expanded/trigger-disclosure:rotate-90 motion-reduce:transition-none"
        />
        <span className="min-w-0 break-words">{title}</span>
        {summary && (
          <span
            className="ml-auto min-w-0 truncate text-meta text-muted-foreground"
            title={summary}
          >
            {summary}
          </span>
        )}
      </Collapsible.Trigger>
      <Collapsible.Content className="min-w-0 px-2.5 pt-1.5 pb-2.5">
        {children}
      </Collapsible.Content>
    </Collapsible.Root>
  );
}
