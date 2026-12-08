import { CaretRightIcon } from "@/components/icons/line-icons";

/** A compact settings row that opens the section's focused configuration dialog. */
export function BotConfigRow({
  label,
  summary,
  onClick,
}: {
  label: string;
  summary: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className="flex min-h-10 w-full items-center gap-2 border-t border-border/60 px-1 text-left text-ui transition-colors hover:bg-muted/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      aria-haspopup="dialog"
      onClick={onClick}
    >
      <span className="font-medium">{label}</span>
      <span className="ml-auto truncate text-meta text-muted-foreground">
        {summary}
      </span>
      <CaretRightIcon
        aria-hidden
        className="size-3.5 shrink-0 text-muted-foreground"
      />
    </button>
  );
}
