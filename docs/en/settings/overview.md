---
title: Settings
description: "A map of Lynx settings: sections, search, the config.json file and what each option controls."
order: 1
icon: settings
---

# Settings

Settings open full screen, without unmounting the workspace. They apply to this installation of Lynx.

## Open and search

- Shortcut: `Cmd+,` on macOS, `Ctrl+,` elsewhere, or **Settings** in the primary bar.
- **Back to workspace** returns to your work.
- **Search settings** finds options by name or related words (for example "font size", "shell" or "worktrees folder") and jumps straight to the field. Each result shows the current value when it is safe to show.
- **Reset to default** puts a field back to its default.

## Sections

| Section          | What it controls                                                                                                                                                             |
| ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Overview         | Common shortcuts and anything that needs attention                                                                                                                           |
| Terminal         | Appearance (font, size, theme, text colours) and behavior (shell, scrollback, copy on release, bell, closing, terminals in a separate process)                               |
| Projects         | **Worktrees**: where new worktrees live. **Git**: agent, style and instructions for commit messages                                                                          |
| Agents & Team    | **Setup**: turn agents on, launch mode and arguments. **Team**: orchestration. **Plan limits**: plan usage in the footer                                                     |
| Bots & accounts  | Providers for bots, memory and model routing                                                                                                                                 |
| Connections      | Apps connected once; each bot picks what it uses                                                                                                                             |
| Browser & access | **Permissions**: what agents do in the browser, on which sites, and the additional script, upload and download permissions. **Browser engine**: install or update the engine |
| System           | System notifications                                                                                                                                                         |
| Advanced         | Performance capture and the config file path                                                                                                                                 |
| Updates          | Check for and install new versions                                                                                                                                           |

Details: agents in [Agents](../agents/overview.md), orchestration in [Team](../agents/team.md), browser in [Browser](../workspace/browser.md).

## Options that matter most

- **Worktrees folder**: applies to new worktrees only; empty creates them next to each repository. Existing ones are not moved.
- **Shell** (Terminal): program for new terminals; the default is the login shell.
- **Launch mode** (Agents): Manual or YOLO. See [Agents](../agents/overview.md).
- **Commit message agent**: Automatic uses the first one installed among Claude Code, Codex and OpenCode.
- **Browser permissions**: **Full control**, **Read only** or **Nothing** and the site list. The additional powers (**Run scripts in pages**, **Upload files into pages**, **Download files from pages**) start off, ask for confirmation and still require Full control. See [Browser](../workspace/browser.md).
- **Notifications**: alerts for agent finished, agent needs you and new version, only while the window is not in front. Your system must allow notifications for Lynx.
- **Updates**: automatic check on start and every few hours. Updating replaces only the app; projects, worktrees and settings stay. On Linux, self-update works for the AppImage only.

## The config.json file

Preferences live in `~/.lynx/config.json` (the `LYNX_HOME` variable changes the folder). **Advanced > Config file** opens the file or copies its path. You can edit it by hand:

- An invalid field is reported and falls back to its default, without breaking the rest.
- Only keys that differ from the default are written; unknown keys and their order are preserved.
- If the file is not valid JSON, Lynx **does not overwrite it**: it shows a warning and disables the fields until you fix it.
- Secrets (login tokens) never go in this file.
- Changes made outside the app take effect without a restart.

Example, only to illustrate the keys:

```json
{
  "agents": {
    "launchMode": "manual",
    "launchArguments": { "claude": "--model opus" }
  },
  "browser": {
    "agentAccess": "readOnly",
    "allowedSites": ["example.com"],
    "agentEvaluate": false,
    "agentUpload": false,
    "agentDownload": false
  },
  "orchestration": { "enabled": true }
}
```

## See also

- [SSH hosts](../remote/ssh.md)
