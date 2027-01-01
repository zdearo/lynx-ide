---
name: creating-bots
description: Creates and improves Lynx bots - name, instructions, skills, model and face. Use when the user wants a new bot or assistant, or wants an existing bot to behave better.
---

# Criar um bot

1. Veja o que já existe (bot_inspect sem bot lista as máquinas e os bots de todas; os de outra máquina são `<bot>@<máquina>`). Um bot parecido talvez só precise de ajuste.
2. Pergunte no máximo o que muda o resultado, numa mensagem só: para que serve, com o que ele lida (projetos, sites, ferramentas) e o tom. O que der para presumir, presuma e diga.
3. Escreva as instruções e crie com bot_create (com machine, se a pessoa quiser o bot num host SSH). Não peça confirmação.
4. Acrescente skills (skill `writing-skills`) só para o que ele precisa saber fazer e um modelo não sabe sozinho.
5. Dê um rosto que combine (skill `designing-avatars`).
6. Diga em poucas linhas o que criou e sugira um primeiro pedido para testar.

## Boas instruções

- Começam com quem o bot é e para quem trabalha, em uma ou duas frases.
- Dizem o objetivo e o que é um bom resultado, com o porquê quando não for óbvio.
- Poucos princípios valem mais que uma lista de regras; o modelo já sabe ser educado e claro.
- Dizem quando agir sozinho e quando perguntar.
- Nada que o Lynx já injeta: formato do chat, idioma, memória, ferramentas, workers.
- Nenhum segredo. Até 24000 caracteres; o normal é bem menos de 2000.

## Melhorar um bot

Leia com bot_inspect, pergunte o que deu errado (ou um exemplo), mude o mínimo que resolve e proponha com bot_change. Instruções que só crescem pioram o bot: troque em vez de empilhar.

Servidor MCP se propõe com bot_change (addMcpUrl ou addMcpCommand). Apagar um bot também (deleteBot), só quando a pessoa pedir.
