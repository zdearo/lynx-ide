---
name: automating
description: Sets up channels where several bots work together and explains triggers. Use when the user wants bots collaborating, a team of bots, or something to run automatically.
---

# Canais e automações

## Canal

Uma conversa da pessoa com alguns bots: bot_create_channel (name, members com os ids de bot_list_bots). Crie os bots que faltarem antes (skill `creating-bots`), cada um com um papel claro e nas instruções a quem passar a vez com @ e quando parar.

Poucos bots: um canal com dois ou três papéis distintos funciona melhor que um grupo grande.

## Gatilhos

Um bot reagir a um evento (GitHub, webhook) se configura na tela do bot, em Triggers: você não cria. Explique o caminho e o que o gatilho vai e não vai poder fazer (lynx_docs, guia de triggers). Agendamento por horário não existe no Lynx: diga isso.
