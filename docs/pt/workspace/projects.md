---
title: Projetos
description: Adicione, organize em workspaces e grupos, e remova projetos da lista sem apagar nada do disco.
order: 1
icon: folder-git-2
---

# Projetos

Um projeto é um repositório git registrado no Lynx. Ele aparece no painel **Projects** com os seus worktrees.

## Adicionar

Em **Add project**, escolha a máquina em **Machine** (o campo só aparece quando há máquinas cadastradas; o padrão é **This computer**) e uma das três opções, iguais em qualquer máquina:

- **Open folder**: um repositório git que já existe.
- **Clone repository**: baixa um repositório pela **Git URL**.
- **New project**: um repositório vazio, criado por `git init` numa pasta nova dentro da **Location** escolhida.

Dentro de um workspace, **New group…** cria um grupo ali.

## Organizar

A sidebar tem dois níveis de organização:

- **Workspace**: o nível de cima, trocado pelo seletor na faixa do topo (Ctrl+Shift+O, ou ⌘O no macOS, abre o menu; Ctrl+1–9 ou ⌘1–9 troca direto). Renomear e excluir ficam no `⋯` de cada workspace. Projetos soltos ficam em **No workspace**. O ícone do workspace é escolhido no mesmo `⋯`, em **Change icon…**.
- **Group**: uma camada dentro do workspace. Grupos contêm projetos, não outros grupos.

Use **New workspace…** e **New group…** para criá-los. Para mover um projeto, use `⋯` → **Move project…** e escolha o destino. Mover só muda a sidebar: arquivos, worktrees e terminais em execução ficam onde estão.

Excluir um workspace ou grupo também não apaga nada do disco: os projetos sobem de nível ou vão para **No workspace**.

Pastas e workspaces recolhidos mostram um resumo à direita, com projetos, worktrees, agentes rodando e agentes que precisam de você.

## Vincular a uma pasta do disco

Em um workspace ou grupo, escolha **Choose folder…** (**Link to a folder on disk**). O Lynx descobre os repositórios git dentro do diretório e novos projetos aparecem sozinhos. Use **Rescan folder** para reler e **Unlink from disk…** para parar de seguir; o que já foi criado vira itens comuns.

## Buscar e filtrar

O campo **Search projects and branches** encontra projetos e branches. O botão **Active projects only**, ao lado da busca, mostra só os projetos com terminal rodando.

## Remover da lista

`⋯` → **Remove from list**. Nada é apagado do disco e os worktrees ficam onde estão. Projetos descobertos por uma pasta vinculada só voltam se você desvincular a pasta.

Se a pasta sumiu, o projeto aparece como **Not found**.

## Ícone

No menu `⋯` do projeto, **Change icon…** aceita PNG, JPG e WebP de até 5 MB e 4.096 px por lado. **Use default** restaura o original.

Próximo: [Worktrees](./worktrees.md).

## Janelas separadas

Use **Window → Open in new window** num workspace, projeto, worktree ou bot. A janela separada mostra só o que você moveu, com um layout feito para aquilo:

- **Workspace:** um quadro das sessões: precisam de você, trabalhando, prontas ou paradas. Abra um cartão para trabalhar nele e use **Board** para voltar.
- **Projeto:** os worktrees à esquerda, cada um com as suas sessões.
- **Worktree:** as sessões em abas no topo.
- **Terminal:** só o terminal.
- **Bot:** as threads, a conversa e a atividade.

Os botões do topo mostram a janela principal, devolvem para ela o que está na tela e listam o que espera por você nesta janela.
