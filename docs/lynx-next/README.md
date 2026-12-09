# Lynx Next: from a signal to a deliberate handoff

Lynx already lets a developer run several agents. The hard part is finding the one that needs a decision, remembering what “done” meant, and checking whether the evidence is for the work actually in front of you. Lynx Next is a functional, opt-in workbench for those jobs. It reuses the real application rather than replacing the canvas, terminal, editor, or Bot chat. The ordinary workspace remains the default.

**Open it:** Settings → Advanced → Open Lynx Next. Use Back to workspace or Escape to return. For a synthetic, credential-free tour, run the dev server and visit `/?mock=full&next=1`; the URL shortcut is dev-only.

## Try the flow

1. **Triage the Inbox.** It reads your existing Team/member and terminal states across registered worktrees, plus pull requests already loaded by Lynx. It does not fetch every remote. The list distinguishes a question, a failure, review work and progress. Press **J / K** in the Inbox to navigate and **/** to search. Dismiss a signal and restore it from Dismissed; that only affects your local view. Open in Team navigates to the original worktree/member, expanding its ancestors when needed.
2. **Write a Mission.** Capture outcome, worktree, boundaries and verifiable acceptance criteria. Entries stay on this device as you edit. Preview the exact brief before activating it. Activation freezes scope locally; it does not launch anything or pass instructions to a bot. Publish Team note is a separate action. Check results yourself and review the worktree's evidence before marking the mission complete.
3. **Review evidence.** Local Git changes use the same staged/unstaged/untracked/conflict diff routing as the editor. Fetch PR checks explicitly for the selected worktree; the remote response is cached by Lynx. The PR branch/revision and check states are shown separately from local changes. A passing report does not validate a dirty checkout, and mismatched local and PR revisions are shown. There is no stage, commit, push or merge action in this surface.
4. **Set up a bot.** Bot Studio saves your draft locally and shows a preview with provider, default model, instructions and no Team binding before calling Lynx's normal create command. It neither launches a turn nor grants access. The resulting bot opens in the ordinary Bot chat.

## What is new (and what is not)

| Surface      | Source and effect                                                                                                                                  | Why it matters                                                                                                                                                      |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Inbox        | Zustand projections over Workspace, Team, Terminal and cached Pull Requests; capped local dismissal list                                           | One queue across worktrees; dismissal does not terminate or hide agents from the Team map. A changed native message/PR revision surfaces again.                     |
| Missions     | Draft → active → complete; up to 50 local missions plus preserved draft edits. Completion is a human checklist, not an automated test claim.       | Acceptance stays attached to a scope instead of being lost in chat. No irrecoverable or remote action from activation.                                              |
| Team handoff | Existing Tauri `team_note_save` compare-and-set. Refuses an unexpected prior version; reports external edits or removal using the live Team store. | Keeps a real, editable Markdown Team note without granting tools, linking context to agents, silently recreating removed notes, or clobbering somebody else's edit. |
| Review       | Existing Git change watcher/refresh, GitHub read command and editor diff route; external check links require an explicit click                     | Human-friendly evidence with exact scope and revision, so a suggested change is not a staging or publishing operation.                                              |
| Bot Studio   | Existing bot list and `bots_create`; grant, auth, model-picker and active-chat flows remain in Bots settings/chat                                  | Preparatory configuration and actual execution stay separate. The preview does not need credentials or infer effective provider capabilities.                       |

This is an additive 0.9.2 frontend slice, not a migration or a complete replacement product. Worktree is an organizational scope, not a security sandbox. Mission and bot drafts are stored in the current webview profile; no sync, encryption, separate per-member access review, or shared audit trail is implied. Team note visibility uses the existing Team permissions after publication. Do not store secrets in instructions or notes. Real provider sign-in/model invocation, GitHub account behavior, cross-platform desktop rendering and ongoing agents are outside this test fixture.

### Design references

- [Linear Inbox](https://linear.app/docs/inbox): priority first and keyboard triage. Lynx makes dismissal local and restorable; it is not deletion of a task or notification at the source.
- [OpenBot agents](https://github.com/nightly-labs/openbot/blob/main/docs/architecture/agents.md): keep a durable brief separate from turns, and make delegation explicit. Lynx's preview stops at activating a brief and publishing a note, without adding a second scheduler.
- [Maestri Notes](https://www.themaestri.app/en/docs/notes) and [Maestro](https://www.themaestri.app/en/docs/maestro): Markdown memory and role-scoped context. Lynx starts with a handoff to the Team's own Notes, not implicit propagation or more canvas wiring.
- [OpenChamber Workflows](https://docs.openchamber.dev/workflows/) and [Walkthrough](https://docs.openchamber.dev/walkthrough/): review the proposal before an operational action, and distinguish staged, unstaged and PR changes. Lynx keeps review and writes on separate surfaces.

### Beyond this preview

1. Persist across machines: introduce signed worktree/mission identifiers, an append-only evidence history and a way to recover archived missions, without migrating notes on first open.
2. Experiment with explicit worker assignment: preview any note/context transmissions, show the actual provider/model and effective scope, and require deliberate approval. Keep the Team map as the live execution surface.
3. Close the review loop: save immutable revision-scoped links to local tests or a fetched PR from a mission. Add an honest “insufficient evidence” state instead of treating a checkbox as verification.
4. Pilot on real desktop fixtures: compare time to find the blocking decision, wrong-worktree opens, replaced drafts, action mistakes and pause duration at 900×560 and 1440×900. Include 100-agent performance only once native measurement can control workload and rendering. This PR makes no native performance claim.

## Validation and captures

```sh
bun install --frozen-lockfile
bun run typecheck
bun run test
CHROME_PATH=/path/to/chromium node e2e/lynx-next.mjs
# Optional: reproduce these captures with synthetic data
LYNX_NEXT_SHOTS=docs/lynx-next/screenshots CHROME_PATH=/path/to/chromium node e2e/lynx-next.mjs
```

The test drives the real app bundle with its existing **in-memory Tauri bridge**. It exercises enabling the preview the same way as the desktop UI; reversible triage after reopening a page, keyboard and search; autosaved mission edits; complete/updated handoff and externally edited Team note; the staged diff's precise IPC request and independent PR fetch; confirmed bot creation with no turn; 900×560 layout, Axe, and Escape. These are Chromium frontend captures (synthetic data), not a native Tauri, live GitHub or authenticated provider run.

| Capture                                                   | Description                                         |
| --------------------------------------------------------- | --------------------------------------------------- |
| [Inbox · desktop](screenshots/01-inbox-desktop.jpg)       | Active signals, scoped context, and the next action |
| [Mission handoff](screenshots/02-mission-handoff.jpg)     | Review scope and acceptance before activation       |
| [Mission completion](screenshots/03-mission-complete.jpg) | User checklist, Team note and evidence link         |
| [Review](screenshots/04-review-evidence.jpg)              | Separate local Git status and remote CI evidence    |
| [Bot Studio](screenshots/05-bot-studio.jpg)               | Confirm configuration before creating the bot       |
| [Inbox · 900×560](screenshots/06-inbox-compact.jpg)       | Primary action remains in view at compact size      |
