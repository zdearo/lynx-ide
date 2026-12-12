---
title: Permissões
description: Controle o que um bot pode ler, executar e aprovar sozinho - acesso a projetos, comandos, execução e MCP.
order: 3
icon: shield-check
---

# Permissões

Nada é concedido por padrão. O bot pede, você aprova no chat, e cada permissão é separada das outras: acesso a projeto, comandos, execução do Team e ferramentas MCP.

## Acesso a projetos

O bot só lê e coordena workers nos projetos registrados que você liberou para ele. A permissão cobre ler o contexto e coordenar o Team do projeto; quem altera código são os workers, nunca o bot diretamente.

- O bot pede com `bot_request` (`project`, `commands` ou mudança de configuração). O cartão no chat mostra o título, os itens e o motivo, com **Approve** ou **Refuse**. Um pedido pendente não é repetido e o bot não aprova nada sozinho.
- Aprovar um `project` prepara o Team da worktree principal e grava o acesso na configuração do bot. O canal não concede nada.
- Para ver ou retirar o acesso, abra a configuração do bot (engrenagem no topo): **Projects and teams it can access**, com **Remove** por projeto. Remover tira também os workers do Team daquele bot.
- O **Default project** é só contexto, não acesso (veja [Projetos](./projects.md)).

## Comandos

Em **Commands** (configuração do bot, ou aba Tools → Execution & approvals), liste padrões como `minha-cli *`: o programa primeiro e `*` para os argumentos.

- Um comando que não combina é recusado, e também um encadeado depois de um permitido (`;`, `&&`, `$(...)`).
- São recusados: padrão vazio, com mais de 200 caracteres, com quebra de linha ou parêntese, começando por `*`, e programas que executam qualquer coisa (`sh`, `bash`, `zsh`, `fish`, `dash`, `ksh`, `csh`, `tcsh`, `sudo`, `su`, `doas`, `env`, `eval`, `exec`, `xargs`, `nohup`, `command`). Limite de 50 padrões.
- Um padrão por linha em **Add commands**. O bot também pode pedir e você aprova no chat.

## Aprovação de ações

Em **Actions** na configuração do bot:

- **Ask before actions**: chamadas de ferramenta, comandos e mudanças no Team esperam sua aprovação.
- **Act autonomously**: o bot age sem perguntar, dentro do que já foi concedido. Isso não amplia o acesso a projetos.

## Execução do Team

Em **Tools → Execution & approvals → Execution**:

| Modo                              | Efeito                                                                                                    |
| --------------------------------- | --------------------------------------------------------------------------------------------------------- |
| **Existing permissions** (padrão) | Usa suas regras de Commands. Workers do Team não ficam isolados e podem executar fora da worktree         |
| **Worktree only**                 | Comandos locais da tarefa ficam na worktree atribuída, offline, sem seu diretório pessoal nem credenciais |

O Lynx indica se o isolamento está disponível (**Check again** reavalia) e nunca troca de modo sozinho. Workers interativos do Team em **Worktree only** precisam de uma **Host exception**:

- **One task**: vale para uma tarefa pendente. Inicie-a na worktree atribuída; o terminal não é restaurado após reiniciar.
- **Always for a host**: vale para tarefas futuras naquele host até revogar.

Uma exceção dá aos workers dos chats diretos do bot acesso a arquivos e credenciais da conta do sistema que os executa; confirme com atenção. **Revoke** bloqueia usos futuros, mas não encerra terminais em execução (pare-os à parte). Revogar um host remove também as exceções pendentes de uma tarefa.

## Aprovação de ferramentas MCP

Em **MCP approvals**, escolha por servidor quando perguntar: **Bot default**, **Every tool** ou **Selected tools** (até 64 nomes, como `create_issue`). Uma chamada que pede resposta aparece no chat com os argumentos exatos; aprovar vale uma vez para aquela chamada, e mudar os argumentos pergunta de novo. Uma alteração de configuração exige o próprio cartão.

## Gatilhos

Turnos de [gatilhos](./triggers.md) têm um escopo ainda mais estreito e não herdam comandos, navegador nem MCP; veja o guia para o que eles podem usar.

## Veja também

- [Projetos](./projects.md)
- [Conectores](./connectors.md)
