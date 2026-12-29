import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
}

/**
 * A row of toggle buttons with one pressed. Buttons rather than tabs: a tab list would also count as
 * the terminals' tabs.
 */
export function SegmentedControl<T extends string>({
  label,
  options,
  value,
  onChange,
  fill = false,
}: {
  label: string;
  options: readonly SegmentOption<T>[];
  value: T;
  onChange: (value: T) => void;
  /** The options share the whole width equally. */
  fill?: boolean;
}) {
  return (
    <div
      role="group"
      aria-label={label}
      className={cn(
        "items-center gap-1",
        fill ? "grid auto-cols-fr grid-flow-col" : "flex",
      )}
    >
      {options.map((option) => (
        <Button
          key={option.value}
          type="button"
          variant="ghost"
          size="sm"
          aria-pressed={value === option.value}
          onClick={() => onChange(option.value)}
          className={cn(
            "px-2",
            value === option.value
              ? "bg-muted text-foreground"
              : "text-muted-foreground hover:text-foreground",
          )}
        >
          {option.label}
        </Button>
      ))}
    </div>
  );
}

/** View filters above a list; the pressed one is filled. */
export function FilterStrip<T extends string>({
  label,
  options,
  value,
  onChange,
  className,
}: {
  label: string;
  options: readonly SegmentOption<T>[];
  value: T;
  onChange: (value: T) => void;
  className?: string;
}) {
  return (
    <div
      role="group"
      aria-label={label}
      className={cn(
        "flex w-full shrink-0 items-center gap-1 px-2 py-1",
        className,
      )}
    >
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          aria-pressed={value === option.value}
          onClick={() => onChange(option.value)}
          className="h-7 rounded-md px-2 text-nested font-medium text-muted-foreground hover:text-foreground focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring aria-pressed:bg-muted aria-pressed:text-foreground"
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}
