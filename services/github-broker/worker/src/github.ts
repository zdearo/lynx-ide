import {
  BrokerError,
  type Credentials,
  type RepoSelection,
  base64url,
  callbackPath,
  encoder,
  isId,
  isOwner,
  isRepoName,
  isSecret,
  now,
  readJson,
  requireValue,
} from "./protocol";

const apiOrigin = "https://api.github.com";
export const githubOrigin = "https://github.com";
export const githubOAuthIssuer = githubOrigin + "/login/oauth";
const pageSize = 50;
const maxRepositories = 500;
const maxInstallations = 100;

export interface GitHubConfig {
  GITHUB_PUBLIC_ORIGIN: string;
  GITHUB_APP_ID: string;
  GITHUB_CLIENT_ID: string;
  GITHUB_CLIENT_SECRET: string;
  GITHUB_PRIVATE_KEY: string;
}

export interface Repository {
  id: number;
  installationId: number;
  fullName: string;
  private: boolean;
}

interface Page<T> {
  total_count: number;
  rows: T[];
}

interface Installation {
  id: number;
  suspended_at: string | null;
  permissions: Record<string, string>;
}

interface GitHubRepo {
  id: number;
  full_name: string;
  private: boolean;
}

interface Checks {
  id: number;
  name: string;
  status: string;
  conclusion: string | null;
}

interface Workflow extends Checks {
  check_suite_id: number | null;
  repository: { id: number };
  updated_at: string;
}

interface OpenPull {
  number: number;
  title: string;
  draft: boolean;
  updated_at: string;
  base: { repo: { id: number } };
}

interface InstallationToken {
  token: string;
  expires_at: string;
  permissions: Record<string, string>;
}

export function display(value: unknown, fallback: string): string {
  return typeof value === "string"
    ? Array.from(
        value.trim().replace(/[\p{Cc}\u202a-\u202e\u2066-\u2069]/gu, ""),
      )
        .slice(0, 160)
        .join("") || fallback
    : fallback;
}

export function timestamp(value: unknown): string {
  return typeof value === "string" &&
    value.length <= 40 &&
    !/[^0-9TZ:+.-]/.test(value)
    ? value
    : "";
}

export function publicOrigin(raw: string): string {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    throw new BrokerError(503);
  }
  requireValue(
    url.protocol === "https:" &&
      !url.username &&
      !url.password &&
      url.pathname === "/" &&
      !url.search &&
      !url.hash,
    503,
  );
  return url.origin;
}

function eligible(row: Installation): boolean {
  return (
    isId(row.id) &&
    row.suspended_at == null &&
    ["metadata", "actions", "checks"].every(
      (key) => row.permissions?.[key] === "read",
    ) &&
    ["read", "write"].includes(row.permissions?.pull_requests)
  );
}

function publicRepo(row: GitHubRepo, installationId: number): Repository {
  requireValue(
    isId(row.id) &&
      isRepoName(row.full_name) &&
      typeof row.private === "boolean",
    403,
  );
  return {
    id: row.id,
    installationId,
    fullName: row.full_name,
    private: row.private,
  };
}

export class GitHub {
  private readonly deadline = Date.now() + 20_000;
  private remaining = 24;

  constructor(private readonly config: GitHubConfig) {}

  private async request<T>(
    url: string,
    headers: HeadersInit,
    body?: URLSearchParams | string,
  ): Promise<T> {
    const time = Math.min(5_000, this.deadline - Date.now());
    requireValue(this.remaining > 0 && time > 0, 503);
    this.remaining -= 1;
    const reply = await fetch(url, {
      cache: "no-store",
      method: body === undefined ? "GET" : "POST",
      headers,
      body,
      redirect: "manual",
      signal: AbortSignal.timeout(time),
    });
    if (!reply.ok) {
      void reply.body?.cancel().catch(() => {});
      throw new GitHubHttpError(reply.status);
    }
    return (await readJson(reply, 2 * 1024 * 1024, 502)) as T;
  }

  api<T>(token: string, path: string, body?: object): Promise<T> {
    return this.request<T>(
      apiOrigin + path,
      {
        authorization: "Bearer " + token,
        accept: "application/vnd.github+json",
        "user-agent": "Lynx IDE GitHub broker",
        "x-github-api-version": "2026-03-10",
        "content-type": "application/json",
      },
      body === undefined ? undefined : JSON.stringify(body),
    );
  }

  authorizationUrl(state: string, challenge: string): string {
    requireValue(
      /^Iv(?:1\.)?[a-zA-Z0-9]{10,124}$/.test(this.config.GITHUB_CLIENT_ID),
      503,
    );
    const url = new URL("/login/oauth/authorize", githubOrigin);
    url.search = new URLSearchParams({
      client_id: this.config.GITHUB_CLIENT_ID,
      redirect_uri:
        publicOrigin(this.config.GITHUB_PUBLIC_ORIGIN) + callbackPath,
      state,
      code_challenge: challenge,
      code_challenge_method: "S256",
    }).toString();
    return url.href;
  }

  private async oauth(params: Record<string, string>): Promise<Credentials> {
    requireValue(isSecret(this.config.GITHUB_CLIENT_SECRET, 20, 512), 503);
    const reply = await this.request<{
      access_token: string;
      refresh_token: string;
      expires_in: number;
      refresh_token_expires_in: number;
    }>(
      githubOrigin + "/login/oauth/access_token",
      {
        accept: "application/json",
        "user-agent": "Lynx IDE GitHub broker",
      },
      new URLSearchParams({
        client_id: this.config.GITHUB_CLIENT_ID,
        client_secret: this.config.GITHUB_CLIENT_SECRET,
        ...params,
      }),
    );
    requireValue(
      isSecret(reply.access_token, 24, 4096) &&
        reply.access_token.startsWith("ghu_") &&
        isSecret(reply.refresh_token, 24, 4096) &&
        reply.refresh_token.startsWith("ghr_") &&
        isId(reply.expires_in) &&
        isId(reply.refresh_token_expires_in),
      401,
    );
    const time = now();
    return {
      access: reply.access_token,
      refresh: reply.refresh_token,
      accessUntil: time + Math.min(reply.expires_in, 24 * 3600),
      refreshUntil:
        time + Math.min(reply.refresh_token_expires_in, 366 * 24 * 3600),
    };
  }

  async exchange(code: string, verifier: string) {
    const credentials = await this.oauth({
      code,
      code_verifier: verifier,
      redirect_uri:
        publicOrigin(this.config.GITHUB_PUBLIC_ORIGIN) + callbackPath,
    });
    const identity = await this.api<{ id: number; login: string }>(
      credentials.access,
      "/user",
    );
    requireValue(isId(identity.id) && isOwner(identity.login), 401);
    return {
      credentials,
      identity: { id: identity.id, login: identity.login },
    };
  }

  refresh(refresh: string): Promise<Credentials> {
    return this.oauth({ grant_type: "refresh_token", refresh_token: refresh });
  }

  private async *pages<T>(
    max: number,
    read: (query: string) => Promise<Page<T>>,
  ) {
    for (let page = 1; page <= Math.ceil(max / pageSize); page += 1) {
      const data = await read(`per_page=${pageSize}&page=${page}`);
      requireValue(
        Number.isInteger(data.total_count) &&
          data.total_count >= 0 &&
          Array.isArray(data.rows) &&
          data.rows.length <= pageSize,
        403,
      );
      yield* data.rows;
      if (page * pageSize >= data.total_count) return;
      requireValue(data.rows.length === pageSize, 403);
    }
    throw new BrokerError(403);
  }

  private installations(token: string) {
    return this.pages<Installation>(maxInstallations, async (query) => {
      const data = await this.api<{
        total_count: number;
        installations: Installation[];
      }>(token, "/user/installations?" + query);
      requireValue(data.total_count <= maxInstallations, 403);
      return { ...data, rows: data.installations };
    });
  }

  private repos(token: string, installation: number) {
    return this.pages<GitHubRepo>(maxRepositories, async (query) => {
      const data = await this.api<{
        total_count: number;
        repositories: GitHubRepo[];
      }>(token, `/user/installations/${installation}/repositories?${query}`);
      return { ...data, rows: data.repositories };
    });
  }

  async repositories(token: string): Promise<Repository[]> {
    const repos = new Map<string, Repository>();
    let hasInstallation = false;
    let hasEligible = false;
    for await (const installation of this.installations(token)) {
      hasInstallation = true;
      if (!eligible(installation)) continue;
      hasEligible = true;
      for await (const row of this.repos(token, installation.id)) {
        const repo = publicRepo(row, installation.id);
        repos.set(`${repo.installationId}/${repo.id}`, repo);
        requireValue(repos.size <= maxRepositories, 403);
      }
    }
    requireValue(!hasInstallation || hasEligible, 403);
    return [...repos.values()].sort(
      (a, b) =>
        a.fullName.localeCompare(b.fullName) ||
        a.installationId - b.installationId,
    );
  }

  async repository(
    token: string,
    selection: RepoSelection,
  ): Promise<Repository> {
    for await (const installation of this.installations(token)) {
      if (installation.id !== selection.installationId) continue;
      requireValue(eligible(installation), 403);
      for await (const row of this.repos(token, installation.id)) {
        const repo = publicRepo(row, installation.id);
        if (repo.id === selection.repositoryId) return repo;
      }
      break;
    }
    throw new BrokerError(403);
  }

  async verifyRepository(
    token: string,
    selection: RepoSelection,
    original: Repository,
  ) {
    const current = await this.repository(token, selection);
    requireValue(
      current.fullName === original.fullName &&
        current.private === original.private,
      403,
    );
  }

  async summary(token: string, selection: RepoSelection) {
    const repository = await this.repository(token, selection);
    const path = "/repos/" + repository.fullName;
    const link = githubOrigin + "/" + repository.fullName;
    const pulls = await this.api<OpenPull[]>(
      token,
      path + "/pulls?state=open&sort=updated&direction=desc&per_page=5",
    );
    const { workflow_runs: runs } = await this.api<{
      workflow_runs: Workflow[];
    }>(token, path + "/actions/runs?exclude_pull_requests=true&per_page=5");
    requireValue(
      pulls.length <= 5 &&
        runs.length <= 5 &&
        pulls.every(
          (row) =>
            row.base.repo.id === repository.id &&
            isId(row.number) &&
            typeof row.draft === "boolean",
        ) &&
        runs.every(
          (row) => row.repository.id === repository.id && isId(row.id),
        ),
      403,
    );
    const suite = runs[0]?.check_suite_id;
    let checks: Checks[] = [];
    if (isId(suite)) {
      const { check_runs } = await this.api<{
        check_runs: Array<Checks & { check_suite: { id: number } }>;
      }>(
        token,
        `${path}/check-suites/${suite}/check-runs?filter=latest&per_page=10`,
      );
      requireValue(
        check_runs.length <= 10 &&
          check_runs.every(
            (row) => row.check_suite.id === suite && isId(row.id),
          ),
        403,
      );
      checks = check_runs;
    }
    await this.verifyRepository(token, selection, repository);
    return {
      repository,
      pullRequests: pulls.map((pull) => ({
        number: pull.number,
        title: display(pull.title, "Pull request"),
        draft: pull.draft,
        updatedAt: timestamp(pull.updated_at),
        url: `${link}/pull/${pull.number}`,
      })),
      workflowRuns: runs.map((run) => ({
        ...publicCheck(run, "Workflow"),
        updatedAt: timestamp(run.updated_at),
        url: `${link}/actions/runs/${run.id}`,
      })),
      checks: checks.map((check) => publicCheck(check, "Check")),
      checksForRunId: isId(suite) ? runs[0].id : null,
    };
  }

  async publisher(userToken: string, selection: RepoSelection) {
    const repo = await this.repository(userToken, selection);
    const role = await this.api<{
      id: number;
      permissions?: { push: boolean };
    }>(userToken, "/repos/" + repo.fullName);
    requireValue(role.id === repo.id && role.permissions?.push === true, 403);
    const minted = await this.api<InstallationToken>(
      await this.appJwt(),
      `/app/installations/${repo.installationId}/access_tokens`,
      { repository_ids: [repo.id], permissions: { pull_requests: "write" } },
    );
    const expiry = Date.parse(minted.expires_at);
    const time = Date.now();
    requireValue(
      typeof minted.token === "string" &&
        minted.token.startsWith("ghs_") &&
        minted.token.length >= 24 &&
        minted.token.length <= 8192 &&
        !/[^a-zA-Z0-9_.-]/.test(minted.token) &&
        expiry > time &&
        expiry <= time + 3_720_000 &&
        minted.permissions?.pull_requests === "write" &&
        Object.entries(minted.permissions).every(
          ([key, value]) =>
            (key === "metadata" && value === "read") ||
            (key === "pull_requests" && value === "write"),
        ),
      403,
    );
    const granted = await this.api<{
      total_count: number;
      repositories: GitHubRepo[];
    }>(minted.token, "/installation/repositories?per_page=2&page=1");
    requireValue(
      granted.total_count === 1 &&
        granted.repositories.length === 1 &&
        granted.repositories[0].id === repo.id &&
        granted.repositories[0].full_name === repo.fullName,
      403,
    );
    return { repo, token: minted.token };
  }

  private async appJwt(): Promise<string> {
    const appId = Number(this.config.GITHUB_APP_ID);
    const pem = this.config.GITHUB_PRIVATE_KEY?.trim();
    const match = pem?.match(
      /^-----BEGIN PRIVATE KEY-----\s+([A-Za-z0-9+/=\s]+)\s+-----END PRIVATE KEY-----$/,
    );
    requireValue(isId(appId) && match, 503);
    const key = await crypto.subtle.importKey(
      "pkcs8",
      Uint8Array.from(atob(match[1].replace(/\s/g, "")), (char) =>
        char.charCodeAt(0),
      ),
      { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" },
      false,
      ["sign"],
    );
    const time = now();
    const encode = (value: object) =>
      base64url(encoder.encode(JSON.stringify(value)));
    const claims =
      encode({ alg: "RS256", typ: "JWT" }) +
      "." +
      encode({ iat: time - 60, exp: time + 480, iss: appId });
    const signature = await crypto.subtle.sign(
      "RSASSA-PKCS1-v1_5",
      key,
      encoder.encode(claims),
    );
    return claims + "." + base64url(new Uint8Array(signature));
  }
}

export class GitHubHttpError extends Error {
  constructor(readonly status: number) {
    super("GitHub API request failed");
  }
}

function publicCheck(row: Checks, fallback: string) {
  return {
    id: row.id,
    name: display(row.name, fallback),
    status: display(row.status, "unknown"),
    conclusion:
      row.conclusion == null ? null : display(row.conclusion, "unknown"),
  };
}
