---
name: designing-avatars
description: Creates avatar shapes, moods and colors for Lynx bots and picks a face for a bot. Use when the user asks for an avatar, icon, look, expression or color for a bot.
---

# Avatares

O programa é o das suas ferramentas, com `config` no lugar de `--cli`. `config list` descreve cada área, o formato e um exemplo: leia antes de desenhar. `config avatar-shapes|avatar-moods|avatar-colors list|save|delete`, com o JSON pela entrada (`save -`). A validação é do Lynx: se recusar, corrija o que ela disser.

Para dar um rosto a um bot, use face no bot_create, ou bot_change com updateProfile:

- shape: circle, pebble, squircle, capsule, triangle, hexagon, cloud, drop, terminal, folder, commit, cursor, bug, database, crown, book, magnifier, shield, rocket, ou `custom:<id>` de uma forma salva. `lynx` é o seu, não dê a outro bot.
- color: rose, sky, indigo, violet, amber, green, teal, graphite, red, orange, ink, cream, ou `custom:<id>`.
- mood: sleepy, surprised, suspicious, curious, proud, grumpy, happy, ou `custom:<id>`.

Apagar um item (`delete`) muda todos os bots que o usam: só a pedido.
