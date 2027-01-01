---
title: Projetos e worktrees
description: Defina um projeto padrão e direcione tarefas do bot para projetos, worktrees e hosts exatos.
order: 4
icon: folder-git-2
---

# Projetos e worktrees

## Projeto padrão

Em **Bot → Configuration → Default project**, escolha um projeto ou **No default project**. Num bot que mora num host SSH, as opções são os projetos daquele host que você liberou a ele.

O padrão é só contexto para pedidos sem projeto explícito. Ele não muda a pasta do bot nem cria worktrees, e não dá acesso: um bot já vê todos os projetos registrados. Se o projeto padrão deixar de estar registrado, o bot avisa e pede que você escolha outro.

## Trabalhar em mais de um projeto

No mesmo chat você pode pedir trabalho em projetos diferentes: o bot vê todos os registrados.

1. `bot_list_workspaces` lista os projetos registrados, o padrão e os que o bot pode acessar.
2. `bot_list_workspaces` com `projectId` devolve as worktrees e os hosts exatos (`worktree`, `hostId`) do projeto autorizado. Um projeto sem acesso liberado é recusado.
3. A tarefa indica o destino em `lynx_member_add`, com `target` (`projectId` e, para um checkout específico, `worktree` e `hostId`).

O Lynx confere o registro e a autorização antes de montar o Team. Não adivinha por nome ou caminho: se o destino não resolver para exatamente um checkout registrado, nada é executado, e ele não troca de checkout nem de máquina.

## Novo trabalho ou continuação

- Trabalho novo e separado: `lynx_worker_start` com worktree `new`.
- Mesmo checkout: `current`.
- Continuar uma tarefa: o bot reutiliza o membro existente (`lynx_assign` ou `lynx_ask`). Se a sessão fechou e a tarefa voltou a pendente, `previous` relança no checkout anterior, sem abrir outro.

## Bot de host num projeto deste computador

Um bot que mora num host SSH vê em `bot_list_workspaces` os projetos deste computador (`computer: "desktop"`) e pede cada um com `bot_request`. O pedido aparece no chat e no Inbox com um aviso: **aprovar equivale a deixar a máquina do bot executar comandos neste computador, como você**. A liberação vale para um bot de um host em um projeto, fica guardada só neste computador e é retirada em **Bot → Configuration → Projects**.

Com ela, o bot delega uma tarefa a um worker local (que aparece na conversa e em **Work** como o de um bot local, sem parar para pedir permissão), lê, responde e para esse worker e recebe o relatório, anexa um PNG do projeto no chat e deixa comandos rodando no projeto. Retirar o acesso encerra os workers dele ali e para todos os comandos que ele deixou neste computador. Com o computador desligado, o pedido espera no host e é feito depois. O bot vê o nome de todos os projetos com checkout neste computador, para saber qual pedir; nenhum caminho é enviado.

## Acompanhar

Em **Work**, cada item mostra projeto, checkout e host. Abrindo um item você lê o relatório, e **Open** leva à conversa do worker. Num bot de host, o item mostra também o cartão do worker, e a conversa dele abre por cima da do bot; você lê e escreve nela.

## Veja também

- [Permissões](./permissions.md)
- [Gatilhos](./triggers.md)
