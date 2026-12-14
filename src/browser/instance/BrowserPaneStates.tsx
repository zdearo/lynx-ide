import type { ReactNode } from "react";
import {
  ArrowSquareOutIcon,
  BrowsersIcon,
  SpinnerGapIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";

import { Button } from "@/components/ui/button";
import { browserInstanceCopy } from "@/ui-copy/browser-instance";

const text = browserInstanceCopy.browserInstance.states;

function Centered({
  icon,
  title,
  body,
  children,
  role,
}: {
  icon?: ReactNode;
  title: string;
  body?: string;
  children?: ReactNode;
  role?: "alert" | "status";
}) {
  return (
    <div className="flex size-full min-h-0 flex-col items-center justify-center px-6 text-center">
      <div role={role} className="grid max-w-sm justify-items-center gap-2">
        {icon && (
          <span className="grid size-9 place-items-center rounded-lg border border-hairline bg-card text-muted-foreground">
            {icon}
          </span>
        )}
        <h2 className="text-ui font-semibold">{title}</h2>
        {body && <p className="text-nested text-muted-foreground">{body}</p>}
        {children && (
          <div className="mt-1 flex items-center gap-2">{children}</div>
        )}
      </div>
    </div>
  );
}

export function BrowserPaneEmptyState({ onNewTab }: { onNewTab: () => void }) {
  return (
    <Centered
      icon={<BrowsersIcon weight="regular" />}
      title={text.emptyTitle}
      body={text.emptyBody}
    >
      <Button type="button" size="sm" onClick={onNewTab}>
        {text.newTab}
      </Button>
    </Centered>
  );
}

export function BrowserPaneRestoredState({
  title,
  url,
  onRestore,
}: {
  title: string;
  url: string;
  onRestore: () => void;
}) {
  return (
    <Centered
      icon={<BrowsersIcon weight="regular" />}
      title={text.restoredTitle}
      body={text.restoredBody}
    >
      {url && (
        <p className="max-w-full truncate font-mono text-meta text-muted-foreground">
          {url}
        </p>
      )}
      <Button type="button" size="sm" onClick={onRestore}>
        {text.openTab}
      </Button>
      <span className="sr-only">{title}</span>
    </Centered>
  );
}

export function BrowserPaneLoadingState({
  label = text.loading,
}: {
  label?: string;
}) {
  return (
    <Centered
      icon={<SpinnerGapIcon className="animate-spin" />}
      title={label}
      role="status"
    />
  );
}

export function BrowserPaneErrorState({
  message,
  onRetry,
}: {
  message: string;
  onRetry: () => void;
}) {
  return (
    <Centered
      icon={<WarningCircleIcon />}
      title={text.errorTitle}
      body={message}
      role="alert"
    >
      <Button type="button" size="sm" variant="outline" onClick={onRetry}>
        {text.retry}
      </Button>
    </Centered>
  );
}

export function BrowserPaneDetachedState({
  onAttach,
}: {
  onAttach: () => void;
}) {
  return (
    <Centered
      icon={<ArrowSquareOutIcon />}
      title={text.detachedTitle}
      body={text.detachedBody}
    >
      <Button type="button" size="sm" variant="outline" onClick={onAttach}>
        {browserInstanceCopy.browserInstance.bar.attach}
      </Button>
    </Centered>
  );
}
