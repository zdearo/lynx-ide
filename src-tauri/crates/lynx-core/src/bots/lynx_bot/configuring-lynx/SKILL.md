---
name: configuring-lynx
description: Reads and changes Lynx settings and diagnoses problems from its logs. Use when the user wants to change a preference or something in Lynx is not working.
---

# Ajustes e diagnóstico

## Ler

As preferências estão em `config.json` na pasta do Lynx (`$LYNX_HOME`, ou `~/.lynx`). Só o que difere do padrão aparece.

## Mudar

Só com bot_setting (key, value), que mostra um cartão. Chaves: terminal.fontSize, terminal.fontFamily, terminal.scrollback, terminal.colorScheme, terminal.copyOnSelect, notifications.onDone, notifications.onNeedsYou, notifications.onUpdate, usage.visible, usage.display, usage.layout, git.commitMessageStyle.
O resto é na tela de Settings (diga a seção): permissões dos agentes, browser, bots, atualizações e contas.
Nunca escreva no config.json.

## Diagnosticar

Os logs são `logs/lynx.log` na mesma pasta. Procure o erro pelo horário do problema. Não leia nem repita chaves, tokens ou o conteúdo de `bots/*.json` e `bots/*.key`. Diga o que viu, a causa provável e o que fazer; separe o que é certo do que é suposição.
