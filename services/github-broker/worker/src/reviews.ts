import {
  GitHub,
  type Repository,
  display,
  githubOrigin,
  timestamp,
} from "./github";
import {
  type RepoSelection,
  type Revision,
  encoder,
  fields,
  isId,
  isOwner,
  isPath,
  isSha,
  isU32,
  requireValue,
} from "./protocol";

const pageSize = 10;
const maxPages = 10;
const maxPatch = 12 * 1024;

interface Pull {
  id: number;
  number: number;
  title: string;
  body: string | null;
  state: string;
  draft: boolean;
  merged: boolean;
  changed_files: number;
  user?: { login: string };
  updated_at: string;
  head: { sha: string; ref: string };
  base: { sha: string; ref: string; repo: { id: number; full_name: string } };
}

interface PullFile {
  filename: string;
  previous_filename?: string;
  status: string;
  additions: number;
  deletions: number;
  patch?: string;
}

type Side = "LEFT" | "RIGHT";

interface Comment {
  path: string;
  line: number;
  side: Side;
  body: string;
}

interface Draft {
  body: string;
  comments: Comment[];
}

export function parseRevision(input: unknown): Revision {
  const { headSha, baseSha } = fields(input, ["headSha", "baseSha"]);
  requireValue(isSha(headSha) && isSha(baseSha));
  return { headSha, baseSha };
}

function validBody(value: unknown, max: number): value is string {
  return (
    typeof value === "string" &&
    encoder.encode(value).length <= max &&
    value.trim().length > 0 &&
    !/\p{Cc}/u.test(value.replace(/[\r\n\t]/g, ""))
  );
}

export function parseDraft(input: unknown): Draft {
  const { body, comments = [] } = fields(input, ["body"], ["comments"]);
  requireValue(
    validBody(body, 12 * 1024) &&
      Array.isArray(comments) &&
      comments.length <= 12,
  );
  const seen = new Set<string>();
  return {
    body,
    comments: comments.map((comment: unknown) => {
      const { path, line, side, body } = fields(comment, [
        "path",
        "line",
        "side",
        "body",
      ]);
      requireValue(
        isPath(path) &&
          isU32(line) &&
          line > 0 &&
          (side === "LEFT" || side === "RIGHT") &&
          validBody(body, 4 * 1024),
      );
      const key = JSON.stringify([path, line, side]);
      requireValue(!seen.has(key));
      seen.add(key);
      return { path, line, side, body };
    }),
  };
}

function revisionOf(pull: Pull): Revision {
  return { headSha: pull.head.sha, baseSha: pull.base.sha };
}

function sameRevision(pull: Pull, revision: Revision): void {
  requireValue(
    pull.head.sha === revision.headSha && pull.base.sha === revision.baseSha,
    409,
  );
}

export class PullReader {
  private readonly path: string;
  private readonly url: string;

  constructor(
    private readonly github: GitHub,
    private readonly token: string,
    private readonly repo: Repository,
    private readonly number: number,
  ) {
    this.path = `/repos/${repo.fullName}/pulls/${number}`;
    this.url = `${githubOrigin}/${repo.fullName}/pull/${number}`;
  }

  private async read(): Promise<Pull> {
    const pull = await this.github.api<Pull>(this.token, this.path);
    requireValue(
      isId(pull.id) &&
        pull.number === this.number &&
        pull.base.repo.id === this.repo.id &&
        pull.base.repo.full_name === this.repo.fullName &&
        isSha(pull.head.sha) &&
        isSha(pull.base.sha) &&
        ["open", "closed"].includes(pull.state) &&
        typeof pull.draft === "boolean" &&
        typeof pull.merged === "boolean" &&
        isU32(pull.changed_files),
      403,
    );
    return pull;
  }

  async details() {
    const pull = await this.read();
    const bytes = encoder.encode(pull.body ?? "");
    // Streaming decode drops an incomplete UTF-8 character at the truncation boundary.
    const body = new TextDecoder().decode(bytes.subarray(0, 8 * 1024), {
      stream: true,
    });
    return {
      repository: this.repo,
      id: pull.id,
      number: pull.number,
      revision: revisionOf(pull),
      title: display(pull.title, "Pull request"),
      body,
      bodyTruncated: bytes.length > 8 * 1024,
      state: pull.state,
      draft: pull.draft,
      merged: pull.merged,
      changedFiles: pull.changed_files,
      author: isOwner(pull.user?.login) ? pull.user.login : null,
      headRef: display(pull.head.ref, "Unknown branch"),
      baseRef: display(pull.base.ref, "Unknown branch"),
      updatedAt: timestamp(pull.updated_at),
      url: this.url,
    };
  }

  private async page(pull: Pull, page: number): Promise<PullFile[]> {
    const count = Math.min(
      pageSize,
      Math.max(0, pull.changed_files - (page - 1) * pageSize),
    );
    if (count === 0) return [];
    const files = await this.github.api<PullFile[]>(
      this.token,
      `${this.path}/files?per_page=${pageSize}&page=${page}`,
    );
    requireValue(
      files.length === count &&
        new Set(files.map((file) => file.filename)).size === count &&
        files.every(
          (file) =>
            isPath(file.filename) &&
            (file.previous_filename == null ||
              isPath(file.previous_filename)) &&
            isU32(file.additions) &&
            isU32(file.deletions),
        ),
      409,
    );
    return files;
  }

  async files(selection: RepoSelection, revision: Revision, page: number) {
    requireValue(Number.isInteger(page) && page >= 1 && page <= maxPages);
    const before = await this.read();
    sameRevision(before, revision);
    const files = await this.page(before, page);
    await this.github.verifyRepository(this.token, selection, this.repo);
    const after = await this.read();
    sameRevision(after, revision);
    requireValue(
      before.id === after.id && before.changed_files === after.changed_files,
      409,
    );
    let remaining = 24 * 1024;
    return {
      revision,
      page,
      maxPages,
      totalChangedFiles: before.changed_files,
      nextPage:
        page < maxPages && page * pageSize < before.changed_files
          ? page + 1
          : null,
      filesLimited: before.changed_files > maxPages * pageSize,
      files: files.map((file) => {
        const size =
          typeof file.patch === "string"
            ? encoder.encode(file.patch).length
            : 0;
        const include = size > 0 && size <= Math.min(remaining, maxPatch);
        if (include) remaining -= size;
        return {
          path: file.filename,
          previousPath: file.previous_filename ?? null,
          status: display(file.status, "unknown"),
          additions: file.additions,
          deletions: file.deletions,
          patch: include ? file.patch : null,
          patchStatus: include
            ? "available"
            : size > 0
              ? "omittedByLimit"
              : "unavailable",
        };
      }),
    };
  }

  async verifyReview(revision: Revision, draft: Draft): Promise<void> {
    const before = await this.read();
    sameRevision(before, revision);
    requireValue(before.state === "open", 409);
    if (draft.comments.length === 0) return;
    const pending = new Map<string, Comment[]>();
    for (const comment of draft.comments) {
      const matches = pending.get(comment.path) ?? [];
      matches.push(comment);
      pending.set(comment.path, matches);
    }
    const pages = Math.min(
      maxPages,
      Math.ceil(before.changed_files / pageSize),
    );
    for (let page = 1; page <= pages && pending.size > 0; page += 1) {
      for (const file of await this.page(before, page)) {
        const comments = pending.get(file.filename);
        if (!comments) continue;
        requireValue(
          typeof file.patch === "string" &&
            encoder.encode(file.patch).length <= maxPatch,
          409,
        );
        const anchors = patchAnchors(file.patch);
        requireValue(
          anchors &&
            comments.every((comment) =>
              anchors.has(`${comment.side}:${comment.line}`),
            ),
          409,
        );
        pending.delete(file.filename);
      }
    }
    requireValue(pending.size === 0, 409);
    const after = await this.read();
    sameRevision(after, revision);
    requireValue(
      after.id === before.id &&
        after.state === "open" &&
        after.changed_files === before.changed_files,
      409,
    );
  }

  async post(revision: Revision, draft: Draft) {
    const posted = await this.github.api<{
      id: number;
      state: string;
      commit_id: string;
      pull_request_url: string;
    }>(this.token, this.path + "/reviews", {
      event: "COMMENT",
      commit_id: revision.headSha,
      body: draft.body,
      ...(draft.comments.length ? { comments: draft.comments } : {}),
    });
    requireValue(
      isId(posted.id) &&
        posted.commit_id === revision.headSha &&
        posted.state === "COMMENTED" &&
        posted.pull_request_url === "https://api.github.com" + this.path,
      502,
    );
    return {
      id: posted.id,
      commitSha: posted.commit_id,
      url: `${this.url}#pullrequestreview-${posted.id}`,
    };
  }
}

function patchAnchors(patch: string): Set<string> | undefined {
  const anchors = new Set<string>();
  let hunk:
    | { left: number; right: number; leftCount: number; rightCount: number }
    | undefined;
  // A missing line invalidates the whole hunk, including any anchors seen earlier.
  for (const line of patch
    .replace(/\r\n/g, "\n")
    .replace(/\n$/, "")
    .split("\n")) {
    const header = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@(?:.*)$/.exec(
      line,
    );
    if (header) {
      if (hunk && (hunk.leftCount !== 0 || hunk.rightCount !== 0)) return;
      const left = Number(header[1]);
      const leftCount = Number(header[2] ?? 1);
      const right = Number(header[3]);
      const rightCount = Number(header[4] ?? 1);
      if (
        !isU32(left + leftCount) ||
        !isU32(right + rightCount) ||
        (left === 0 && leftCount > 0) ||
        (right === 0 && rightCount > 0)
      )
        return;
      hunk = { left, right, leftCount, rightCount };
      continue;
    }
    if (!hunk) return;
    if (line === "\\ No newline at end of file") continue;
    const kind = line[0];
    if (kind !== " " && kind !== "-" && kind !== "+") return;
    if (kind !== "+") {
      if (hunk.leftCount === 0) return;
      if (kind === "-") anchors.add(`LEFT:${hunk.left}`);
      hunk.left += 1;
      hunk.leftCount -= 1;
    }
    if (kind !== "-") {
      if (hunk.rightCount === 0) return;
      anchors.add(`RIGHT:${hunk.right}`);
      hunk.right += 1;
      hunk.rightCount -= 1;
    }
  }
  if (hunk && hunk.leftCount === 0 && hunk.rightCount === 0) return anchors;
}
