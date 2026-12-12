---
title: Instalação
description: Baixe o Lynx, confira os requisitos e deixe um agente de código pronto para uso.
order: 1
icon: download
---

# Instalação

O Lynx é um app desktop que roda vários agentes de código em paralelo, cada um no seu próprio `git worktree`.

## Baixar

Escolha Linux ou Windows na [página de downloads](https://lynx.zdearo.dev/#download).

| Sistema     | Formatos                    |
| ----------- | --------------------------- |
| Linux x64   | `.AppImage`, `.deb`, `.rpm` |
| Windows x64 | `.exe` (NSIS), `.msi`       |
| macOS       | ainda não disponível        |

## Requisitos

O Lynx usa as ferramentas que já estão na sua máquina:

- `git` 2.25 ou superior.
- Pelo menos um agente no `PATH`: `claude`, `codex`, `opencode` ou `omp`.
- `gh` autenticado, só se for usar as funções de pull request (opcional).

Como o Lynx chama o `git` instalado, a sua configuração, hooks e credenciais continuam valendo.

## Ativar os agentes

1. Abra **Settings → Agents & Team → Agents**.
2. Em **On this computer** ficam os agentes detectados. Use **Check again** se instalou um agora.
3. Ligue **Use NOME in Lynx**. Isso adiciona entradas do Lynx na configuração do agente (para acompanhar as sessões) e libera as ferramentas de browser. Desligar remove essas entradas.

Só os agentes ligados aparecem no menu **New terminal**.

## Atualizações

O app se atualiza sozinho em **Settings → Updates**. No Linux, só o AppImage se autoatualiza; `.deb` e `.rpm` ficam por conta do gerenciador de pacotes.

## Browser embutido

O motor do browser (cerca de 140 MB) não vem no instalador. Ele é baixado de dentro do app, em **Settings → Browser & access**, na primeira vez que você precisar dele.

## Próximo passo

[Crie o seu primeiro projeto](./first-project.md).

## Ajuda no aplicativo

Clique no ponto de interrogação da barra lateral para abrir o guia da seção atual. A busca e a troca de idioma funcionam offline. Agentes e bots podem consultar os mesmos guias com `lynx_docs`.
