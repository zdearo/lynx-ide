---
title: Projetos e worktrees
description: Defina um projeto padrão e direcione tarefas do bot para projetos, worktrees e hosts exatos.
order: 4
icon: folder-git-2
---

# Projetos e worktrees

## Projeto padrão

Em **Bot → Configuration → Default project**, escolha um projeto ou **No default project**.

O padrão é só contexto para pedidos sem projeto explícito. Ele **não dá acesso**, não muda a pasta do bot e não cria worktrees. O acesso continua em [Permissões](./permissions.md#acesso-a-projetos). Se o projeto padrão deixar de estar registrado, o bot avisa e pede que você escolha outro.

## Trabalhar em mais de um projeto

No mesmo chat você pode pedir trabalho em projetos diferentes, desde que tenham sido liberados.

1. `bot_list_workspaces` lista os projetos registrados, o padrão e os que o bot pode acessar.
2. `bot_list_workspaces` com `projectId` devolve as worktrees e os hosts exatos (`worktree`, `hostId`) do projeto autorizado. Um projeto sem acesso liberado é recusado.
3. A tarefa indica o destino em `lynx_member_add`, com `target` (`projectId` e, para um checkout específico, `worktree` e `hostId`).

O Lynx confere o registro e a autorização antes de montar o Team. Não adivinha por nome ou caminho: se o destino não resolver para exatamente um checkout registrado, nada é executado, e ele não troca de checkout nem de máquina.

## Novo trabalho ou continuação

- Trabalho novo e separado: `lynx_worker_start` com worktree `new`.
- Mesmo checkout: `current`.
- Continuar uma tarefa: o bot reutiliza o membro existente (`lynx_assign` ou `lynx_ask`). Se a sessão fechou e a tarefa voltou a pendente, `previous` relança no checkout anterior, sem abrir outro.

## Acompanhar

Em **Activity**, cada item mostra projeto, checkout e host. **Open in Team** abre a equipe que originou a tarefa.

## Veja também

- [Permissões](./permissions.md)
- [Gatilhos](./triggers.md)
