---
version: 1
slug: "src-app-tsx"
primary_target: "src/App.tsx"
related_targets: []
---

# Surface brief: main window

## Scope

Mode: Operate. Surface: the whole app window. English UI strings kept in `src/ui-copy/`.

## Audience, job, task

Developer running several coding agents in parallel. Picks a project, talks to an agent, follows its steps and workers, and reviews the result without leaving the window, which is often half-screen (~950px).

## Chosen direction

Conversation-first, with OpenCode desktop as the reference. Left: activity bar and Home (New session, Inbox, search, pinned bots, projects and their sessions). Centre: the conversation, with a composer that grows. Right: the work area (Files, Changes, Pull request, Notes and open tabs), driven from the top strip.

## Direction contract

Dark rounded blocks with gaps, no outlines, 28px controls, 13px design type scaled by 14/13, Phosphor icons, short motion on everything that enters or leaves. The rules are in `AGENTS.md`, section Interface.
