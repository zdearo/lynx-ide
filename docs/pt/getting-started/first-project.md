---
title: Primeiro projeto
description: Adicione um repositório, crie um worktree e inicie um agente em poucos minutos.
order: 2
icon: rocket
---

# Primeiro projeto

Pré-requisito: o Lynx [instalado](./installation.md) e ao menos um agente ligado.

## 1. Adicionar o projeto

Na tela inicial (**Add a project to get started**) ou em **Home → Add project**, escolha:

- **Open folder**: seleciona um repositório git que já existe.
- **Clone repository**: informe a **Git URL** e, neste computador, a **Location**.
- **New project**: informe **Project name**, escolha a **Location** e confirme com **Create project**. O Lynx cria a pasta do projeto dentro dessa localização e roda `git init` nela.

As mesmas opções valem em outra máquina: escolha antes em **Machine**.

Se a pasta escolhida não for um repositório git, o Lynx avisa que ela não é um. Veja mais em [Projetos](../workspace/projects.md).

## 2. Criar um worktree

Cada tarefa ganha o seu próprio worktree, com branch e pasta separadas.

1. No menu `⋯` do projeto, use **New worktree** (ou `Ctrl+Shift+N`; no macOS, `⌘N`).
2. Preencha **Name**, por exemplo `feature/login`. Ele vira o nome do branch e da pasta.
3. Em **Start from**, escolha a base.
4. Clique em **Create worktree**.

Mais detalhes em [Worktrees](../workspace/worktrees.md).

## 3. Iniciar um agente

Um worktree vazio mostra **Start an agent or open a shell.** Abra o menu **New terminal** (`Ctrl+Shift+T`; no macOS, `⌘T`) e escolha o agente ou **Shell**. O terminal abre já dentro da pasta do worktree.

A sessão na barra lateral mostra o status do agente: `working`, `needs you`, `done` ou `idle`. Veja [Terminais](../workspace/terminals.md).

## 4. Repetir em paralelo

Crie outro worktree no mesmo projeto e inicie outro agente. Os dois trabalham isolados, sem pisar nos arquivos um do outro.
