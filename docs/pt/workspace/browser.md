---
title: Browser
description: Use o browser embutido do Lynx, instale o motor, deixe agentes navegarem com limites e assuma o controle quando quiser.
order: 4
icon: globe
---

# Browser

O Lynx traz um browser embutido (Chromium) para você abrir páginas ao lado do código e para os agentes navegarem, lerem e testarem. Cada aba pertence a um worktree.

## Instalar o motor

O motor não vem no app: é um programa separado, baixado uma vez para `~/.lynx/engine/` (cerca de 140 MB). Disponível para Linux x64 e Windows x64; macOS ainda não.

1. Abra o browser. Se faltar o motor, aparece **The browser needs its engine**.
2. Clique em **Download the engine**. O Lynx confere a assinatura e o SHA-256 antes de instalar.
3. Para gerenciar depois: **Settings > Browser & access > Browser engine** (**Download**, **Update**, **Download again**, **Remove**).

Se o motor foi feito para outra versão do Lynx, aparece **The browser engine needs an update**. Compilando o Lynx do código-fonte, rode `bun run browser:engine`.

## Abas

A aba **Browser** do painel direito lista as abas do worktree selecionado: miniatura, endereço, estado (**Loading**, **Loaded**) e a marca do agente que trabalha nela.

- **New tab** abre uma aba; clique numa linha para mostrá-la na área central.
- A barra de endereço tem voltar, avançar, recarregar e parar.
- **Open in a separate window** move a aba para uma janela própria; fechar a janela a traz de volta.
- O perfil é efêmero: não guarda login nem cookies entre execuções.

## Deixar o agente usar uma aba

Cada worktree tem uma **aba do agente**. Os agentes ligados em [Settings](../settings/overview.md) recebem as ferramentas do browser e trabalham em segundo plano nessa aba; ela fica marcada como **Agent's tab**. Para dar uma aba sua ao agente, use **Let the agent use this tab**: a aba que ele usava antes continua aberta como aba comum.

Quando o agente age, a barra mostra "<agente> is in control" e a página desenha o ponteiro dele e o que está fazendo.

### Assumir o controle

Use **Take over this tab** para operar a aba. O agente espera até você usar **Give back to the agent**. Um bot que estava usando a aba fica pausado até você usar **Resume the bot**.

## Limites para agentes

Em **Settings > Browser & access > Permissions**:

- **What agents can do in the browser**: **Full control** (padrão), **Read only** (abrir e ler páginas, mas sem clicar, digitar ou escolher) ou **Nothing** (sem ferramentas). Full control pede confirmação.
- **Sites agents may visit**: um site por linha, como `example.com`; cada nome vale também para os subdomínios. Vazio libera qualquer site. Um clique que leve a um site fora da lista deixa a página em `about:blank`.

Os limites valem a cada chamada, no backend.

## O que o agente consegue fazer

Ler a página (snapshot com referências estáveis), abrir endereços, voltar e avançar, clicar, digitar, pressionar teclas, rolar, esperar, tirar screenshot, escolher opções de `select`, e ler console e requisições de rede (somente leitura). Cliques e teclas entram como entrada real do motor. O agente as chama pela skill `lynx`; veja [Agentes](../agents/overview.md).

Para não travar o agente, o Lynx responde sozinho ao que ninguém está lá para responder: `alert` é fechado, `confirm` e `prompt` recebem "não", permissões (câmera, microfone, localização) são negadas e downloads e seletores de arquivo são bloqueados.

## Gravar passos como skill

Com a aba sob seu controle, **Record steps** grava o que você faz. Ao parar (**Stop**), revise os passos, dê um nome (letras minúsculas, dígitos e hífens) e uma descrição, e escolha o bot que guarda a skill (**Save as skill**). Nada é salvo antes de você confirmar. Só o tipo de cada ação é guardado (num clique, o papel e o nome do elemento, quando seguro); texto digitado, endereços e imagens nunca.

## Previews de hosts SSH

**Open in Lynx**, num preview de porta de um host remoto, abre a página na aba Browser do worktree. Veja [Hosts SSH](../remote/ssh.md).

## Limitações conhecidas

- Atalhos do Lynx não valem com a página em foco; Tab fica preso na página.
- O `<select>` nativo não abre (o agente troca o valor por ferramenta).
- No macOS o motor ainda não está disponível.
