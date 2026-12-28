---
title: Chat
description: Converse com o OpenCode sobre um worktree, sem terminal, com aprovação de cada ação que pedir permissão.
order: 3
icon: bot
---

# Chat

O chat é uma segunda forma de ver um worktree: em vez do mapa com os terminais, uma conversa com o agente. Ele ainda está no começo.

## Ligar

Em **Settings → System → Layout**, escolha **Chat** em **Worktree view**. Escolher **Canvas** volta ao mapa. Trocar não encerra terminais nem conversas.

É preciso ter o [OpenCode](https://opencode.ai) instalado e logado. Ele é iniciado na sua primeira mensagem, no worktree selecionado.

## Usar

- **Enter** envia e **Shift+Enter** quebra a linha.
- Quando o OpenCode pede permissão, o pedido aparece na conversa, com o texto que entra e sai nas edições.
- Cada resposta começa com uma linha **Worked for**, com o tempo e o número de passos. Enquanto o agente trabalha, ela mostra o pensamento ou a ferramenta do momento. Clique na seta para ver todos os passos e pensamentos.
- O botão de parar cancela a resposta em andamento.
- O botão de nova conversa encerra o agente e limpa a tela.

Se as permissões aparecem ou não é decidido pela sua configuração do OpenCode.

## O que o Lynx muda

Só no processo do chat, o Lynx desliga os subagents nativos do OpenCode e acrescenta uma instrução para delegar por workers do Lynx. Seus arquivos de configuração não são alterados.

## Limitações atuais

- A conversa não é salva: fechar o Lynx a apaga.
- O chat ainda não consegue iniciar workers do Lynx.
- Não há escolha de modelo na tela, nem hosts SSH, nem outros agentes.
