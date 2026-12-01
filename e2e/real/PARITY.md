# Parity of e2e/real with ui-smoke.mjs (E3)

Run: `bun run tauri build --debug --no-bundle && bun run e2e:parity` (and `bun run e2e:real` for the E2 smoke).
`ui-smoke.mjs` has 552 checks in ~80 sessions; the real harness covers the sessions below. The mock stays.

## Ported (same check names, all passing against the real backend)

| ui-smoke session | area                                          | checks   |
| ---------------- | --------------------------------------------- | -------- |
| 328              | worktrees, shortcuts, tree keys (`smoke.mjs`) | 12       |
| 442              | terminal fits its card, fonts                 | 8        |
| 549, 565         | main screen axe, primary bar, settings modal  | 12       |
| 850              | terminal and worktree settings                | 35 of 37 |

## Differences (input the real app cannot be given the same way)

- Window size: the mock is 1200x760; the real window has its own size, so geometry checks are relative to it.
- `editConfigFile` becomes a real write of `LYNX_HOME/config.json` (the watcher answers in ~1 s).
- The shell list is the machine's `/etc/shells`, not `/bin/zsh`.
- The Nerd Font check prints an icon first; a real shell in an empty HOME draws none.
- Not ported from 850: "Choose folder" (native dialog) and "Open config file" (desktop opener).
- A cold first start failed once (isolation check, before any scenario); the retry passed. Not reproduced since.

## Not ported, and why

- Agents, hooks, launch mode, notifications (`__lynxMock.agent*`, `browserToolsOn`, `lastAgentRun`, `setAgentStatus`): needs Claude/Codex installed and logged in.
- Plan usage (`setPlanUsage`), updates, browser engine (`?engine=missing`), Pull request/checks, Create remote: need `gh`, network or installers the isolated HOME does not have.
- Bots, channels, Jev: need the Claude CLI or provider login.
- Team map with several members, perf (`?perf=team5`), `?mock=crowded|broken|restore|linked`: need scripted backend states; each is a fixture to build (real repos can do `linked`, `crowded`, Changes and Commits).
- The Playwright style (`getByRole`, locators, mouse drags) has no equivalent in the W3C client; each check is rewritten by hand.

## Verdict

Parity is not closed (~67 of 552). E4 (removing the mock) is not done.
