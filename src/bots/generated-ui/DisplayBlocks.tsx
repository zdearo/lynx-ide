import {
  CalendarIcon,
  CheckCircleIcon,
  ClockIcon,
  CloudIcon,
  CloudLightningIcon,
  CloudRainIcon,
  CloudSunIcon,
  CurrencyDollarIcon,
  DropIcon,
  GitBranchIcon,
  InfoIcon,
  LightningIcon,
  MapPinIcon,
  MoonIcon,
  RocketLaunchIcon,
  StarIcon,
  SunIcon,
  ThermometerIcon,
  TrendDownIcon,
  TrendUpIcon,
  UserIcon,
  WarningIcon,
  WindIcon,
  XCircleIcon,
} from "@phosphor-icons/react";

import type { PropsOf } from "@/bots/generated-ui/catalog";
import { TONE_COLOR } from "@/bots/generated-ui/tone-colors";
import type { IconComponent } from "@/components/icons/icon-component";

const ICONS: Record<PropsOf<"Icon">["name"], IconComponent> = {
  sun: SunIcon,
  moon: MoonIcon,
  cloud: CloudIcon,
  "cloud-sun": CloudSunIcon,
  rain: CloudRainIcon,
  storm: CloudLightningIcon,
  drop: DropIcon,
  wind: WindIcon,
  thermometer: ThermometerIcon,
  check: CheckCircleIcon,
  error: XCircleIcon,
  warning: WarningIcon,
  info: InfoIcon,
  clock: ClockIcon,
  calendar: CalendarIcon,
  pin: MapPinIcon,
  "trend-up": TrendUpIcon,
  "trend-down": TrendDownIcon,
  money: CurrencyDollarIcon,
  branch: GitBranchIcon,
  star: StarIcon,
  lightning: LightningIcon,
  rocket: RocketLaunchIcon,
  user: UserIcon,
};

const ICON_SIZE = { sm: 16, md: 24, lg: 40 } as const;

export function BlockIcon({ name, tone, size }: PropsOf<"Icon">) {
  const Glyph = ICONS[name];
  return (
    <Glyph
      aria-hidden
      size={ICON_SIZE[size]}
      className="shrink-0"
      style={{ color: TONE_COLOR[tone] }}
    />
  );
}

export function Stat({ label, value, hint, icon, tone }: PropsOf<"Stat">) {
  return (
    <div className="flex min-w-0 items-center gap-3 rounded-md bg-muted/40 px-3 py-2">
      {icon && <BlockIcon name={icon} tone={tone} size="md" />}
      <div className="min-w-0">
        <p className="text-meta text-muted-foreground">{label}</p>
        <p
          className="text-2xl font-semibold tabular-nums"
          style={{ color: TONE_COLOR[tone] }}
        >
          {value}
        </p>
        {hint && <p className="text-meta text-muted-foreground">{hint}</p>}
      </div>
    </div>
  );
}

export function Badge({ text, tone }: PropsOf<"Badge">) {
  return (
    <span className="inline-flex w-fit items-center gap-1.5 rounded-sm bg-muted px-1.5 py-0.5 text-meta">
      <span
        aria-hidden
        className="size-1.5 rounded-full"
        style={{ background: TONE_COLOR[tone] }}
      />
      {text}
    </span>
  );
}

export function Progress({ label, value, tone }: PropsOf<"Progress">) {
  return (
    <div className="flex flex-col gap-1">
      <p className="flex justify-between gap-2 text-meta text-muted-foreground">
        <span>{label}</span>
        <span className="tabular-nums">{Math.round(value)}%</span>
      </p>
      <div
        role="progressbar"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={value}
        className="h-1.5 overflow-hidden rounded-full bg-muted"
      >
        <div
          className="h-full rounded-full"
          style={{ width: `${value}%`, background: TONE_COLOR[tone] }}
        />
      </div>
    </div>
  );
}

export function Timeline({ items }: PropsOf<"Timeline">) {
  return (
    <ol className="flex flex-col gap-2">
      {items.map((item, index) => (
        <li key={index} className="flex gap-2.5">
          <span
            aria-hidden
            className="mt-1.5 size-2 shrink-0 rounded-full"
            style={{ background: TONE_COLOR[item.tone] }}
          />
          <div className="min-w-0 flex-1">
            <p className="flex justify-between gap-2">
              <span>{item.title}</span>
              {item.time && (
                <span className="text-meta text-muted-foreground tabular-nums">
                  {item.time}
                </span>
              )}
            </p>
            {item.detail && (
              <p className="text-meta text-muted-foreground">{item.detail}</p>
            )}
          </div>
        </li>
      ))}
    </ol>
  );
}
