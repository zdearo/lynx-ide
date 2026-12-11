import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { generateKeyPairSync, verify } from "node:crypto";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { Miniflare, Response, convertV4MiniflareOptions } from "miniflare";

const origin = "https://broker.example.test";
const headSha = "a".repeat(40);
const baseSha = "b".repeat(40);
const accessToken = "ghu_synthetic_access_token_value";
const refreshToken = "ghr_synthetic_refresh_token_value";
const publisherToken = "ghs_99_synthetic.encoded.signature";
const secret = "synthetic_application_client_secret";
const jwtPem = generateKeyPairSync("rsa", {
  modulusLength: 2048,
  privateKeyEncoding: { type: "pkcs8", format: "pem" },
  publicKeyEncoding: { type: "spki", format: "pem" },
});

const repository = { id: 42, full_name: "owner/repo", private: true };
const selection = { installationId: 13, repositoryId: repository.id };
const pullPath = "/repos/owner/repo/pulls/7";
const pull = {
  id: 102,
  number: 7,
  title: "Example",
  body: "Details",
  state: "open",
  draft: false,
  merged: false,
  changed_files: 1,
  user: { login: "alice" },
  updated_at: "2026-12-10T00:00:00Z",
  head: { sha: headSha, ref: "feature" },
  base: { sha: baseSha, ref: "main", repo: repository },
};
const files = [
  {
    filename: "src/app.ts",
    status: "modified",
    additions: 1,
    deletions: 1,
    patch: "@@ -1 +1 @@\n-old\n+new",
  },
];

test("desktop protocol works against a real Durable Object SQLite and synthetic GitHub", async (t) => {
  execFileSync("node_modules/.bin/cf", ["build"], {
    env: {
      ...process.env,
      WRANGLER_HIDE_BANNER: "true",
      WRANGLER_SEND_METRICS: "false",
    },
  });
  const bundle = ".cloudflare/output/v1/workers/default";

  let posted = 0;
  let allowed = true;
  let uncertain = false;
  let installedRepositories = [repository];
  const mockErrors = [];
  const mf = new Miniflare(
    convertV4MiniflareOptions({
      name: "lynx-github-broker",
      modules: true,
      script: await readFile(bundle + "/bundle/index.js", "utf8"),
      compatibilityDate: "2026-10-01",
      durableObjects: {
        BROKER: { className: "GitHubBroker", useSQLite: true },
      },
      ratelimits: {
        OAUTH_LIMIT: {
          namespace_id: "1001",
          simple: { limit: 20, period: 60 },
        },
        API_LIMIT: { namespace_id: "1002", simple: { limit: 120, period: 60 } },
      },
      bindings: {
        GITHUB_PUBLIC_ORIGIN: origin,
        GITHUB_APP_ID: "99",
        GITHUB_CLIENT_ID: "Iv1.syntheticclientid",
        GITHUB_CLIENT_SECRET: secret,
        GITHUB_PRIVATE_KEY: jwtPem.privateKey,
      },
      outboundService: async (request) => {
        try {
          return await fixture(request);
        } catch (error) {
          mockErrors.push(error);
          return Response.json({}, { status: 500 });
        }
      },
    }),
  );
  t.after(async () => {
    await mf.dispose();
    assert.deepEqual(mockErrors, []);
  });

  let challenge;
  async function fixture(request) {
    const url = new URL(request.url);
    const bearer = request.headers.get("authorization");
    if (url.origin === "https://github.com") {
      assert.equal(url.pathname, "/login/oauth/access_token");
      const form = new URLSearchParams(await request.text());
      assert.equal(form.get("client_secret"), secret);
      assert.equal(form.get("redirect_uri"), origin + "/v1/oauth/callback");
      const verifier = form.get("code_verifier");
      const hash = await crypto.subtle.digest("SHA-256", Buffer.from(verifier));
      assert.equal(Buffer.from(hash).toString("base64url"), challenge);
      return Response.json({
        access_token: accessToken,
        refresh_token: refreshToken,
        expires_in: 3600,
        refresh_token_expires_in: 7200,
      });
    }
    assert.equal(url.origin, "https://api.github.com");
    if (url.pathname === "/app/installations/13/access_tokens") {
      const [header, claims, signature] = bearer.slice(7).split(".");
      assert.equal(JSON.parse(Buffer.from(claims, "base64url")).iss, 99);
      assert.ok(
        verify(
          "RSA-SHA256",
          Buffer.from(header + "." + claims),
          jwtPem.publicKey,
          Buffer.from(signature, "base64url"),
        ),
      );
      assert.deepEqual(await request.json(), {
        repository_ids: [42],
        permissions: { pull_requests: "write" },
      });
      return Response.json({
        token: publisherToken,
        expires_at: new Date(Date.now() + 3600_000).toISOString(),
        permissions: { metadata: "read", pull_requests: "write" },
      });
    }
    if (url.pathname === "/installation/repositories") {
      assert.equal(bearer, "Bearer " + publisherToken);
      return Response.json({
        total_count: installedRepositories.length,
        repositories: installedRepositories,
      });
    }
    if (url.pathname === pullPath + "/reviews") {
      assert.equal(bearer, "Bearer " + publisherToken);
      assert.deepEqual(await request.json(), {
        event: "COMMENT",
        commit_id: pull.head.sha,
        body: "Review",
        comments: [
          { path: "src/app.ts", line: 1, side: "RIGHT", body: "Note" },
        ],
      });
      posted += 1;
      return uncertain
        ? Response.json({}, { status: 502 })
        : Response.json(
            {
              id: 74,
              state: "COMMENTED",
              commit_id: pull.head.sha,
              pull_request_url: "https://api.github.com" + pullPath,
            },
            { status: 201 },
          );
    }
    if (url.pathname === pullPath || url.pathname === pullPath + "/files") {
      assert.ok(
        [accessToken, publisherToken].some(
          (token) => bearer === "Bearer " + token,
        ),
      );
      return Response.json(url.pathname === pullPath ? pull : files);
    }
    assert.equal(bearer, "Bearer " + accessToken);
    switch (url.pathname) {
      case "/user":
        return Response.json({ id: 19, login: "alice" });
      case "/user/installations":
        return Response.json({
          total_count: 1,
          installations: [
            {
              id: 13,
              suspended_at: null,
              permissions: {
                metadata: "read",
                actions: "read",
                checks: "read",
                pull_requests: "write",
              },
            },
          ],
        });
      case "/user/installations/13/repositories":
        return Response.json({ total_count: 1, repositories: [repository] });
      case "/repos/owner/repo":
        return Response.json({ id: 42, permissions: { push: allowed } });
      case "/repos/owner/repo/pulls":
        return Response.json([pull]);
      case "/repos/owner/repo/actions/runs":
        return Response.json({
          workflow_runs: [
            {
              id: 81,
              repository,
              name: "CI",
              status: "completed",
              conclusion: "success",
              updated_at: pull.updated_at,
              check_suite_id: 33,
            },
          ],
        });
      case "/repos/owner/repo/check-suites/33/check-runs":
        return Response.json({
          check_runs: [
            {
              id: 34,
              check_suite: { id: 33 },
              name: "Test",
              status: "completed",
              conclusion: "success",
            },
          ],
        });
      default:
        assert.fail("Unexpected fixture path " + url.pathname);
    }
  }

  function call(path, token, body = {}) {
    return mf.dispatchFetch(origin + "/v1/" + path, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        ...(token ? { authorization: "Bearer " + token } : {}),
      },
      body: JSON.stringify(body),
    });
  }

  async function expectStatus(result, status) {
    const reply = await result;
    assert.equal(reply.status, status, await reply.clone().text());
    assert.equal(reply.headers.get("cache-control"), "no-store");
    return reply;
  }

  await expectStatus(
    mf.dispatchFetch("https://other.example.test/v1/login"),
    404,
  );
  const { attemptId, authorizationUrl, proof } = await (
    await expectStatus(call("login"), 200)
  ).json();
  const authorization = new URL(authorizationUrl);
  challenge = authorization.searchParams.get("code_challenge");
  assert.equal(authorization.origin, "https://github.com");
  assert.equal(authorization.searchParams.get("code_challenge_method"), "S256");
  const state = authorization.searchParams.get("state");
  const legacyCallback =
    origin + "/v1/oauth/callback?code=synthetic_oauth_code&state=" + state;
  const issuer = encodeURIComponent("https://github.com/login/oauth");
  // Validate the issuer before consuming this one-time state.
  for (const query of [
    "&iss=",
    "&iss=" + encodeURIComponent("https://example.test/login/oauth"),
    "&iss=" + issuer + "&iss=" + issuer,
    "&iss=" + issuer + "&state=" + state,
    "&iss=" + issuer + "&unknown=1",
  ]) {
    await expectStatus(mf.dispatchFetch(legacyCallback + query), 422);
  }
  const callback = legacyCallback + "&iss=" + issuer;
  const callbackReply = await expectStatus(mf.dispatchFetch(callback), 200);
  assert.equal(
    callbackReply.headers.get("content-type"),
    "text/html; charset=utf-8",
  );
  assert.equal(callbackReply.headers.get("referrer-policy"), "no-referrer");
  assert.equal(callbackReply.headers.get("x-content-type-options"), "nosniff");
  const page = await callbackReply.text();
  const [, nonce] = /<style nonce="([A-Za-z0-9_-]{43})">/.exec(page);
  assert.match(page, /<h1 id="title">Finish connecting GitHub<\/h1>/);
  assert.match(page, /id="copy-code" type="button" hidden/);
  assert.match(page, /role="status"/);
  assert.ok(page.includes(`<script nonce="${nonce}">`));
  assert.equal(
    callbackReply.headers.get("content-security-policy"),
    `default-src 'none'; script-src 'nonce-${nonce}'; style-src 'nonce-${nonce}'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'`,
  );
  for (const privateValue of [
    accessToken,
    refreshToken,
    secret,
    proof,
    state,
    "synthetic_oauth_code",
  ]) {
    assert.ok(
      !page.includes(privateValue),
      "callback must not echo credentials",
    );
  }
  const [, code] = /<code[^>]*>([A-Za-z0-9_-]{43})<\/code>/.exec(page);
  await expectStatus(mf.dispatchFetch(callback), 401);
  await expectStatus(call("connect", "b".repeat(43), { attemptId, code }), 401);
  const account = await (
    await expectStatus(call("connect", proof, { attemptId, code }), 200)
  ).json();
  assert.deepEqual(Object.keys(account).sort(), ["identity", "token"]);
  assert.deepEqual(account.identity, { id: 19, login: "alice" });
  await expectStatus(call("connect", proof, { attemptId, code }), 401);

  // A callback without the optional issuer still follows the existing flow.
  const legacyLogin = await (await expectStatus(call("login"), 200)).json();
  const legacyAuthorization = new URL(legacyLogin.authorizationUrl);
  challenge = legacyAuthorization.searchParams.get("code_challenge");
  const legacyState = legacyAuthorization.searchParams.get("state");
  const legacyReply = await expectStatus(
    mf.dispatchFetch(legacyCallback.replace(state, legacyState)),
    200,
  );
  assert.ok(
    !legacyReply.headers.get("content-security-policy").includes(nonce),
  );

  const repos = await (
    await expectStatus(call("repositories", account.token), 200)
  ).json();
  assert.deepEqual(repos, [
    { id: 42, installationId: 13, fullName: "owner/repo", private: true },
  ]);
  await expectStatus(
    call("grant", account.token, { ...selection, repositoryId: 43 }),
    403,
  );
  const scope = await (
    await expectStatus(call("grant", account.token, selection), 200)
  ).json();
  const another = await (
    await expectStatus(call("grant", account.token, selection), 200)
  ).json();
  await expectStatus(call("summary", account.token), 401);
  await expectStatus(call("repositories", scope.token), 401);
  const summary = await (
    await expectStatus(call("summary", scope.token), 200)
  ).json();
  assert.equal(summary.checksForRunId, 81);
  assert.equal(summary.checks[0].id, 34);
  const details = await (
    await expectStatus(call("pull", scope.token, 7), 200)
  ).json();
  assert.equal(details.changedFiles, 1);
  const revision = { headSha, baseSha };
  const changed = await (
    await expectStatus(
      call("files", scope.token, { number: 7, revision, page: 1 }),
      200,
    )
  ).json();
  assert.equal(changed.files[0].patchStatus, "available");

  const review = {
    number: 7,
    revision,
    draft: {
      body: "Review",
      comments: [{ path: "src/app.ts", line: 1, side: "RIGHT", body: "Note" }],
    },
  };
  allowed = false;
  await expectStatus(call("review", scope.token, review), 403);
  allowed = true;
  installedRepositories = [repository, { id: 43 }];
  await expectStatus(call("review", scope.token, review), 403);
  installedRepositories = [repository];
  await expectStatus(
    call("review", scope.token, {
      ...review,
      revision: { ...revision, baseSha: "c".repeat(40) },
    }),
    409,
  );
  await expectStatus(
    call("review", scope.token, {
      ...review,
      draft: {
        ...review.draft,
        comments: [{ ...review.draft.comments[0], line: 2 }],
      },
    }),
    409,
  );
  await expectStatus(
    call("review", scope.token, { ...review, event: "APPROVE" }),
    422,
  );
  assert.equal(posted, 0);

  const one = call("review", scope.token, review);
  const two = call("review", another.token, review);
  const results = await Promise.all([one, two]);
  assert.deepEqual(results.map((result) => result.status).sort(), [200, 502]);
  const receipt = await results.find((result) => result.ok).json();
  assert.equal(receipt.commitSha, headSha);
  assert.equal(posted, 1);

  uncertain = true;
  pull.head.sha = "c".repeat(40);
  const next = { ...review, revision: { ...revision, headSha: pull.head.sha } };
  await expectStatus(call("review", scope.token, next), 502);
  await mf.unsafeEvictDurableObject("lynx-github-broker", "GitHubBroker", {
    name: "official-github",
  });
  await expectStatus(call("review", another.token, next), 502);
  assert.equal(posted, 2);

  await expectStatus(call("revoke", scope.token), 200);
  await expectStatus(call("summary", scope.token), 401);
  await expectStatus(call("disconnect", account.token), 200);
  await expectStatus(call("summary", another.token), 401);
});
