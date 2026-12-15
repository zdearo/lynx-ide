// Starts tauri-driver around the real app with every directory the app writes inside a temporary folder,
// and proves, before any scenario runs, that the app really used it.
import { spawn, execFileSync } from "node:child_process";
import { createServer } from "node:net";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  realpathSync,
  rmSync,
  statSync,
} from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { AppSession, sleep } from "./webdriver-client.mjs";

const REAL_DIRS = () => {
  const home = homedir();
  const data = join(home, ".local", "share");
  const apps = existsSync(data)
    ? readdirSync(data).filter((n) => n.startsWith("dev."))
    : [];
  return [
    join(home, ".lynx"),
    join(home, ".lynx-dev"),
    ...apps.map((n) => join(data, n)),
  ];
};

// Newest modification time under a path, so any write by the app shows up.
const newestWrite = (path) => {
  if (!existsSync(path)) return 0;
  const stat = statSync(path);
  if (!stat.isDirectory()) return stat.mtimeMs;
  return readdirSync(path).reduce(
    (max, name) => Math.max(max, newestWrite(join(path, name))),
    stat.mtimeMs,
  );
};

// A free port, so a driver left running by someone else is never talked to by mistake.
const freePort = () =>
  new Promise((resolve, reject) => {
    const server = createServer().unref().on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });

export async function startIsolatedApp({ application }) {
  const port = await freePort();
  const nativePort = await freePort();
  const root = realpathSync(mkdtempSync(join(tmpdir(), "lynx-e2e-")));
  const dirs = {
    root,
    home: join(root, "home"),
    lynxHome: join(root, "lynx-home"),
    data: join(root, "xdg-data"),
  };
  for (const dir of Object.values(dirs)) mkdirSync(dir, { recursive: true });

  const driverBinary =
    process.env.TAURI_DRIVER ??
    join(homedir(), ".cargo", "bin", "tauri-driver");
  const before = REAL_DIRS().map((dir) => [dir, newestWrite(dir)]);

  // The installed app's variables must not leak in; HOME and XDG_* keep the database and agent files inside `root`.
  const env = Object.fromEntries(
    Object.entries(process.env).filter(([name]) => !name.startsWith("LYNX_")),
  );
  Object.assign(env, {
    LYNX_HOME: dirs.lynxHome,
    HOME: dirs.home,
    XDG_DATA_HOME: dirs.data,
    XDG_CONFIG_HOME: join(root, "xdg-config"),
    XDG_CACHE_HOME: join(root, "xdg-cache"),
    XDG_STATE_HOME: join(root, "xdg-state"),
    GIT_CONFIG_GLOBAL: join(root, "gitconfig"),
    GIT_CONFIG_NOSYSTEM: "1",
    WEBKIT_DISABLE_DMABUF_RENDERER: "1",
  });
  const driver = spawn(
    driverBinary,
    ["--port", String(port), "--native-port", String(nativePort)],
    { env, stdio: ["ignore", "pipe", "pipe"] },
  );
  let driverLog = "";
  driver.stdout.on("data", (chunk) => (driverLog += chunk));
  driver.stderr.on("data", (chunk) => (driverLog += chunk));
  await sleep(800);

  const session = new AppSession(`http://127.0.0.1:${port}`);
  const stop = async () => {
    await session.close().catch(() => {});
    driver.kill();
    const touched = before
      .filter(([dir, time]) => newestWrite(dir) > time)
      .map(([dir]) => dir);
    // The native webview can still finish a write as its driver shuts down.
    rmSync(root, { recursive: true, force: true, maxRetries: 5 });
    return touched;
  };
  try {
    await session.open(application);
    await session.waitFor(
      async () => {
        try {
          return await session.run(
            "return document.querySelector('#root')?.children.length > 0",
          );
        } catch (error) {
          // WebKit may replace the initial document during the very first probe.
          if (String(error).includes("before the unload event")) return false;
          throw error;
        }
      },
      20000,
      "the app to render",
    );
    const proof = await proveIsolation(session, dirs);
    return { session, dirs, proof, stop };
  } catch (error) {
    await stop();
    throw new Error(
      `isolation check failed: ${error.message}\n${driverLog.slice(-1500)}`,
    );
  }
}

// Fails unless the app itself says it uses the temporary home, and its database sits in the temporary data folder.
async function proveIsolation(session, dirs) {
  const logFile = join(dirs.lynxHome, "logs", "lynx.log");
  await session.waitFor(
    () =>
      existsSync(logFile) &&
      readFileSync(logFile, "utf8").includes("LYNX_HOME"),
    10000,
    "the app log",
  );
  const line = readFileSync(logFile, "utf8")
    .split("\n")
    .find((l) => l.includes("LYNX_HOME"));
  if (!line.trim().endsWith(`LYNX_HOME ${dirs.lynxHome}`))
    throw new Error(`the app reports another LYNX_HOME: ${line}`);
  const databases = findFiles(dirs.data, "app.db");
  if (databases.length !== 1)
    throw new Error(
      `expected one app.db under ${dirs.data}, found ${databases.length}`,
    );
  const repos = await session.ipc("list_repos");
  if (repos.length !== 0)
    throw new Error(`the database is not empty: ${repos.length} repos`);
  return { logLine: line.trim(), database: databases[0] };
}

function findFiles(dir, name) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory()
      ? findFiles(join(dir, entry.name), name)
      : entry.name === name
        ? [join(dir, entry.name)]
        : [],
  );
}

export const git = (cwd, ...args) =>
  execFileSync(
    "git",
    ["-c", "user.name=e2e", "-c", "user.email=e2e@example.invalid", ...args],
    { cwd },
  ).toString();
