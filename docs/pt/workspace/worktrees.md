---
title: Worktrees
description: Crie, escolha a base, configure o local e limpe worktrees, a unidade de trabalho do Lynx.
order: 2
icon: git-branch
---

# Worktrees

O worktree é a unidade de trabalho do Lynx. Terminais, abas, diff e layout pertencem a um worktree, e cada tarefa ganha o seu, com branch e pasta próprios.

## Criar

1. `⋯` do projeto → **New worktree**, ou `Ctrl+Shift+N` (macOS: `⌘N`). O atalho usa o projeto do worktree selecionado.
2. **Name**: vira o nome do branch (precisa ser um nome de branch válido do git, como `feature/login`) e da pasta. Caracteres fora de letras, números, `.`, `_` e `-` viram `-` no nome da pasta.
3. **Start from**: escolha o branch base. A lista tem busca (**Search branches…**) e mostra parte dos branches; digite para filtrar.
4. **Create worktree**. A linha aparece como **Creating …** até ficar pronta.

## Onde ficam

Por padrão, ao lado do repositório, nunca dentro dele: para `~/code/app`, os worktrees vão em `~/code/app-worktrees/NOME`.

Para agrupá-los em outro lugar, defina **Settings → Projects → Worktrees → Worktrees folder** (caminho absoluto ou começando com `~`). O destino passa a ser `PASTA/REPOSITÓRIO/NOME`. A **Example destination** mostra o resultado. A mudança vale só para novos worktrees; os existentes não são movidos.

## Na sidebar

Cada worktree mostra o status dos agentes (até 3 badges, depois `+X`) e os rótulos **primary**, **detached** ou **Locked** quando for o caso. O menu `⋯` mostra quantos terminais estão rodando. **Folder is missing** indica que a pasta saiu do disco.

## Remover

`⋯` → **Remove worktree…** apaga a pasta e fecha os terminais. O branch só é apagado se todos os commits estiverem mesclados; senão ele é mantido e o Lynx avisa o motivo.

Com alterações não commitadas, o Lynx pede confirmação extra: **Discard changes and remove** descarta tudo e não dá para desfazer.

## Limpar depois do merge

Quando o pull request é mesclado, o painel mostra **Clean up worktree**: remove a pasta e o branch e fecha os terminais. Ele para se houver alterações não commitadas.

Próximo: [Terminais](./terminals.md).
