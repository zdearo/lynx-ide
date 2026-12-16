---
title: Equipe
description: Use o mapa da Equipe para coordenar vários agentes e bots num worktree, com tarefas, relatórios, perguntas e notas.
order: 2
icon: users
---

# Equipe

A Equipe é a visão de cada worktree que mostra quem trabalha nele e quem orquestra quem. Um agente coordenador divide o trabalho em tarefas e inicia um worker para cada uma; você acompanha tudo num mapa.

## Abrir a Equipe

Selecione um worktree e use o botão com o nome do branch na barra superior (dica **Switch to team**). **Switch to terminals** volta aos terminais. Sem worktree selecionado, aparece "Select a worktree".

Agentes iniciados nos terminais do worktree entram sozinhos na Equipe. Para adicionar alguém à mão, use **Add member**:

- **Agents** lista as CLIs instaladas no host do worktree, com um card por agente.
- **Bots** mostra os bots que você já tem. Selecionar um bot que já está no mapa abre o nó sem duplicar.
- Um agente novo recebe um nome padrão. O papel é opcional; no Claude, **Configure a role before starting** permite definir o perfil antes da primeira sessão.

Um membro sem orquestrador não tem tarefa: só conversa com quem está pareado com ele.

## Contexto e papéis de inicialização

Sessões novas do Claude Code gerenciadas pelo Lynx podem receber um resumo factual: projeto, worktree, branch atual, tipo de host, Equipe e nó se aplicável, e a skill do Lynx se detectada. O hook `SessionStart` já instalado pelo Lynx entrega isso sem enviar uma mensagem no chat nem trocar `CLAUDE.md` ou `AGENTS.md`. Isso não concede permissões. Reconectar a um terminal que já está rodando não injeta o contexto novamente. Codex, OpenCode e OMP ainda não recebem esse contexto nativo do Lynx.

Em **Agent settings → Startup role**, dê um nome à nova role, escreva as instruções e escolha o escopo. **Global** fica disponível em todos os projetos desta instalação do Lynx. **This project** vale para todas as worktrees daquele projeto na aba Projects, inclusive as worktrees SSH vinculadas. O nome deve ser único no mesmo escopo, mas mudar o nome não muda a atribuição aos nós. O Lynx guarda essas roles sem criar arquivos no repositório.

Em **Settings → Agents & Team → Roles**, você pode criar ou editar roles globais e escolher um projeto para gerenciar as roles dele, sem abrir um terminal. Essa tela não atribui roles a agentes.

Arquivos existentes em `.lynx/roles/<role-id>/ROLE.md` aparecem em **This worktree**. Eles continuam separados do catálogo e não são importados. Aprove as instruções exibidas antes do primeiro uso. Se as instruções de uma role atribuída mudarem, revise novamente antes de abrir uma sessão. Salvar não reinicia um terminal em execução nem muda as configurações do provedor.

## Ler o mapa

Cada cartão mostra papel, agente e modelo, status e há quanto tempo roda.

| Status           | Significado                 |
| ---------------- | --------------------------- |
| Working          | Trabalhando                 |
| Needs you        | Espera você                 |
| Done             | Concluído                   |
| Waiting          | Ocioso                      |
| Unknown          | Sem hooks                   |
| Closed           | Terminal fechado            |
| SSH disconnected | Worktree remoto sem conexão |
| Failed           | Falhou                      |

O painel do membro traz **Task**, **Done when** (critério de pronto), **Latest report** e o que ele espera (`Waiting for <papel>`). **Changed in this turn** lista os arquivos alterados no turno e abre cada um em Changes; em worktree compartilhado a lista são mudanças vistas no turno, não necessariamente do worker.

Ferramentas do mapa: busca de nós (agente, bot, shell ou nota), zoom, **Fit to screen**, **Focus terminal** e **Open terminal**. O botão de preview abre as portas de um worktree remoto (veja [Hosts SSH](../remote/ssh.md)).

No menu de cada membro:

- **Open terminal** (ou **Open chat**, num bot).
- **Orchestrator**: marca o membro como orquestrador. Fica desabilitado para bots (sempre orquestradores) e para quem já tem membros abaixo.
- **Dismiss**: remove o membro. Pare o worker antes se ele ainda roda.

Se o terminal de um agente foi fechado, **Start again** inicia um agente novo no mesmo worktree. Não existe conversa para reabrir.

## Ligar a orquestração

Em **Settings > Agents & Team > Team**:

- **Coordinate agents**: desligada por padrão. Desligada, toda chamada das ferramentas de orquestração é recusada.
- **Close finished workers**: fecha o terminal do worker depois que o coordenador recebe o relatório. O relatório fica; a saída do terminal não.

## Coordenar com um agente

Só um agente da Equipe do worktree marcado como **Orchestrator** pode usar as ferramentas. O agente as chama pela skill `lynx` (a CLI do Lynx), e você só precisa pedir em linguagem natural, por exemplo "divida isso em tarefas".

Fluxo típico:

1. O coordenador pergunta qual agente, modelo e esforço cada worker deve usar, e se o worker roda no worktree atual ou num novo.
2. Cria os membros com papel, tarefa, critério de pronto e dependências (um membro só inicia quando tudo o que ele espera está concluído).
3. Inicia os workers e encerra o turno. Os relatórios chegam depois, colados na sessão dele quando está parado.
4. Quando você pede, junta o trabalho de um worker com worktree próprio no worktree da equipe (merge; um conflito é desfeito e informado).

Ferramentas principais: `lynx_member_add`, `lynx_worker_start`, `lynx_ask`, `lynx_assign`, `lynx_check`, `lynx_worker_land`. Um worker só reporta (`lynx_report`), pergunta a colegas (`lynx_member_ask`) e usa notas; ele nunca orquestra. Não há limite de workers, tempo ou custo: quem decide é você.

### Abas do browser na Equipe

Um orquestrador pode compartilhar uma aba de worktree que a própria sessão criou com outro membro real da Equipe do mesmo worktree, usando `browser_tab_share` (`tabId`, `memberId`) e tomá-la de volta com `browser_tab_revoke` (`tabId`, `memberId`). A pessoa também compartilha e revoga pelo menu **Share tab** da aba, sem depender do agente. O membro com quem a aba foi compartilhada a lista, seleciona ou usa pelo `tabId`, mas não pode fechá-la, duplicá-la, fechá-la no browser, compartilhá-la ou revogar. Revogar, encerrar a sessão ou fechar a aba remove o acesso na hora; a aba continua sendo do dono original. Abas personal e de bot não entram nesse compartilhamento. Detalhes, argumentos e limites em [Browser](../workspace/browser.md).

Estado de cada worker no painel **Workers**: Waiting, Running, Needs you, Turn ended (no report), Done, Failed e Stopped.

## Perguntas entre membros

A lista **Questions** mostra quem perguntou a quem e o estado: Waiting for an answer, Needs you, Answered ou Ended without an answer. A resposta do colega chega ao orquestrador como relatório.

## Notas

Na aba **Notes** ficam as notas do worktree (decisões, lembretes, contexto), com editor visual ou Markdown. Dá para fixar uma nota no mapa (**Show on Team map**) e vinculá-la a um agente (**Agent context**): o nó encontra suas notas vinculadas com `lynx_note_read {}` e lê uma pelo nome quando precisar. Nem os títulos nem os conteúdos são enviados ao iniciar uma sessão ou atribuir uma tarefa. Desvincular revoga novas leituras pela ferramenta, mas não apaga o texto que o agente já leu.

## Veja também

- [Agentes](overview.md)
- [Configurações](../settings/overview.md)
