import {
  CheckCircleIcon,
  CircleNotchIcon,
  ClockIcon,
  FileTextIcon,
  FolderSimpleIcon,
  GitPullRequestIcon,
  UsersThreeIcon,
  XCircleIcon,
} from "@phosphor-icons/react";
import type { Components } from "react-markdown";

import { Button } from "@/components/ui/button";
import type { IconComponent } from "@/components/icons/icon-component";

/** The state is in the words; the icon only repeats it. */
const ICONS: Record<string, IconComponent> = {
  project: FolderSimpleIcon,
  worker: UsersThreeIcon,
  pr: GitPullRequestIcon,
  file: FileTextIcon,
  "status/ok": CheckCircleIcon,
  "status/running": CircleNotchIcon,
  "status/waiting": ClockIcon,
  "status/failed": XCircleIcon,
};

const CHIP =
  "inline-flex max-w-full items-center gap-1 rounded-sm bg-muted px-1 align-baseline text-meta";

/**
 * `[label](lynx:kind)` inside a sentence of a bot's reply. A button only sends its own label as the
 * person's answer: it authorizes nothing, and what is sent is what they read.
 */
export function withPieces(
  base: Components,
  onReply: ((text: string) => void) | undefined,
): Components {
  const Link = base.a as React.ComponentType<React.ComponentProps<"a">>;
  return {
    ...base,
    a: ({ href, children, node }) => {
      if (!href?.startsWith("lynx:"))
        return <Link href={href}>{children}</Link>;
      const target = href.slice("lynx:".length);
      if (target === "reply") {
        const label = textOf(node);
        return (
          <Button
            size="xs"
            variant="secondary"
            disabled={!onReply || !label}
            onClick={() => onReply?.(label)}
          >
            {children}
          </Button>
        );
      }
      if (target.startsWith("pr/https://"))
        return <Link href={target.slice(3)}>{children}</Link>;
      const kind = target.startsWith("status/")
        ? target
        : target.split("/")[0]!;
      const Icon = ICONS[kind];
      return (
        <span
          className={`${CHIP} ${kind === "file" ? "font-mono" : ""} ${kind === "value" ? "font-semibold tabular-nums" : ""}`}
        >
          {Icon && <Icon aria-hidden className="size-3.5 shrink-0" />}
          {children}
        </span>
      );
    },
  };
}

interface Node {
  value?: string;
  children?: Node[];
}

const textOf = (node: Node | undefined): string =>
  node?.value ?? node?.children?.map(textOf).join("") ?? "";
