---
title: Equipe
description: Coordene workers num worktree a partir de uma conversa ou de um bot, com tarefas, relatórios, perguntas e notas.
order: 2
icon: users
---

# Equipe

A Equipe de um worktree é quem trabalha nele e quem orquestra quem. Um coordenador (uma conversa do [Chat](chat.md) ou um bot) divide o trabalho em tarefas e inicia um worker para cada uma. Um worker vive por uma tarefa: entregue o relatório, o processo dele é encerrado. Os workers de uma conversa do Chat ou de um bot aparecem dentro dela, também em projetos de um host SSH, onde o agente roda no host; os do OMP ou de um agente num terminal são terminais, com sessão na barra lateral. Os de um bot que mora num host SSH rodam lá e aparecem dentro da conversa dele.

## Contexto e papéis de inicialização

Sessões novas do Claude Code gerenciadas pelo Lynx podem receber um resumo factual: projeto, worktree, branch atual, tipo de host, Equipe e nó se aplicável, e a skill do Lynx se detectada. O hook `SessionStart` já instalado pelo Lynx entrega isso sem enviar uma mensagem no chat nem trocar `CLAUDE.md` ou `AGENTS.md`. Isso não concede permissões. Reconectar a um terminal que já está rodando não injeta o contexto novamente. Codex, OpenCode e OMP ainda não recebem esse contexto nativo do Lynx.

Em **Settings → Agents & Team → Roles**, você pode criar ou editar roles globais e escolher um projeto para gerenciar as roles dele.

## Ligar a orquestração

Em **Settings > Agents & Team > Team**:

- **Coordinate agents**: desligada por padrão. Desligada, toda chamada das ferramentas de orquestração é recusada.

## Coordenar com um agente

Só um orquestrador pode usar as ferramentas. Uma conversa do chat entra na Equipe como orquestrador na primeira vez que delega; um bot orquestra os membros que cria. O agente chama as ferramentas pela skill `lynx` (a CLI do Lynx), e você só precisa pedir em linguagem natural, por exemplo "divida isso em tarefas".

Fluxo típico:

1. O coordenador pergunta qual agente, modelo e esforço cada worker deve usar, e se o worker roda no worktree atual ou num novo. Um bot não pergunta: usa o último agente e modelo do projeto.
2. Cria os membros com papel, tarefa, critério de pronto e dependências (um membro só inicia quando tudo o que ele espera está concluído).
3. Inicia os workers e encerra o turno. Os relatórios chegam depois, colados na sessão dele quando está parado.
4. Quando você pede, junta o trabalho de um worker com worktree próprio no worktree da equipe (merge; um conflito é desfeito e informado).

Ferramentas principais: `lynx_member_add`, `lynx_worker_start`, `lynx_ask`, `lynx_assign`, `lynx_check`, `lynx_worker_land`. Um worker só reporta (`lynx_report`), pergunta a colegas (`lynx_member_ask`) e usa notas; ele nunca orquestra. Não há limite de workers, tempo ou custo: quem decide é você.

### Abas do browser na Equipe

Um orquestrador pode compartilhar uma aba de worktree que a própria sessão criou com outro membro real da Equipe do mesmo worktree, usando `browser_tab_share` (`tabId`, `memberId`) e tomá-la de volta com `browser_tab_revoke` (`tabId`, `memberId`). A pessoa também compartilha e revoga pelo menu **Share tab** da aba, sem depender do agente. O membro com quem a aba foi compartilhada a lista, seleciona ou usa pelo `tabId`, mas não pode fechá-la, duplicá-la, fechá-la no browser, compartilhá-la ou revogar. Revogar, encerrar a sessão ou fechar a aba remove o acesso na hora; a aba continua sendo do dono original. Abas personal e de bot não entram nesse compartilhamento. Detalhes, argumentos e limites em [Browser](../workspace/browser.md).

## Perguntas entre membros

Um worker pode perguntar a um colega; a resposta do colega chega ao orquestrador como relatório.

## Notas

Na aba **Notes** da área de trabalho ficam as notas do worktree (decisões, lembretes, contexto), com editor visual ou Markdown. Dá para vincular uma nota a um agente (**Agent context**): ele encontra suas notas vinculadas com `lynx_note_read {}` e lê uma pelo nome quando precisar. Nem os títulos nem os conteúdos são enviados ao iniciar uma sessão ou atribuir uma tarefa. Desvincular revoga novas leituras pela ferramenta, mas não apaga o texto que o agente já leu.

## Veja também

- [Agentes](overview.md)
- [Configurações](../settings/overview.md)
