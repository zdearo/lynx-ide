import { DurableObject } from "cloudflare:workers";
import {
  GitHub,
  type GitHubConfig,
  GitHubHttpError,
  githubOAuthIssuer,
  publicOrigin,
} from "./github";
import {
  BrokerError,
  callbackPath,
  digest,
  fields,
  isId,
  isSecret,
  maxBody,
  now,
  readJson,
  requireValue,
  response,
} from "./protocol";
import { PullReader, parseDraft, parseRevision } from "./reviews";
import { type AccountRow, BrokerStore } from "./store";

interface Env extends GitHubConfig {
  OAUTH_LIMIT: RateLimit;
  API_LIMIT: RateLimit;
}

const paths = new Set([
  "/v1/login",
  callbackPath,
  "/v1/connect",
  "/v1/repositories",
  "/v1/grant",
  "/v1/revoke",
  "/v1/disconnect",
  "/v1/summary",
  "/v1/pull",
  "/v1/files",
  "/v1/review",
]);
const cleanupInterval = 10 * 60_000;
const knownReviewRefusals = new Set([400, 401, 403, 404, 409, 422, 429]);

export default {
  async fetch(request, env, ctx): Promise<Response> {
    try {
      const url = new URL(request.url);
      requireValue(paths.has(url.pathname), 404);
      requireValue(
        env.GITHUB_APP_ID &&
          env.GITHUB_CLIENT_ID &&
          env.GITHUB_CLIENT_SECRET &&
          env.GITHUB_PRIVATE_KEY,
        503,
      );
      requireValue(url.origin === publicOrigin(env.GITHUB_PUBLIC_ORIGIN), 404);
      const oauth =
        url.pathname === callbackPath ||
        url.pathname === "/v1/login" ||
        url.pathname === "/v1/connect";
      const limit = oauth ? env.OAUTH_LIMIT : env.API_LIMIT;
      const { success } = await limit.limit({
        key: request.headers.get("CF-Connecting-IP") ?? "unknown",
      });
      requireValue(success, 429);
      return await ctx.exports.GitHubBroker.getByName("official-github").fetch(
        request,
      );
    } catch (error) {
      return failure(error);
    }
  },
} satisfies ExportedHandler<Env>;

function failure(error: unknown): Response {
  if (error instanceof BrokerError)
    return response({ ok: false }, error.status);
  if (
    error instanceof GitHubHttpError &&
    [401, 403, 404].includes(error.status)
  ) {
    return response({ ok: false }, 403);
  }
  return response({ ok: false }, 502);
}

export class GitHubBroker extends DurableObject<Env> {
  private readonly store: BrokerStore;
  private readonly refreshes = new Map<number, Promise<void>>();
  private requests = 0;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.store = new BrokerStore(ctx.storage);
  }

  async fetch(request: Request): Promise<Response> {
    if (this.requests >= 32) return response({ ok: false }, 503);
    this.requests += 1;
    try {
      return await this.handle(request);
    } catch (error) {
      return failure(error);
    } finally {
      this.requests -= 1;
    }
  }

  async alarm(): Promise<void> {
    if (this.store.cleanup())
      await this.ctx.storage.setAlarm(Date.now() + cleanupInterval);
  }

  private async handle(request: Request): Promise<Response> {
    const url = new URL(request.url);
    const github = new GitHub(this.env);
    if (url.pathname === callbackPath && request.method === "GET") {
      const params = url.searchParams;
      const code = params.get("code");
      const state = params.get("state");
      const issuer = params.get("iss");
      // GitHub may include its OAuth issuer (RFC 9207). Count only the
      // expected fields, so duplicates and unknown fields remain invalid.
      requireValue(
        url.search.length <= 1025 &&
          params.size === (issuer === null ? 2 : 3) &&
          (issuer === null || issuer === githubOAuthIssuer) &&
          isSecret(state) &&
          isSecret(code, 8, 512),
      );
      const attempt = await this.store.consumeState(state);
      const { identity, credentials } = await github
        .exchange(code, attempt.verifier)
        .catch(() => {
          throw new BrokerError(401);
        });
      const verification = await this.store.ready(
        attempt,
        identity,
        credentials,
      );
      return response(`<!doctype html><html lang="en"><meta charset="utf-8"><title>Connect GitHub to Lynx</title>
        <h1>Finish connecting GitHub in Lynx</h1><p>Copy this code into your own Lynx window, then close this tab.
        Do not share it or enter it anywhere else.</p><p><code>${verification}</code></p></html>`);
    }

    requireValue(request.method === "POST" && !url.search);
    const body = await readJson(request, maxBody, 422, 5_000);
    if (url.pathname === "/v1/login") {
      fields(body, []);
      const login = await this.store.begin((state, challenge) =>
        github.authorizationUrl(state, challenge),
      );
      if ((await this.ctx.storage.getAlarm()) === null) {
        await this.ctx.storage.setAlarm(Date.now() + cleanupInterval);
      }
      return response(login);
    }

    const header = request.headers.get("authorization");
    const token = header?.startsWith("Bearer ") ? header.slice(7) : undefined;
    requireValue(isSecret(token), 401);
    if (url.pathname === "/v1/connect") {
      const { attemptId, code } = fields(body, ["attemptId", "code"]);
      requireValue(isSecret(attemptId) && isSecret(code));
      return response(await this.store.finish(attemptId, token, code));
    }

    const bearer = await digest(token);
    switch (url.pathname) {
      case "/v1/revoke":
        fields(body, []);
        this.store.revoke(bearer);
        return response({ ok: true });
      case "/v1/disconnect":
        fields(body, []);
        this.store.disconnect(bearer);
        return response({ ok: true });
      case "/v1/repositories": {
        fields(body, []);
        const account = await this.access(github, () =>
          this.store.account(bearer),
        );
        const repos = await github.repositories(account.access);
        this.store.account(bearer);
        return response(repos);
      }
      case "/v1/grant": {
        const { installationId, repositoryId } = fields(body, [
          "installationId",
          "repositoryId",
        ]);
        requireValue(isId(installationId) && isId(repositoryId));
        const selection = { installationId, repositoryId };
        const account = await this.access(github, () =>
          this.store.account(bearer),
        );
        const repository = await github.repository(account.access, selection);
        return response({
          repository,
          token: await this.store.grant(bearer, selection),
        });
      }
      default:
        return response(await this.scoped(github, bearer, url.pathname, body));
    }
  }

  private async access<T extends AccountRow>(
    github: GitHub,
    load: () => T,
  ): Promise<T> {
    const account = load();
    if (account.access_until > now() + 30) return account;
    let refresh = this.refreshes.get(account.id);
    if (!refresh) {
      refresh = github
        .refresh(account.refresh)
        .then((keys) => {
          this.store.renew(account, keys);
        })
        .catch(() => {
          throw new BrokerError(401);
        })
        .finally(() => {
          this.refreshes.delete(account.id);
        });
      this.refreshes.set(account.id, refresh);
    }
    await refresh;
    return load();
  }

  private async scoped(
    github: GitHub,
    bearer: string,
    path: string,
    body: unknown,
  ) {
    const scope = await this.access(github, () => this.store.scope(bearer));
    const selection = {
      installationId: scope.installation,
      repositoryId: scope.repository,
    };
    if (path === "/v1/summary") {
      fields(body, []);
      const result = await github.summary(scope.access, selection);
      this.store.scope(bearer);
      return result;
    }

    if (path === "/v1/review") {
      const {
        number,
        revision: rawRevision,
        draft: rawDraft,
      } = fields(body, ["number", "revision", "draft"]);
      requireValue(isId(number));
      const revision = parseRevision(rawRevision);
      const draft = parseDraft(rawDraft);
      const publisher = await github.publisher(scope.access, selection);
      const reader = new PullReader(
        github,
        publisher.token,
        publisher.repo,
        number,
      );
      await reader.verifyReview(revision, draft);
      this.store.scope(bearer);
      this.store.reserve(selection, number, revision.headSha);
      // The database must confirm the reservation before an external write can happen.
      await this.ctx.storage.sync();
      try {
        this.store.scope(bearer);
      } catch (error) {
        this.store.release(selection, number, revision.headSha);
        throw error;
      }
      try {
        return await reader.post(revision, draft);
      } catch (error) {
        if (
          error instanceof GitHubHttpError &&
          knownReviewRefusals.has(error.status)
        ) {
          this.store.release(selection, number, revision.headSha);
          throw new BrokerError(409);
        }
        throw new BrokerError(502);
      }
    }

    requireValue(path === "/v1/pull" || path === "/v1/files");
    const repo = await github.repository(scope.access, selection);
    let result;
    if (path === "/v1/pull") {
      requireValue(isId(body));
      result = await new PullReader(github, scope.access, repo, body).details();
    } else {
      const { number, revision, page } = fields(body, [
        "number",
        "revision",
        "page",
      ]);
      requireValue(isId(number) && typeof page === "number");
      result = await new PullReader(github, scope.access, repo, number).files(
        selection,
        parseRevision(revision),
        page,
      );
    }
    this.store.scope(bearer);
    return result;
  }
}
