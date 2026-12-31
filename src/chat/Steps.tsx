import {
  BrainIcon,
  CaretRightIcon,
  CircleNotchIcon,
  FileTextIcon,
  GlobeIcon,
  MagnifyingGlassIcon,
  PencilSimpleIcon,
  TerminalWindowIcon,
  WarningCircleIcon,
  WrenchIcon,
} from "@phosphor-icons/react";
import { useState } from "react";

import { ChatImage } from "@/chat/ChatImage";
import { imageUrl } from "@/chat/prompt-images";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

import { activityPhrase } from "./activity-phrase";
import type { StepItem } from "./chat-transcript";
import { ENTER, Reveal } from "./Reveal";

const KIND_ICONS = {
  read: FileTextIcon,
  edit: PencilSimpleIcon,
  execute: TerminalWindowIcon,
  search: MagnifyingGlassIcon,
  fetch: GlobeIcon,
} as const;

const unfinished = (step: StepItem) =>
  step.kind === "tool" &&
  step.tool.status !== "completed" &&
  step.tool.status !== "failed";

/** One thought or tool call, in a line. */
export function StepLine({
  step,
  running = false,
  plain = false,
}: {
  step: StepItem;
  running?: boolean;
  /** Says what it does in a sentence instead of showing the call. */
  plain?: boolean;
}) {
  const failed = step.kind === "tool" && step.tool.status === "failed";
  const Icon = running
    ? CircleNotchIcon
    : failed
      ? WarningCircleIcon
      : step.kind === "thought"
        ? BrainIcon
        : (KIND_ICONS[step.tool.kind as keyof typeof KIND_ICONS] ?? WrenchIcon);
  const text =
    step.kind === "thought"
      ? (step.text.trim().split("\n").at(-1) ?? "")
      : plain
        ? activityPhrase(step.tool)
        : (step.tool.title ?? step.tool.kind ?? copy.chat.tool);
  return (
    <span
      className={cn(
        "flex min-w-0 items-center gap-2 text-nested text-muted-foreground",
        failed && "text-destructive",
      )}
    >
      <Icon
        aria-hidden
        className={cn(
          "size-3.5 shrink-0",
          running && "animate-spin text-agent motion-reduce:animate-none",
        )}
      />
      {step.kind === "thought" && (
        <span className="shrink-0">{copy.chat.thought}</span>
      )}
      {failed && <span className="sr-only">{copy.chat.failed}: </span>}
      <span
        className={cn(
          "truncate",
          step.kind === "tool" && !plain && "font-mono",
          running && "animate-pulse motion-reduce:animate-none",
        )}
      >
        {text}
      </span>
    </span>
  );
}

/**
 * The steps taken in a row, folded into the one in course; opening it lists them all.
 * `live` says the agent is still at these.
 */
export function Steps({
  steps,
  live,
  plain = false,
}: {
  steps: StepItem[];
  live: boolean;
  plain?: boolean;
}) {
  const [open, setOpen] = useState(false);
  // The list is only built once asked for, and then kept so closing has something to fold.
  const [listed, setListed] = useState(false);
  const current = steps.at(-1);
  if (!current) return null;
  const images = steps.flatMap((step) =>
    step.kind === "tool"
      ? (step.tool.images ?? []).map((image) => ({ image, tool: step.tool }))
      : [],
  );
  return (
    <div className="grid grid-cols-1 gap-1">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => {
          setListed(true);
          setOpen(!open);
        }}
        className="flex min-h-7 min-w-0 items-center gap-2 rounded-md bg-muted/40 px-2 text-left outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring"
      >
        {/* Keyed, so each new step comes in. */}
        <span key={steps.length} className={cn("min-w-0 flex-1", ENTER)}>
          <StepLine
            plain={plain}
            step={current}
            running={
              live && (unfinished(current) || current.kind === "thought")
            }
          />
        </span>
        {steps.length > 1 && (
          <span className="shrink-0 text-meta text-muted-foreground tabular-nums">
            {copy.chat.steps(steps.length)}
          </span>
        )}
        <CaretRightIcon
          aria-hidden
          className={cn(
            "size-3 shrink-0 text-muted-foreground transition-transform motion-reduce:transition-none",
            open && "rotate-90",
          )}
        />
      </button>
      <Reveal open={open}>
        <ul className="grid grid-cols-1 gap-1 py-1 pl-2">
          {(listed ? steps : []).map((step, index) => (
            <li key={index} className="min-w-0">
              {step.kind === "tool" && plain ? (
                <PlainStep step={step} />
              ) : step.kind === "tool" ? (
                <StepLine step={step} />
              ) : (
                <p className="text-nested whitespace-pre-wrap text-muted-foreground">
                  <span className="sr-only">{copy.chat.thought}: </span>
                  {step.text}
                </p>
              )}
            </li>
          ))}
        </ul>
      </Reveal>
      {images.length > 0 && (
        <div className="flex flex-wrap gap-2">
          {images.map(({ image, tool }, index) => (
            <ChatImage
              key={index}
              src={imageUrl(image)}
              alt={tool.title ?? copy.chat.imageTitle}
            />
          ))}
        </div>
      )}
    </div>
  );
}

/** A sentence that opens into the call behind it. */
function PlainStep({ step }: { step: Extract<StepItem, { kind: "tool" }> }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        aria-expanded={open}
        aria-label={copy.chat.technical(activityPhrase(step.tool))}
        onClick={() => setOpen(!open)}
        className="flex min-h-6 w-full min-w-0 items-center rounded-sm text-left outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring"
      >
        <StepLine step={step} plain />
      </button>
      {open && (
        <p className="max-h-40 overflow-auto pl-5 font-mono text-meta break-all whitespace-pre-wrap text-muted-foreground">
          {step.tool.title ?? step.tool.kind ?? copy.chat.tool}
        </p>
      )}
    </>
  );
}
