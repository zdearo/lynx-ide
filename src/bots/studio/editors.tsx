import { FlipHorizontalIcon } from "@phosphor-icons/react";
import type { AvatarDefinition } from "open-bot-avatar";
import { useRef, useState, type PointerEvent } from "react";

import {
  MOOD_RANGES,
  PRESET_MOODS,
  readShape,
  type ColorSpec,
  type MoodField,
  type MoodSpec,
} from "@/bots/bot-face";
import { stretchShape } from "@/bots/studio/shape-transform";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { copy } from "@/ui-copy";

export type Editing = { replace: boolean } & (
  | { kind: "shape"; draft: AvatarDefinition }
  | { kind: "mood"; draft: MoodSpec }
  | { kind: "color"; draft: ColorSpec }
);

/** A change that would break the contract is left out, so what is on screen can always be saved. */
function accepts(shape: AvatarDefinition) {
  return readShape(JSON.stringify(shape)).ok;
}

function moveEyes(
  draft: AvatarDefinition,
  eyes: Partial<AvatarDefinition["eyes"]>,
) {
  return { ...draft, eyes: { ...draft.eyes, ...eyes } };
}

/** The body seen flat, with the eyes to drag: what is edited is exactly what is saved. */
export function ShapeCanvas({
  draft,
  hex,
  eyeHex,
  onChange,
}: {
  draft: AvatarDefinition;
  hex: string;
  eyeHex: string;
  onChange: (draft: AvatarDefinition) => void;
}) {
  const svg = useRef<SVGSVGElement>(null);
  const grab = useRef<{ x: number; y: number } | null>(null);
  const { x, y, spacing, scale } = draft.eyes;

  function at(event: PointerEvent) {
    const box = svg.current!.getBoundingClientRect();
    return {
      x: ((event.clientX - box.left) / box.width) * 100,
      y: ((event.clientY - box.top) / box.height) * 100,
    };
  }

  function move(nextX: number, nextY: number) {
    const next = moveEyes(draft, {
      x: Math.round(nextX * 2) / 2,
      y: Math.round(nextY * 2) / 2,
    });
    if (accepts(next)) onChange(next);
  }

  return (
    <svg ref={svg} viewBox="0 0 100 100" className="size-44 touch-none">
      <path d={draft.body.path} fill={hex} />
      <g
        role="application"
        tabIndex={0}
        aria-label={copy.bots.studio.eyeCanvas}
        className="cursor-grab outline-none active:cursor-grabbing [&:focus-visible>rect]:stroke-ring"
        onPointerDown={(event) => {
          const point = at(event);
          grab.current = { x: point.x - x, y: point.y - y };
          event.currentTarget.setPointerCapture(event.pointerId);
        }}
        onPointerMove={(event) => {
          if (!grab.current) return;
          const point = at(event);
          move(point.x - grab.current.x, point.y - grab.current.y);
        }}
        onPointerUp={() => (grab.current = null)}
        onPointerCancel={() => (grab.current = null)}
        onKeyDown={(event) => {
          const step = {
            ArrowLeft: [-1, 0],
            ArrowRight: [1, 0],
            ArrowUp: [0, -1],
            ArrowDown: [0, 1],
          }[event.key];
          if (!step) return;
          event.preventDefault();
          move(x + step[0]!, y + step[1]!);
        }}
      >
        {[-1, 1].map((side) => (
          <rect
            key={side}
            x={x + (side * spacing) / 2 - 2 * scale}
            y={y - 5.5 * scale}
            width={4 * scale}
            height={11 * scale}
            rx={2 * scale}
            fill={eyeHex}
            strokeWidth={1.2}
          />
        ))}
      </g>
    </svg>
  );
}

function Slider({
  label,
  value,
  min,
  max,
  step,
  onChange,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  onChange: (value: number) => void;
}) {
  return (
    <label className="grid grid-cols-[1fr_auto] items-center gap-x-2 text-meta text-muted-foreground">
      <span className="truncate">{label}</span>
      <output className="tabular-nums">{Math.round(value * 100) / 100}</output>
      <input
        type="range"
        aria-label={label}
        value={value}
        min={min}
        max={max}
        step={step}
        onChange={(event) => onChange(Number(event.target.value))}
        className="col-span-2 h-6 w-full accent-foreground"
      />
    </label>
  );
}

const SLIDERS = "grid gap-x-4 gap-y-1 @[30rem]:grid-cols-2";

export function ShapeControls({
  draft,
  onChange,
}: {
  draft: AvatarDefinition;
  onChange: (draft: AvatarDefinition) => void;
}) {
  const text = copy.bots.studio;
  // Stretching is measured from the body as the editor opened it.
  const [size, setSize] = useState({ width: 1, height: 1 });
  const [refused, setRefused] = useState(false);

  function apply(next: AvatarDefinition) {
    const ok = accepts(next);
    setRefused(!ok);
    if (ok) onChange(next);
    return ok;
  }

  function stretch(width: number, height: number) {
    const next = stretchShape(draft, width / size.width, height / size.height);
    if (apply(next)) setSize({ width, height });
  }

  const eyes = (
    label: string,
    field: "x" | "y" | "spacing" | "scale",
    min: number,
    max: number,
    step: number,
  ) => (
    <Slider
      label={label}
      value={draft.eyes[field]}
      min={min}
      max={max}
      step={step}
      onChange={(value) => apply(moveEyes(draft, { [field]: value }))}
    />
  );

  return (
    <div className="grid gap-2">
      <div className={SLIDERS}>
        {eyes(text.eyeX, "x", 10, 90, 0.5)}
        {eyes(text.eyeY, "y", 10, 90, 0.5)}
        {eyes(text.spacing, "spacing", 6, 40, 0.5)}
        {eyes(text.eyeSize, "scale", 0.6, 1.8, 0.05)}
        <Slider
          label={text.width}
          value={size.width}
          min={0.6}
          max={1.4}
          step={0.02}
          onChange={(width) => stretch(width, size.height)}
        />
        <Slider
          label={text.height}
          value={size.height}
          min={0.6}
          max={1.4}
          step={0.02}
          onChange={(height) => stretch(size.width, height)}
        />
      </div>
      <Button
        type="button"
        variant="outline"
        className="justify-self-start"
        onClick={() => apply(stretchShape(draft, -1, 1))}
      >
        <FlipHorizontalIcon aria-hidden />
        {text.mirror}
      </Button>
      <p aria-live="polite" className="min-h-4 text-meta text-muted-foreground">
        {refused && text.refused}
      </p>
    </div>
  );
}

const STEPS: Partial<Record<MoodField, number>> = { tilt: 1, lift: 0.5 };

export function MoodEditor({
  draft,
  onChange,
}: {
  draft: MoodSpec;
  onChange: (draft: MoodSpec) => void;
}) {
  const text = copy.bots.studio;

  function set(field: MoodField, value: number) {
    const next = { ...draft, [field]: value };
    // The two eye shapes share one outline.
    if (field === "arc") next.slit = Math.min(next.slit, 1 - value);
    if (field === "slit") next.arc = Math.min(next.arc, 1 - value);
    onChange(next);
  }

  return (
    <div className="grid gap-3">
      <div
        role="group"
        aria-label={text.startFrom}
        className="flex flex-wrap items-center gap-1"
      >
        <span className="mr-1 text-meta text-muted-foreground">
          {text.startFrom}
        </span>
        {PRESET_MOODS.map((preset) => (
          <Button
            key={preset.id}
            type="button"
            variant="outline"
            onClick={() =>
              onChange({ ...preset, id: draft.id, name: preset.name })
            }
          >
            {preset.name}
          </Button>
        ))}
      </div>
      <div className={SLIDERS}>
        {(Object.keys(MOOD_RANGES) as MoodField[]).map((field) => (
          <Slider
            key={field}
            label={text.mood[field]}
            value={draft[field]}
            min={MOOD_RANGES[field][0]}
            max={MOOD_RANGES[field][1]}
            step={STEPS[field] ?? 0.05}
            onChange={(value) => set(field, value)}
          />
        ))}
      </div>
    </div>
  );
}

export function ColorEditor({
  draft,
  onChange,
}: {
  draft: ColorSpec;
  onChange: (draft: ColorSpec) => void;
}) {
  const text = copy.bots.studio;
  // What is being typed, which is not a colour until it is whole.
  const [typed, setTyped] = useState<string | null>(null);
  return (
    <div className="flex items-end gap-2">
      <input
        type="color"
        aria-label={text.pickColor}
        value={draft.hex}
        onChange={(event) => {
          setTyped(null);
          onChange({ ...draft, hex: event.target.value });
        }}
        className="h-7 w-14 cursor-pointer rounded-md bg-muted p-1"
      />
      <label className="grid gap-1.5 text-meta text-muted-foreground">
        {text.hex}
        <Input
          value={typed ?? draft.hex}
          maxLength={7}
          spellCheck={false}
          className="w-28 font-mono"
          onBlur={() => setTyped(null)}
          onChange={(event) => {
            const value = event.target.value;
            setTyped(value);
            if (/^#[0-9a-f]{6}$/i.test(value))
              onChange({ ...draft, hex: value.toLowerCase() });
          }}
        />
      </label>
    </div>
  );
}
