import { useEffect, useLayoutEffect, useRef, useState } from "react";

import { CaretRightIcon, XIcon } from "@/components/icons/line-icons";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { browserInstanceCopy } from "@/ui-copy/browser-instance";

import type {
  BrowserInstanceActions,
  BrowserInstanceActionResult,
} from "./browser-instance-actions";

const copy = browserInstanceCopy.browserInstance;

function fire(result: BrowserInstanceActionResult): void {
  if (result && typeof result.then === "function") {
    void Promise.resolve(result).catch(() => {});
  }
}

export interface BrowserFindBarProps {
  page: number;
  actions: BrowserInstanceActions;
  /** Changes whenever the shortcut asks to focus and select the field again. */
  focusRequest: number;
  onClose: () => void;
}

/** In-page find bar: live search, match case, next/previous and close. */
export function BrowserFindBar({
  page,
  actions,
  focusRequest,
  onClose,
}: BrowserFindBarProps) {
  const inputRef = useRef<HTMLInputElement>(null);
  const composingRef = useRef(false);
  const latest = useRef({ page, actions });
  const [text, setText] = useState("");
  const [matchCase, setMatchCase] = useState(false);

  useLayoutEffect(() => {
    latest.current = { page, actions };
  }, [actions, page]);

  useLayoutEffect(() => {
    const input = inputRef.current;
    if (!input) return;
    input.focus({ preventScroll: true });
    input.select();
  }, [focusRequest]);

  useEffect(() => {
    return () => {
      const current = latest.current;
      fire(current.actions.stopFind(current.page));
    };
  }, []);

  const stop = () => {
    fire(actions.stopFind(page));
  };

  const find = (
    value: string,
    nextMatchCase: boolean,
    forward: boolean,
    findNext: boolean,
  ) => {
    if (value === "") {
      stop();
      return;
    }
    fire(actions.findInPage(page, value, forward, nextMatchCase, findNext));
  };

  const handleChange = (value: string) => {
    setText(value);
    if (composingRef.current) return;
    find(value, matchCase, true, false);
  };

  const toggleMatchCase = () => {
    const next = !matchCase;
    setMatchCase(next);
    if (text !== "") {
      fire(actions.findInPage(page, text, true, next, false));
    }
  };

  const step = (forward: boolean) => {
    if (text === "") return;
    fire(actions.findInPage(page, text, forward, matchCase, true));
  };

  return (
    <div
      role="search"
      aria-label={copy.find.label}
      data-browser-find-bar=""
      className="flex h-9 shrink-0 items-center gap-0.5 border-b border-hairline bg-sidebar px-1.5"
    >
      <Input
        ref={inputRef}
        aria-label={copy.find.label}
        aria-keyshortcuts="Control+F Meta+F"
        placeholder={copy.find.placeholder}
        value={text}
        className="h-7 min-w-0 flex-1 rounded-md border-hairline bg-background font-mono text-nested shadow-none"
        spellCheck={false}
        autoComplete="off"
        onChange={(event) => handleChange(event.target.value)}
        onFocus={(event) => event.target.select()}
        onCompositionStart={() => {
          composingRef.current = true;
        }}
        onCompositionEnd={(event) => {
          composingRef.current = false;
          const value = event.currentTarget.value;
          setText(value);
          find(value, matchCase, true, false);
        }}
        onKeyDown={(event) => {
          if (
            event.nativeEvent.isComposing ||
            event.nativeEvent.keyCode === 229
          ) {
            return;
          }
          if (event.key === "Enter") {
            event.preventDefault();
            event.stopPropagation();
            step(!event.shiftKey);
            return;
          }
          if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            onClose();
          }
        }}
      />
      <Tooltip>
        <TooltipTrigger asChild>
          <Button
            type="button"
            size="xs"
            variant={matchCase ? "secondary" : "ghost"}
            aria-label={copy.find.matchCase}
            aria-pressed={matchCase}
            className="h-7 shrink-0 px-1.5 font-semibold"
            onMouseDown={(event) => event.preventDefault()}
            onClick={toggleMatchCase}
          >
            Aa
          </Button>
        </TooltipTrigger>
        <TooltipContent>{copy.find.matchCase}</TooltipContent>
      </Tooltip>
      <TooltipIconButton
        label={copy.find.previous}
        shortcut={copy.find.previousShortcut}
        aria-keyshortcuts="Shift+Enter"
        disabled={text === ""}
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => step(false)}
      >
        <CaretRightIcon className="rotate-180" />
      </TooltipIconButton>
      <TooltipIconButton
        label={copy.find.next}
        shortcut={copy.find.nextShortcut}
        aria-keyshortcuts="Enter"
        disabled={text === ""}
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => step(true)}
      >
        <CaretRightIcon />
      </TooltipIconButton>
      <TooltipIconButton
        label={copy.find.close}
        shortcut={copy.find.escapeShortcut}
        aria-keyshortcuts="Escape"
        onClick={onClose}
      >
        <XIcon />
      </TooltipIconButton>
    </div>
  );
}
