import {
  type Credentials,
  type RepoSelection,
  digest,
  now,
  requireValue,
  secret,
} from "./protocol";

const flowSeconds = 600;
const sessionSeconds = 90 * 24 * 3600;

export interface Identity {
  id: number;
  login: string;
}

interface Attempt {
  id: string;
  verifier: string;
}

export interface AccountRow {
  id: number;
  access: string;
  refresh: string;
  access_until: number;
  refresh_until: number;
}

interface ScopeRow extends AccountRow {
  installation: number;
  repository: number;
}

export class BrokerStore {
  private readonly sql: SqlStorage;

  constructor(private readonly storage: DurableObjectStorage) {
    this.sql = storage.sql;
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS flows (
        id TEXT PRIMARY KEY, proof TEXT NOT NULL, state TEXT UNIQUE,
        verifier TEXT NOT NULL, expires INTEGER NOT NULL, code TEXT,
        user_id INTEGER, login TEXT, access TEXT, refresh TEXT,
        access_until INTEGER, refresh_until INTEGER
      );
      CREATE TABLE IF NOT EXISTS accounts (
        id INTEGER PRIMARY KEY AUTOINCREMENT, bearer TEXT NOT NULL UNIQUE,
        user_id INTEGER NOT NULL, access TEXT NOT NULL, refresh TEXT NOT NULL,
        access_until INTEGER NOT NULL, refresh_until INTEGER NOT NULL,
        session_until INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS scopes (
        bearer TEXT PRIMARY KEY, account INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        installation INTEGER NOT NULL, repository INTEGER NOT NULL
      );
      CREATE TABLE IF NOT EXISTS publications (
        installation INTEGER NOT NULL, repository INTEGER NOT NULL,
        number INTEGER NOT NULL, revision TEXT NOT NULL, at INTEGER NOT NULL,
        PRIMARY KEY(installation, repository, number, revision)
      );
      CREATE INDEX IF NOT EXISTS flows_expiry ON flows(expires);
      CREATE INDEX IF NOT EXISTS scopes_account ON scopes(account);
      CREATE INDEX IF NOT EXISTS accounts_expiry ON accounts(session_until);
      CREATE INDEX IF NOT EXISTS refresh_expiry ON accounts(refresh_until);
      CREATE INDEX IF NOT EXISTS publications_expiry ON publications(at);
    `);
  }

  async begin(authorizationUrl: (state: string, challenge: string) => string) {
    const attemptId = secret();
    const proof = secret();
    const state = secret();
    const verifier = secret();
    const [id, proofHash, stateHash, challenge] = await Promise.all(
      [attemptId, proof, state, verifier].map(digest),
    );
    const time = now();
    const inserted = this.sql
      .exec(
        `INSERT INTO flows(id,proof,state,verifier,expires)
       SELECT ?,?,?,?,? WHERE (SELECT count(*) FROM flows WHERE expires>?) < 512
       RETURNING id`,
        id,
        proofHash,
        stateHash,
        verifier,
        time + flowSeconds,
        time,
      )
      .toArray();
    requireValue(inserted.length === 1, 503);
    return {
      attemptId,
      proof,
      authorizationUrl: authorizationUrl(state, challenge),
    };
  }

  async consumeState(state: string): Promise<Attempt> {
    const stateHash = await digest(state);
    return this.storage.transactionSync(() => {
      const [attempt] = this.sql
        .exec<Attempt & Record<string, SqlStorageValue>>(
          "SELECT id,verifier FROM flows WHERE state=? AND expires>?",
          stateHash,
          now(),
        )
        .toArray();
      requireValue(attempt, 401);
      this.sql.exec(
        "UPDATE flows SET state=NULL,verifier='' WHERE id=?",
        attempt.id,
      );
      return attempt;
    });
  }

  async ready(
    attempt: Attempt,
    identity: Identity,
    keys: Credentials,
  ): Promise<string> {
    const code = secret();
    const codeHash = await digest(code);
    const changed = this.sql
      .exec(
        `UPDATE flows SET code=?,user_id=?,login=?,access=?,refresh=?,access_until=?,refresh_until=?
       WHERE id=? AND expires>? RETURNING id`,
        codeHash,
        identity.id,
        identity.login,
        keys.access,
        keys.refresh,
        keys.accessUntil,
        keys.refreshUntil,
        attempt.id,
        now(),
      )
      .toArray();
    requireValue(changed.length === 1, 401);
    return code;
  }

  async finish(attemptId: string, proof: string, code: string) {
    const token = secret();
    const [id, proofHash, codeHash, bearer] = await Promise.all(
      [attemptId, proof, code, token].map(digest),
    );
    return this.storage.transactionSync(() => {
      const time = now();
      const [identity] = this.sql
        .exec<{ id: number; login: string }>(
          "SELECT user_id AS id,login FROM flows WHERE id=? AND proof=? AND code=? AND expires>?",
          id,
          proofHash,
          codeHash,
          time,
        )
        .toArray();
      requireValue(identity, 401);
      this.sql.exec(
        `INSERT INTO accounts(bearer,user_id,access,refresh,access_until,refresh_until,session_until)
         SELECT ?,user_id,access,refresh,access_until,refresh_until,? FROM flows WHERE id=?`,
        bearer,
        time + sessionSeconds,
        id,
      );
      this.sql.exec("DELETE FROM flows WHERE id=?", id);
      return { identity, token };
    });
  }

  account(bearer: string): AccountRow {
    const time = now();
    const [account] = this.sql
      .exec<AccountRow & Record<string, SqlStorageValue>>(
        `SELECT id,access,refresh,access_until,refresh_until FROM accounts
       WHERE bearer=? AND session_until>? AND refresh_until>?`,
        bearer,
        time,
        time,
      )
      .toArray();
    requireValue(account, 401);
    return account;
  }

  scope(bearer: string): ScopeRow {
    const time = now();
    const [scope] = this.sql
      .exec<ScopeRow & Record<string, SqlStorageValue>>(
        `SELECT a.id,a.access,a.refresh,a.access_until,a.refresh_until,s.installation,s.repository
       FROM accounts a JOIN scopes s ON s.account=a.id
       WHERE s.bearer=? AND a.session_until>? AND a.refresh_until>?`,
        bearer,
        time,
        time,
      )
      .toArray();
    requireValue(scope, 401);
    return scope;
  }

  renew(account: AccountRow, keys: Credentials): void {
    const changed = this.sql
      .exec(
        `UPDATE accounts SET access=?,refresh=?,access_until=?,refresh_until=?
       WHERE id=? AND refresh=? AND session_until>? RETURNING id`,
        keys.access,
        keys.refresh,
        keys.accessUntil,
        keys.refreshUntil,
        account.id,
        account.refresh,
        now(),
      )
      .toArray();
    requireValue(changed.length === 1, 401);
  }

  async grant(accountBearer: string, repo: RepoSelection): Promise<string> {
    const token = secret();
    const bearer = await digest(token);
    const account = this.account(accountBearer);
    const inserted = this.sql
      .exec(
        `INSERT INTO scopes(bearer,account,installation,repository)
       SELECT ?,?,?,? WHERE (SELECT count(*) FROM scopes WHERE account=?) < 64 RETURNING bearer`,
        bearer,
        account.id,
        repo.installationId,
        repo.repositoryId,
        account.id,
      )
      .toArray();
    requireValue(inserted.length === 1, 401);
    return token;
  }

  revoke(bearer: string): void {
    this.sql.exec("DELETE FROM scopes WHERE bearer=?", bearer);
  }

  disconnect(bearer: string): void {
    this.sql.exec("DELETE FROM accounts WHERE bearer=?", bearer);
  }

  reserve(repo: RepoSelection, number: number, revision: string): void {
    const inserted = this.sql
      .exec(
        "INSERT OR IGNORE INTO publications VALUES(?,?,?,?,?) RETURNING at",
        repo.installationId,
        repo.repositoryId,
        number,
        revision,
        now(),
      )
      .toArray();
    requireValue(inserted.length === 1, 502);
  }

  release(repo: RepoSelection, number: number, revision: string): void {
    this.sql.exec(
      "DELETE FROM publications WHERE installation=? AND repository=? AND number=? AND revision=?",
      repo.installationId,
      repo.repositoryId,
      number,
      revision,
    );
  }

  cleanup(): boolean {
    const time = now();
    return this.storage.transactionSync(() => {
      this.sql.exec("DELETE FROM flows WHERE expires<=?", time);
      this.sql.exec(
        "DELETE FROM accounts WHERE session_until<=? OR refresh_until<=?",
        time,
        time,
      );
      this.sql.exec(
        "DELETE FROM publications WHERE at<=?",
        time - sessionSeconds,
      );
      return (
        this.sql
          .exec(
            "SELECT 1 FROM flows UNION ALL SELECT 1 FROM accounts UNION ALL SELECT 1 FROM publications LIMIT 1",
          )
          .toArray().length > 0
      );
    });
  }
}
