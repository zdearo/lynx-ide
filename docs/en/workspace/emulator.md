---
title: Android emulator
description: Attach an Android emulator to a worktree, watch it on the Team map and use the emulator_* tools with explicit scope, sharing and limits.
order: 5
icon: smartphone
---

# Android emulator

Lynx drives Android emulators (AVDs) and devices through ADB on Linux and Windows. Each emulator session belongs to a worktree and appears on the **Team** map as an interactive card.

## Requirements

- Android SDK with `platform-tools` (`adb`) and the `emulator` package. Lynx looks in `ANDROID_HOME`, `ANDROID_SDK_ROOT`, `~/Android/Sdk` and the `adb` on `PATH`.
- On Linux, the display stream uses the local `scrcpy-server` at `/usr/share/scrcpy/scrcpy-server` (validated version 5.0.1) directly, sending raw H.264 through a private ADB tunnel and decoded by `ffmpeg`. The stream opens no window, caps the longer side at 1920 px and 30 fps, and sends touch directly through the tunnel. If the server or `ffmpeg` is missing or the first frame never arrives, the display falls back to ADB `screencap` captures. The stream does not use a FIFO.
- On Windows, the display stream uses only ADB `screencap`, with no `scrcpy-server`, `ffmpeg` or FIFO.

## Attach and control

On the Team map, **Add emulator** lists running emulators and AVDs. Picking a shutdown AVD starts it with `-no-window`, and picking a running emulator or physical device only attaches a session. A worktree can have several emulators.

The card shows the display, accepts touch, swipe, keyboard and Android buttons, and can be resized, minimized or focused like the other media cards. **Disconnect** disconnects the session while keeping the emulator running. **Stop** ends the session and shuts the emulator down only when Lynx started it for that worktree. Physical devices and external emulators are never shut down by Lynx. A device that appears as `Unauthorized` in ADB is shown as unavailable and can only be attached after it is authorized.

## Tools for agents

Agents started in a Lynx terminal get the `emulator_*` tools through the CLI and the generated `lynx` skill:

- `emulator_list` shows accessible sessions and free AVDs.
- `emulator_open` reuses the session's own emulator or boots a free AVD. `emulator_close` closes a session the session opened itself.
- `emulator_screenshot` returns the image, which the CLI saves to a file and prints the path, like `browser_screenshot`. `emulator_inspect` returns the UIAutomator hierarchy as JSON.
- `emulator_tap`, `emulator_swipe`, `emulator_type` and `emulator_key` use normalized 0..1 coordinates and structured Android keys or buttons, with no free shell arguments.
- `emulator_type` accepts printable US ASCII text, plus newline, carriage return and tab, and refuses other control characters or characters outside that set.
- `emulator_key` accepts modifier combinations (Shift, Control, Alt and Meta) through `adb input keycombination`, available on Android 12 or newer. Keys and buttons without modifiers work on earlier versions.
- `emulator_install` accepts only a regular APK inside the worktree, with a relative path. `..`, absolute paths and symlinks leaving the worktree are refused. `emulator_launch` starts a package by name, and `emulator_logs` reads a bounded logcat snapshot.

The owner always comes from the authenticated session, never from an argument. Access is revalidated and serialized on every call. The person's sessions are not accessible, and another session or worktree cannot see someone else's session.

## Share and revoke

An orchestrator of the same worktree's Team may share an emulator session its own session created with another live member using `emulator_share` (`sessionId`, `memberId`) and take it back with `emulator_revoke`. A shared member can list, read and act on the session, but cannot close, share or revoke it. The share is bound to the member's current session. Revoking, ending the session or changing the member's session removes access on the next call, and nothing restores a revoked share.

## Privacy and devices

There is no manual device ACL yet. The CLI therefore limits agents to **their own AVD** (started by Lynx for that session) or a **session explicitly ceded** through `emulator_share`. Physical devices, emulators started outside Lynx and devices attached to the canvas only for manual use are **denied** to agents even when already attached. They do not appear in `emulator_list` and cannot be opened by id. An AVD already in use by another agent or worktree is not reopened by name either. Use the shared session or pick a free AVD.

Bots and remote SSH terminals do not use the Android emulator and get a clear message explaining why.
