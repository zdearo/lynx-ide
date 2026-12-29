---
title: Terminais
description: Abra shells e agentes num worktree, acompanhe o status e entenda como restaurar sessões.
order: 3
icon: terminal
---

# Terminais

Cada worktree tem os seus terminais, em abas. Um terminal sempre abre na pasta do worktree.

## Abrir

Use o menu **New terminal** ou `Ctrl+Shift+T` (macOS: `⌘T`), que abre um shell:

- **Shell**: um shell comum.
- Um agente (Claude Code, Codex, OpenCode, OMP): só aparece se estiver ligado em **Settings → Agents & Team → Agents**.
- **Custom command…**: digita o comando num shell novo do worktree, por exemplo `claude --resume`, e executa com **Run**.

Feche a aba com `Ctrl+Shift+W` (macOS: `⌘W`) ou **Close terminal**. Se o processo ainda estiver vivo, o Lynx pede confirmação (configurável).

## Status dos agentes

A sidebar mostra um badge por agente: `working`, `needs you`, `done`, `idle` ou `status unknown`. O status vem dos hooks do próprio agente; sem hook ele fica desconhecido. Shells comuns não têm badge. O Lynx pode notificar quando um agente precisa de você.

## Sessões e restauração

- Ao reabrir o app, um terminal que estava aberto mostra **Restore**. Restaurar o inicia de novo no worktree, e um agente retoma a conversa.
- **Sleep terminal** deixa o terminal dormindo (`sleeping`).
- Ao fechar o Lynx com terminais rodando, ele pergunta se **Keep them running** ou **End them**.
- Em terminais SSH, **Reconnect** volta à mesma sessão no host sem reiniciar o que rodava.

## Ajustes

Em **Settings → Terminal**: shell, fonte, scrollback, **Copy selection on release**, **Close tab when the program exits** e **Confirm before closing a running tab**. Mudanças de shell valem para novos terminais. Em **Settings → Agents & Team → Agents**, o **Launch mode** alterna entre **YOLO**, o padrão (pula os pedidos de permissão), e **Manual** (mantém-os). Vale para terminais e conversas.

Voltar: [Worktrees](./worktrees.md).
