import { useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  ArrowUpRightIcon,
  CircleNotchIcon,
  GitBranchIcon,
  MagnifyingGlassIcon,
  WarningCircleIcon,
  CheckCircleIcon,
  GitPullRequestIcon,
  QuestionIcon,
} from "@phosphor-icons/react";

import { usePullRequestStore } from "@/pull-request/pull-request-store";
import { membersNow } from "@/team/member-session";
import { useTeamStore } from "@/team/team-store";
import { useTerminalStore } from "@/terminal/terminal-store";
import { workbenchCopy as copy } from "@/ui-copy/workbench";
import {
  inboxSignals,
  type Signal,
  type SignalKind,
  type WorktreeChoice,
} from "@/workbench/workbench-domain";
import { openMember } from "@/workbench/workbench-navigation";
import { useWorkbenchStore } from "@/workbench/workbench-store";

const kindIcons = {
  failed: WarningCircleIcon,
  decision: QuestionIcon,
  review: GitPullRequestIcon,
  working: CircleNotchIcon,
  done: CheckCircleIcon,
};
const isAttention = ({ kind }: Signal) =>
  kind === "decision" || kind === "failed" || kind === "review";
type Filter = keyof typeof copy.filters;
const filters = Object.keys(copy.filters) as Filter[];

function State({ kind }: { kind: SignalKind }) {
  return (
    <span className="wb-badge" data-state={kind}>
      <span className="wb-dot" />
      {copy.kinds[kind]}
    </span>
  );
}

export function Inbox({ worktrees }: { worktrees: WorktreeChoice[] }) {
  const members = useTeamStore((state) => state.members);
  const sessions = useTerminalStore((state) => state.sessions);
  const pullRequests = usePullRequestStore((state) => state.byWorktree);
  const dismissed = useWorkbenchStore((state) => state.dismissed);
  const [filter, setFilter] = useState<Filter>("all");
  const [query, setQuery] = useState("");
  const [selection, setSelection] = useState("");
  const search = useRef<HTMLInputElement>(null);
  const detail = useRef<HTMLHeadingElement>(null);
  const signals = useMemo(() => {
    const statuses = membersNow(members, sessions);
    // Native waiting signals remain actionable even if the worker/session itself is still running.
    return inboxSignals(
      worktrees,
      statuses.map((member, i) =>
        members[i].status === "needsYou" ? members[i] : member,
      ),
      pullRequests,
    );
  }, [worktrees, members, sessions, pullRequests]);
  const excluded = useMemo(() => new Set(dismissed), [dismissed]);
  const active = signals.filter((signal) => !excluded.has(signal.id));
  const counts = {
    attention: active.filter(isAttention).length,
    working: active.filter((signal) => signal.kind === "working").length,
    worktrees: worktrees.length,
  };
  const results = signals.filter((signal) => {
    const visible =
      filter === "dismissed"
        ? excluded.has(signal.id)
        : !excluded.has(signal.id) &&
          (filter === "all" ||
            (filter === "attention"
              ? isAttention(signal)
              : signal.kind === filter));
    const text = [
      signal.title,
      signal.detail,
      signal.worktree.branch,
      signal.worktree.project,
    ].join(" ");
    return visible && text.toLowerCase().includes(query.trim().toLowerCase());
  });
  const current =
    results.find((signal) => signal.id === selection) ?? results[0];
  const items = useRef(new Map<string, HTMLButtonElement>());
  function onKey(event: KeyboardEvent<HTMLDivElement>) {
    if (
      event.defaultPrevented ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey ||
      event.nativeEvent.isComposing ||
      !(event.target instanceof HTMLElement) ||
      event.target.closest("input, textarea, select, [contenteditable]")
    )
      return;
    if (event.key === "/") {
      event.preventDefault();
      search.current?.focus();
    } else if (event.key === "j" || event.key === "k") {
      event.preventDefault();
      const position = current ? results.indexOf(current) : -1;
      const next =
        results[
          Math.max(
            0,
            Math.min(
              results.length - 1,
              position + (event.key === "j" ? 1 : -1),
            ),
          )
        ];
      if (next) {
        setSelection(next.id);
        items.current.get(next.id)?.focus();
      }
    }
  }

  return (
    <div className="wb-inbox" onKeyDown={onKey}>
      <div className="wb-stats">
        {Object.entries(counts).map(([key, count]) => (
          <div key={key}>
            <span className="wb-kicker">
              {copy.signalCounts[key as keyof typeof counts]}
            </span>
            <strong>{String(count).padStart(2, "0")}</strong>
          </div>
        ))}
      </div>
      <div className="wb-toolbar">
        <div className="wb-filters" role="group" aria-label={copy.filterLabel}>
          {filters.map((id) => (
            <button
              type="button"
              key={id}
              aria-pressed={filter === id}
              onClick={() => setFilter(id)}
            >
              {copy.filters[id]}
            </button>
          ))}
        </div>
        <label className="wb-search">
          <MagnifyingGlassIcon size={16} aria-hidden />
          <span className="sr-only">{copy.searchLabel}</span>
          <input
            type="search"
            ref={search}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={copy.search}
          />
        </label>
      </div>
      <div className="wb-grid wb-grid-inbox">
        <section className="wb-card wb-list-card" aria-label={copy.list}>
          <div className="wb-list-title">
            <h2>{copy.list}</h2>
            <span>{results.length}</span>
          </div>
          {!results.length && <p className="wb-empty">{copy.noSignal}</p>}
          <ul>
            {results.map((signal) => {
              const Icon = kindIcons[signal.kind];
              return (
                <li key={signal.id}>
                  <button
                    type="button"
                    className="wb-row"
                    aria-current={
                      signal.id === current?.id ? "true" : undefined
                    }
                    ref={(element) => {
                      if (element) items.current.set(signal.id, element);
                      else items.current.delete(signal.id);
                    }}
                    onClick={() => {
                      setSelection(signal.id);
                      if (window.matchMedia("(max-width: 700px)").matches) {
                        detail.current?.focus();
                      }
                    }}
                  >
                    <span className="wb-kind-icon" data-state={signal.kind}>
                      <Icon size={20} aria-hidden />
                    </span>
                    <span className="wb-row-item">
                      <strong>{signal.title}</strong>
                      <small>
                        {signal.worktree.project} <span aria-hidden>·</span>{" "}
                        {signal.worktree.branch}
                      </small>
                    </span>
                    <State kind={signal.kind} />
                  </button>
                </li>
              );
            })}
          </ul>
          <p className="wb-keyhint">{copy.inboxKeyboard}</p>
        </section>
        <section className="wb-card wb-detail">
          {current ? (
            <>
              <div className="wb-detail-meta">
                <span className="wb-kicker">
                  {current.memberId ? copy.teamSignal : copy.gitSignal}
                </span>
                <State kind={current.kind} />
              </div>
              <h2 ref={detail} tabIndex={-1}>
                {current.title}
              </h2>
              <p className="wb-provenance">
                <GitBranchIcon size={15} aria-hidden />{" "}
                {current.worktree.project} <span aria-hidden>/</span>{" "}
                {current.worktree.branch}
              </p>
              <p className="wb-message">
                {current.detail ||
                  (current.memberId ? copy.noDetails : copy.cachedEvidence)}
              </p>
              <div className="wb-actions">
                <button
                  type="button"
                  className="wb-button wb-primary"
                  onClick={() => {
                    if (current.memberId)
                      openMember(current.worktree.path, current.memberId);
                    else {
                      useWorkbenchStore
                        .getState()
                        .navigate("review", current.worktree.path);
                      document.querySelector(".wb-scroll")?.scrollTo(0, 0);
                      document
                        .querySelector<HTMLElement>(".wb-heading h1")
                        ?.focus();
                    }
                  }}
                >
                  {current.memberId ? copy.openTeam : copy.openReview}
                  <ArrowUpRightIcon size={15} aria-hidden />
                </button>
                <button
                  type="button"
                  className="wb-button"
                  onClick={() => {
                    useWorkbenchStore
                      .getState()
                      .setDismissed(current.id, !excluded.has(current.id));
                    setSelection("");
                    const next = results.find(
                      (signal) => signal.id !== current.id,
                    );
                    (next
                      ? items.current.get(next.id)
                      : search.current
                    )?.focus();
                  }}
                >
                  {excluded.has(current.id) ? copy.restore : copy.dismiss}
                </button>
              </div>
            </>
          ) : (
            <p className="wb-empty">{copy.noSelection}</p>
          )}
        </section>
      </div>
    </div>
  );
}
