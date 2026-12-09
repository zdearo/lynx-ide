import { useEffect, useRef, useState } from "react";
import {
  ArrowUpRightIcon,
  ArrowsClockwiseIcon,
  FileCodeIcon,
  GitPullRequestIcon,
} from "@phosphor-icons/react";

import { commands } from "@/bindings";
import { changeSections } from "@/changes/change-sections";
import { useChangesStore } from "@/changes/changes-store";
import { unwrap } from "@/lib/ipc-result";
import { usePullRequestStore } from "@/pull-request/pull-request-store";
import { workbenchCopy as copy } from "@/ui-copy/workbench";
import {
  httpsUrl,
  reviewVerdict,
  type WorktreeChoice,
} from "@/workbench/workbench-domain";
import { openDiff } from "@/workbench/workbench-navigation";
import { useWorkbenchStore } from "@/workbench/workbench-store";
import { WorktreeSelect } from "@/workbench/WorktreeSelect";

const t = copy.review;
const verdictStyles = {
  failure: "failed",
  conflicts: "failed",
  waiting: "working",
  review: "decision",
  unverified: "review",
  draft: "review",
  passing: "done",
};

export function Review({
  worktrees,
  selected,
}: {
  worktrees: WorktreeChoice[];
  selected: string | null;
}) {
  const preferred = useWorkbenchStore((state) => state.reviewPath);
  const tree =
    worktrees.find((tree) => tree.path === preferred) ??
    worktrees.find((tree) => tree.path === selected) ??
    worktrees[0];
  const path = tree?.path ?? "";
  const changes = useChangesStore((state) => state.byWorktree[path]);
  const pullRequest = usePullRequestStore((state) => state.byWorktree[path]);
  const pending = useRef(new Set<string>());
  const [loading, setLoading] = useState<string[]>([]);
  const [localLoading, setLocalLoading] = useState(false);
  const [linkError, setLinkError] = useState(false);
  const pr = pullRequest?.status === "ready" ? pullRequest.pullRequest : null;
  const verdict = pr ? reviewVerdict(pr) : null;
  const remoteLink = pr ? httpsUrl(pr.url) : null;
  const scopes = changes ? changeSections(changes.files) : [];

  useEffect(() => {
    if (path) void useChangesStore.getState().refresh(path);
  }, [path]);

  async function fetchPR() {
    if (!path || pending.current.has(path)) return;
    pending.current.add(path);
    setLoading([...pending.current]);
    try {
      await usePullRequestStore.getState().refresh(path);
    } finally {
      pending.current.delete(path);
      setLoading([...pending.current]);
    }
  }
  async function fetchLocal() {
    if (!path || localLoading) return;
    setLocalLoading(true);
    try {
      await useChangesStore.getState().refresh(path);
    } finally {
      setLocalLoading(false);
    }
  }
  async function openLink(url: string) {
    setLinkError(false);
    try {
      await unwrap(commands.openLink(url));
    } catch {
      setLinkError(true);
    }
  }

  return (
    <div className="wb-stack">
      <div className="wb-card wb-review-scope">
        <WorktreeSelect
          choices={worktrees}
          value={path}
          change={(target) => {
            setLinkError(false);
            useWorkbenchStore.getState().navigate("review", target);
          }}
        />
        <span className="wb-revision">
          <span className="wb-kicker">{copy.revision}</span>
          <code title={tree?.head ?? undefined}>
            {tree?.head?.slice(0, 12) ?? copy.unknown}
          </code>
        </span>
      </div>
      <div className="wb-grid wb-grid-review">
        <section
          className="wb-card wb-detail wb-stack"
          aria-labelledby="wb-local-changes"
        >
          <header className="wb-detail-meta">
            <h2 id="wb-local-changes">{t.local}</h2>
            <button
              type="button"
              className="wb-button"
              disabled={!path || localLoading}
              onClick={() => void fetchLocal()}
              aria-busy={localLoading}
            >
              <ArrowsClockwiseIcon size={15} aria-hidden />
              {t.refresh}
            </button>
          </header>
          <p className="wb-subtle">{t.localHint}</p>
          {changes?.error && (
            <p role="status" className="wb-callout">
              {changes.error}
            </p>
          )}
          {path && (!changes || changes.status === "loading") && (
            <p role="status" className="wb-empty">
              {t.loading}
            </p>
          )}
          {changes?.status === "ready" && !scopes.length && (
            <p className="wb-empty">{t.clear}</p>
          )}
          {scopes.map(({ id, entries }) => (
            <section key={id} className="wb-change-group">
              <h3>
                {t[id]} <span>{entries.length}</span>
              </h3>
              <ul>
                {entries.map(({ file, lines }) => (
                  <li key={file.path}>
                    <button
                      type="button"
                      className="wb-change-row"
                      title={file.path}
                      aria-label={t.diff(file.path, t[id])}
                      onClick={() => openDiff(path, file, id)}
                    >
                      <FileCodeIcon size={16} aria-hidden />
                      <code>{file.path}</code>
                      {lines && (
                        <span className="wb-line-counts">
                          <span>+{lines.added}</span>{" "}
                          <span>−{lines.removed}</span>
                        </span>
                      )}
                      <ArrowUpRightIcon size={14} aria-hidden />
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </section>
        <section className="wb-card wb-detail wb-stack" aria-labelledby="wb-pr">
          <header className="wb-detail-meta">
            <h2 id="wb-pr">
              <GitPullRequestIcon size={19} aria-hidden />
              {t.remote}
            </h2>
            <button
              type="button"
              className="wb-button"
              disabled={!path || loading.includes(path)}
              aria-busy={loading.includes(path)}
              onClick={() => void fetchPR()}
            >
              {loading.includes(path) ? t.refreshingPR : t.refreshPR}
            </button>
          </header>
          <p className="wb-subtle">{t.remoteHint}</p>
          {pullRequest?.status === "error" ? (
            <p className="wb-callout" role="status">
              {pullRequest.message}
            </p>
          ) : (
            !pr && (
              <p className="wb-empty">
                {pullRequest?.status === "ready" ? t.noPR : t.remoteUnknown}
              </p>
            )
          )}
          {pr && verdict && (
            <>
              <div className="wb-brief">
                <h3>
                  #{pr.number} · {pr.title}
                </h3>
                <p className="wb-provenance">
                  {pr.headBranch} <span aria-hidden>→</span> {pr.baseBranch}
                </p>
                <p className="wb-revision">
                  <span className="wb-kicker">{t.head}</span>
                  <code title={pr.headSha}>{pr.headSha.slice(0, 12)}</code>
                </p>
              </div>
              <span className="wb-badge" data-state={verdictStyles[verdict]}>
                <span className="wb-dot" />
                {t.verdicts[verdict]}
              </span>
              <p className="wb-callout">
                {!tree?.head || !pr.headSha
                  ? t.comparisonUnknown
                  : tree.head === pr.headSha
                    ? t.match
                    : t.stale}
              </p>
              <ul className="wb-check-evidence">
                {pr.checks.map((check, index) => {
                  const detail = httpsUrl(check.detailsUrl);
                  return (
                    <li key={`${check.name}-${index}`}>
                      {detail ? (
                        <button
                          type="button"
                          className="wb-link"
                          onClick={() => void openLink(detail)}
                        >
                          {check.name}
                          <ArrowUpRightIcon size={13} aria-hidden />
                        </button>
                      ) : (
                        <span>{check.name}</span>
                      )}
                      <span
                        className="wb-badge"
                        data-state={
                          check.state === "passed"
                            ? "done"
                            : check.state === "failed"
                              ? "failed"
                              : "working"
                        }
                      >
                        {t.checkStates[check.state]}
                      </span>
                    </li>
                  );
                })}
              </ul>
              {!pr.checks.length && <p className="wb-empty">{t.checkNone}</p>}
              {remoteLink && (
                <div className="wb-actions">
                  <button
                    type="button"
                    className="wb-button"
                    onClick={() => void openLink(remoteLink)}
                  >
                    {t.openPR}
                    <ArrowUpRightIcon size={15} aria-hidden />
                  </button>
                </div>
              )}
              {linkError && (
                <p className="wb-callout" role="status">
                  {t.openLinkError}
                </p>
              )}
            </>
          )}
        </section>
      </div>
    </div>
  );
}
