import type { PullRequest } from "@/bindings";
import type { PullRequestView } from "@/pull-request/pull-request-store";
import type { TeamMember } from "@/team/team-fixtures";

export type WorktreeChoice = {
  path: string;
  project: string;
  branch: string;
  head: string | null;
  isMain: boolean;
};

export type SignalKind = "decision" | "failed" | "review" | "working" | "done";
export type Signal = {
  id: string;
  kind: SignalKind;
  worktree: WorktreeChoice;
  title: string;
  detail: string;
  memberId?: string;
  at: number;
};

const signalPriority: Record<SignalKind, number> = {
  decision: 0,
  failed: 1,
  review: 2,
  working: 3,
  done: 4,
};

// Bounded identifier for local dismissal; this is not an integrity or access check.
function fingerprint(parts: string[]): string {
  const input = JSON.stringify(parts);
  let code = 2166136261;
  for (let i = 0; i < input.length; i++) {
    code = Math.imul(code ^ input.charCodeAt(i), 16777619);
  }
  return (code >>> 0).toString(36);
}

export function inboxSignals(
  worktrees: WorktreeChoice[],
  members: TeamMember[],
  pullRequests: Record<string, PullRequestView>,
): Signal[] {
  const known = new Map(worktrees.map((worktree) => [worktree.path, worktree]));
  const signals: Signal[] = [];
  for (const member of members) {
    const worktree = known.get(member.worktree);
    if (!worktree) continue;
    const kind: SignalKind | undefined =
      member.status === "needsYou"
        ? "decision"
        : member.status === "failed" || member.taskState === "failed"
          ? "failed"
          : member.status === "working" || member.taskState === "running"
            ? "working"
            : member.status === "done" || member.taskState === "done"
              ? "done"
              : undefined;
    if (!kind) continue;
    const message = member.lastMessage;
    const relevant =
      kind === "decision" || kind === "done" || kind === "failed";
    // A stale report is not evidence about a new turn, even if the same member was reused.
    const current =
      relevant &&
      (message?.kind === "needsYou"
        ? kind === "decision"
        : message?.kind === kind)
        ? message
        : null;
    const question = kind === "decision" ? member.question : null;
    const fallback = kind === "working" ? member.task : member.activity.text;
    const detail = current?.body || question || fallback || member.task || "";
    signals.push({
      id: JSON.stringify([
        worktree.path,
        member.id,
        kind,
        current?.id ?? [
          member.kind === "agent" ? member.sessionId : null,
          fingerprint([member.task, detail]),
        ],
      ]),
      kind,
      worktree,
      title: member.role,
      detail: detail.slice(0, 1200),
      memberId: member.id,
      at: current?.createdAt ?? member.activity.at,
    });
  }
  for (const worktree of worktrees) {
    const view = pullRequests[worktree.path];
    const pr = view?.status === "ready" ? view.pullRequest : null;
    if (!pr || pr.state !== "open") continue;
    const verdict = reviewVerdict(pr);
    const kind =
      verdict === "failure" || verdict === "conflicts"
        ? "failed"
        : verdict === "waiting"
          ? "working"
          : "review";
    signals.push({
      id: JSON.stringify([
        worktree.path,
        "pr",
        pr.number,
        pr.headSha,
        verdict,
        pr.checks.map(({ name, state }) => [name, state]).sort(),
      ]),
      worktree,
      kind,
      title: `#${pr.number} · ${pr.title}`,
      detail: "",
      at: 0,
    });
  }
  return signals.sort(
    (a, b) =>
      signalPriority[a.kind] - signalPriority[b.kind] ||
      b.at - a.at ||
      a.title.localeCompare(b.title),
  );
}

export type Verdict =
  | "draft"
  | "failure"
  | "conflicts"
  | "waiting"
  | "review"
  | "unverified"
  | "passing";

export function reviewVerdict(pr: PullRequest): Verdict {
  if (pr.mergeState === "conflicting") return "conflicts";
  if (pr.checks.some(({ state }) => state === "failed")) return "failure";
  if (pr.isDraft) return "draft";
  if (pr.checks.some(({ state }) => state === "pending")) return "waiting";
  if (pr.review === "reviewRequired" || pr.review === "changesRequested")
    return "review";
  if (
    pr.mergeState !== "clean" ||
    !pr.checks.some(({ state }) => state === "passed")
  )
    return "unverified";
  return "passing";
}

export type MissionInput = {
  title: string;
  worktree: string;
  objective: string;
  boundary: string;
  checks: string[];
};

export type Mission = MissionInput & {
  id: string;
  state: "draft" | "active" | "complete";
  checked: number[];
  updated: number;
  publication?: { name: string; body: string };
};

export function emptyMission(worktree: string): MissionInput {
  return { title: "", worktree, objective: "", boundary: "", checks: [""] };
}

export function normalizeMission(input: MissionInput): MissionInput {
  return {
    ...input,
    title: input.title.trim().slice(0, 56),
    objective: input.objective.trim().slice(0, 4000),
    boundary: input.boundary.trim().slice(0, 1500),
    checks: input.checks
      .map((check) => check.trim().slice(0, 300))
      .filter(Boolean)
      .slice(0, 12),
  };
}

export function canActivate(
  input: MissionInput,
  worktrees: WorktreeChoice[],
): boolean {
  const normalized = normalizeMission(input);
  return Boolean(
    normalized.title &&
    normalized.objective &&
    normalized.boundary &&
    normalized.checks.length &&
    worktrees.some(({ path }) => path === normalized.worktree),
  );
}

export function missionChanged(a: MissionInput, b: MissionInput): boolean {
  return (
    JSON.stringify(normalizeMission(a)) !== JSON.stringify(normalizeMission(b))
  );
}

export function missionMarkdown(mission: Mission): string {
  return [
    `# ${mission.title}`,
    `## Outcome\n${mission.objective}`,
    `## Scope and boundaries\n${mission.boundary}`,
    `## Acceptance\n${mission.checks.map((check, i) => `- [${mission.checked.includes(i) ? "x" : " "}] ${check}`).join("\n")}`,
  ].join("\n\n");
}

export function missionNoteName(mission: Mission): string {
  return (
    mission.publication?.name ??
    `Mission ${mission.id.slice(0, 8)} · ${mission.title.slice(0, 40)}`
  );
}

export function nextMissionState(
  mission: Mission,
  to: "active" | "complete",
): Mission | null {
  if (to === "active" && mission.state !== "draft") return null;
  if (
    to === "complete" &&
    (mission.state !== "active" ||
      !mission.checks.length ||
      !mission.checks.every((_, i) => mission.checked.includes(i)))
  )
    return null;
  return { ...mission, state: to };
}

export function httpsUrl(value: string | null): string | null {
  if (!value) return null;
  try {
    const url = new URL(value);
    return url.protocol === "https:" ? url.href : null;
  } catch {
    return null;
  }
}
