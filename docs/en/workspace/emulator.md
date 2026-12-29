---
title: Android emulator
description: Attach an Android emulator to a worktree, watch it in the Emulator tab and use the emulator_* tools with explicit scope and limits.
order: 5
icon: smartphone
---

# Android emulator

Lynx drives Android emulators (AVDs) and devices through ADB on Linux and Windows. Each emulator session belongs to a worktree and appears in the work area's **Emulator** tab. Only Android is supported; Apple devices are not part of the emulator feature.

## Requirements

- Android SDK with `platform-tools` (`adb`) and the `emulator` package. Lynx looks in `ANDROID_HOME`, `ANDROID_SDK_ROOT`, `~/Android/Sdk` and the `adb` on `PATH`.
- On Linux, the display stream uses the local `scrcpy-server` at `/usr/share/scrcpy/scrcpy-server` (validated version 5.0.1) directly, sending raw H.264 through a private ADB tunnel and decoded by `ffmpeg`. The stream opens no window, caps the longer side at 1920 px and 30 fps, and sends touch directly through the tunnel. If the server or `ffmpeg` is missing or the first frame never arrives, the display falls back to ADB `screencap` captures. The stream does not use a FIFO.
- On Windows, the display stream uses only ADB `screencap`, with no `scrcpy-server`, `ffmpeg` or FIFO.

## Attach and control

In the **Emulator** tab, **Add emulator** lists running emulators and AVDs. Picking a shutdown AVD starts it with `-no-window`, and picking a running emulator or physical device only attaches a session. A worktree can have several emulators. A picker switches between them.

The tab shows the display and accepts touch, swipe, keyboard and Android buttons. **Disconnect** disconnects the session while keeping the emulator running. **Stop** ends the session and shuts the emulator down only when Lynx started it for that worktree. Physical devices and external emulators are never shut down by Lynx. A device that appears as `Unauthorized` in ADB is shown as unavailable and can only be attached after it is authorized.

## Tools for agents

Agents started in a Lynx terminal get the `emulator_*` tools through the CLI and the generated `lynx` skill. Every tool accepts an optional `sessionId` selecting a session from `emulator_list`; without it the tool uses this session's own emulator in the worktree.

- `emulator_list` shows accessible sessions and free AVDs.
- `emulator_open` reuses the session's own emulator or boots a free AVD. `emulator_close` closes a session the session opened itself.
- `emulator_apps` lists the apps installed on the device. `emulator_current_app` shows the current app. `emulator_restart_app` restarts an app by package.
- `emulator_screenshot` returns the image, which the CLI saves to a file and prints the path, like `browser_screenshot`. `emulator_inspect` returns the UIAutomator hierarchy as JSON.
- `emulator_find`, `emulator_click`, `emulator_wait_for` and `emulator_assert` use an exact UI selector: an object with at least one of `text`, `resourceId`, `description` or `className`, where all provided fields are combined with AND and values are exact strings. `emulator_find` lists every matching element, `emulator_click` clicks the single match and refuses a missing or ambiguous match, `emulator_wait_for` waits for the element with optional `timeoutMs` up to 30000 ms, and `emulator_assert` checks existence (`exists` defaults to `true`; `false` requires no match).
- `emulator_tap`, `emulator_swipe`, `emulator_type` and `emulator_key` use normalized 0..1 coordinates and structured Android keys or buttons, with no free shell arguments.
- `emulator_type` accepts printable US ASCII text, plus newline, carriage return and tab, and refuses other control characters or characters outside that set.
- `emulator_key` accepts modifier combinations (Shift, Control, Alt and Meta) through `adb input keycombination`, available on Android 12 or newer. Keys and buttons without modifiers work on earlier versions.
- `emulator_install` accepts only a regular APK inside the worktree, with a relative path. `..`, absolute paths and symlinks leaving the worktree are refused. `emulator_launch` starts a package by name, and `emulator_logs` reads a bounded logcat snapshot.
- `emulator_report` takes `title` and `steps` (`name`, `status` `passed`, `failed` or `skipped`, and optional `detail`) and builds a readable Markdown report. With `screenshot` `true` (default `false`), the response also includes a PNG of the screen as evidence, which the CLI saves to a file and prints the path. The report is not stored on the server.

The owner always comes from the authenticated session, never from an argument. Access is revalidated and serialized on every call, and scope is per worktree: another session or worktree cannot see someone else's session.

## Authorization: own AVD and sharing

An agent may use its **own AVD**, started by Lynx for its session in the worktree. An orchestrator of the same worktree's Team may share the **agent's own AVD** with another live member using `emulator_share` (`sessionId`, `memberId`) and take it back with `emulator_revoke`; sharing applies only to the agent's own AVD, not to manual or external sessions. A shared member can list, read and act on the session, but cannot close, share or revoke it. The share is bound to the member's current session. Revoking, ending the session or changing the member's session removes access on the next call, and nothing restores a revoked share.

A **manual or external session** (a physical device, an emulator started outside Lynx or one you attached) is yours only: there is currently no way to release it to an agent.

## Privacy and devices

An AVD already in use by another agent or worktree is not reopened by name; use the AVD shared through `emulator_share` or pick a free AVD.

Bots, remote SSH terminals and other worktrees do not use the Android emulator and get a clear message explaining why.
