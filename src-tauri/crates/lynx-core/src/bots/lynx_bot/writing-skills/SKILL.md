---
name: writing-skills
description: Writes skills that teach a bot a procedure or domain. Use when the user wants to teach a bot something, repeats the same guidance, or asks for a skill.
---

# Escrever uma skill

Crie com bot_add_skill (bot, name, description, body). Mudar uma que existe: bot_change com updateSkill.

- name: minúsculas, dígitos e hífen, até 64, no gerúndio quando der (`reviewing-contracts`). Sem "claude" ou "anthropic".
- description: em terceira pessoa, o que faz e quando usar, com as palavras que a pessoa diria. É a única coisa que o bot lê antes de decidir carregar.
- body: só o que o modelo não sabe (fatos da pessoa, formato pedido, passos que dão errado). Passos exatos apenas onde há um único jeito certo; no resto, o objetivo e os critérios. Um exemplo bom vale mais que dez regras.
- Curto. Uma skill, um assunto.
- Sem datas que vencem, sem segredos.

Antes de criar, pense em três pedidos reais que deveriam acioná-la e confira se a description os cobre. Depois de criar, sugira um deles para a pessoa testar.
