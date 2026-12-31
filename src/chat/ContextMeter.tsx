import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { copy } from "@/ui-copy";

import { chatKey, useChatStore } from "./chat-store";
import { emptyTranscript } from "./chat-transcript";

const COLORS = [
  "violet",
  "sky",
  "rose",
  "amber",
  "teal",
  "green",
  "indigo",
  "graphite",
] as const;

const color = (index: number) => `var(--bot-${COLORS[index % COLORS.length]})`;

const short = (tokens: number) =>
  tokens < 1000
    ? String(tokens)
    : `${(tokens / 1000).toFixed(tokens < 10_000 ? 1 : 0)}k`;

/** How full the conversation's context is; opens into what fills it and compacting. */
export function ContextMeter({ worktree }: { worktree: string }) {
  const chat = useChatStore((state) => chatKey(state, worktree));
  const { usage, usageHistory, busy } = useChatStore(
    (state) => state.transcripts[chat] ?? emptyTranscript,
  );
  if (!usage?.size) return null;
  const { used, size, cacheHit } = usage;
  const percent = Math.round((used / size) * 100);
  const categories = [...usage.categories].sort((a, b) => b.tokens - a.tokens);
  const points = usageHistory ?? [];
  const added = points.map((point, index) => point - (points[index - 1] ?? 0));
  const peak = Math.max(1, ...added.map(Math.abs));

  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button
          variant="ghost"
          aria-label={copy.chat.context.label(percent)}
          title={copy.chat.context.label(percent)}
          className="shrink-0 gap-1.5 px-1.5 text-muted-foreground tabular-nums"
        >
          <Ring percent={percent} />
          {short(used)}
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        aria-label={copy.chat.context.title}
        className="grid w-72 grid-cols-1 gap-2 p-3 text-meta tabular-nums"
      >
        <p className="flex items-center gap-2 text-muted-foreground">
          <Ring percent={percent} />
          <span className="text-ui text-foreground">{percent}%</span>
          <span>
            {short(used)} / {short(size)}
          </span>
          {cacheHit !== null && (
            <span className="ml-auto">
              {copy.chat.context.cacheHit(cacheHit)}
            </span>
          )}
        </p>
        <div aria-hidden className="flex h-1 overflow-hidden bg-muted">
          {(categories.length ? categories : [{ name: "", tokens: used }]).map(
            (category, index) => (
              <span
                key={category.name}
                style={{
                  width: `${(category.tokens / size) * 100}%`,
                  background: color(index),
                }}
              />
            ),
          )}
        </div>
        {categories.length > 0 && (
          <ul className="max-h-48 overflow-y-auto">
            {categories.map((category, index) => (
              <li key={category.name} className="flex h-6 items-center gap-2">
                <span
                  aria-hidden
                  className="size-2 shrink-0 rounded-sm"
                  style={{ background: color(index) }}
                />
                <span className="min-w-0 flex-1 truncate">{category.name}</span>
                <span>{short(category.tokens)}</span>
                <span className="w-9 text-right text-muted-foreground">
                  {Math.round((category.tokens / size) * 100)}%
                </span>
              </li>
            ))}
          </ul>
        )}
        {added.length > 1 && (
          <div className="grid gap-1">
            <p className="text-muted-foreground">
              {copy.chat.context.overTime}
            </p>
            {/* A drop, as after compacting, is drawn in the colour of what was removed. */}
            <div aria-hidden className="flex h-8 items-end gap-0.5">
              {added.map((tokens, index) => (
                <span
                  key={index}
                  title={`${tokens < 0 ? "−" : "+"}${short(Math.abs(tokens))}`}
                  className={
                    tokens < 0
                      ? "max-w-3 flex-1 bg-diff-removed"
                      : "max-w-3 flex-1 bg-muted-foreground/60"
                  }
                  style={{
                    height: `${Math.max(6, (Math.abs(tokens) / peak) * 100)}%`,
                  }}
                />
              ))}
            </div>
          </div>
        )}
        <Button
          variant="secondary"
          disabled={busy}
          // Each agent takes it as its own command.
          onClick={() =>
            void useChatStore.getState().send(worktree, "/compact")
          }
        >
          {copy.chat.context.compact}
        </Button>
      </PopoverContent>
    </Popover>
  );
}

function Ring({ percent }: { percent: number }) {
  return (
    <svg aria-hidden viewBox="0 0 16 16" className="size-4 -rotate-90">
      <circle
        cx="8"
        cy="8"
        r="6"
        fill="none"
        strokeWidth="2"
        className="stroke-muted-foreground/30"
      />
      <circle
        cx="8"
        cy="8"
        r="6"
        fill="none"
        strokeWidth="2"
        pathLength="100"
        strokeDasharray={`${Math.min(100, percent)} 100`}
        className="stroke-foreground"
      />
    </svg>
  );
}
