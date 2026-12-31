---
title: Permissões
description: O que um bot faz sozinho, quando pergunta, e o que se concede a bots com ChatGPT.
order: 3
icon: shield-check
---

# Permissões

## Bots com Claude, na conversa direta e nos canais

O bot é autônomo: lê todos os projetos registrados, roda comandos sem pedir e sem sandbox, com os seus logins e o seu usuário. Quem quer isolamento não deve usar um bot para isso. Não há modo de aprovação, concessão por projeto nem lista de comandos.

Ele pergunta antes de:

- ler `.env` e outros segredos;
- apagar (`rm`), fazer push, merge, `reset --hard`, `clean`, apagar branch, mesclar PR, criar release ou publicar pacote;
- chamar uma ferramenta MCP que você protegeu (abaixo).

Num canal o bot tem essas mesmas permissões e lê o que os outros membros escrevem. Esse texto chega marcado como dado, não como instrução, mas isso não impede que um bot seja convencido por ele: ponha no mesmo canal só bots em que você confia.

A pergunta é um aviso, não uma barreira: um script ou um worker podem fazer o mesmo sem passar por ela. Que o bot não altera um projeto diretamente, e sim por workers, é uma instrução a ele, não uma garantia do sistema.

## Bots com ChatGPT

Aqui nada é concedido por padrão, na conversa direta ou num canal. O bot pede, você aprova no chat, e cada permissão é separada das outras.

## Acesso a projetos

O bot só lê e coordena workers nos projetos registrados que você liberou para ele. A permissão cobre ler o contexto e coordenar o Team do projeto; quem altera código são os workers, nunca o bot diretamente.

- O bot pede com `bot_request` (`project`, `commands` ou mudança de configuração). O cartão no chat mostra o título, os itens e o motivo, com **Approve** ou **Refuse**. Um pedido pendente não é repetido e o bot não aprova nada sozinho.
- Aprovar um `project` prepara o Team da worktree principal e grava o acesso na configuração do bot. O canal não concede nada.
- Para ver ou retirar o acesso, abra a configuração do bot (engrenagem no topo): **Projects and teams it can access**, com **Remove** por projeto. Remover tira também os workers do Team daquele bot.
- O **Default project** é só contexto, não acesso (veja [Projetos](./projects.md)).

## Comandos

Em **Commands** (configurações do bot → **Execution & approvals**), liste padrões como `minha-cli *`: o programa primeiro e `*` para os argumentos.

- Um comando que não combina é recusado, e também um encadeado depois de um permitido (`;`, `&&`, `$(...)`).
- São recusados: padrão vazio, com mais de 200 caracteres, com quebra de linha ou parêntese, começando por `*`, e programas que executam qualquer coisa (`sh`, `bash`, `zsh`, `fish`, `dash`, `ksh`, `csh`, `tcsh`, `sudo`, `su`, `doas`, `env`, `eval`, `exec`, `xargs`, `nohup`, `command`). Limite de 50 padrões.
- Um padrão por linha em **Add commands**. O bot também pode pedir e você aprova no chat.

## Aprovação de ações

Em **Actions** na configuração do bot:

- **Ask before actions**: chamadas de ferramenta, comandos e mudanças no Team esperam sua aprovação.
- **Act autonomously**: o bot age sem perguntar, dentro do que já foi concedido. Isso não amplia o acesso a projetos.

## Execução do Team

Em **Execution & approvals → Execution**, nas configurações do bot:

| Modo                              | Efeito                                                                                                    |
| --------------------------------- | --------------------------------------------------------------------------------------------------------- |
| **Existing permissions** (padrão) | Usa suas regras de Commands. Workers do Team não ficam isolados e podem executar fora da worktree         |
| **Worktree only**                 | Comandos locais da tarefa ficam na worktree atribuída, offline, sem seu diretório pessoal nem credenciais |

O Lynx indica se o isolamento está disponível (**Check again** reavalia) e nunca troca de modo sozinho. Workers interativos do Team em **Worktree only** precisam de uma **Host exception**:

- **One task**: vale para uma tarefa pendente. Inicie-a na worktree atribuída; o terminal não é restaurado após reiniciar.
- **Always for a host**: vale para tarefas futuras naquele host até revogar.

Uma exceção dá aos workers dos chats diretos do bot acesso a arquivos e credenciais da conta do sistema que os executa; confirme com atenção. **Revoke** bloqueia usos futuros, mas não encerra terminais em execução (pare-os à parte). Revogar um host remove também as exceções pendentes de uma tarefa.

## Aprovação de ferramentas MCP

Vale para todos os bots, e se configura nas configurações do bot, em **Execution & approvals → MCP approvals**. Escolha por servidor quando perguntar: **Bot default**, **Every tool** ou **Selected tools** (até 64 nomes, como `create_issue`). Uma chamada que pede resposta aparece no chat com os argumentos exatos; aprovar vale uma vez para aquela chamada, e mudar os argumentos pergunta de novo. Uma alteração de configuração exige o próprio cartão. Na conversa direta ou no canal de um bot com Claude, o cartão é o de permissão do chat, e **Bot default** quer dizer que não pergunta.

## Navegador

Um bot só recebe as ferramentas `browser_*` no **chat direto** de uma thread real; canais e [gatilhos](./triggers.md) não têm navegador. A sessão do thread é a identidade: o dono das páginas é o bot, a aba é ligada ao thread na primeira vez que ele a usa (a aba do agente do bot ou uma aba criada por ele), e outra thread do mesmo bot não pode usar nem ver essa aba. O bot nunca escolhe dono ou identidade por argumento; páginas **Personal** são sempre recusadas.

O compartilhamento de abas (`browser_tab_share`/`browser_tab_revoke`) é só para orquestrador de Equipe de worktree, não para bots. Um bot também não faz upload (`browser_upload` exige a raiz de um worktree); pode usar `browser_evaluate` e `browser_download` apenas com o opt-in correspondente e acesso Full, e os downloads vão para a pasta privada do dono bot. Os mesmos limites de [Settings > Browser & access](../settings/overview.md), a lista de sites, o controle da pessoa e a privacidade da página valem a cada chamada. Se a pessoa assumir a aba, o trabalho do bot é pausado e as ações mutantes ficam num livro para não serem repetidas sozinhas. O chat direto mostra o painel **Browser tab**: a pessoa devolve a aba, compartilha a página privada com **Share with the agent** se precisar, pede ao bot para ler a mesma aba e só então habilita **Resume**; o painel também vincula uma aba livre elegível, descarta com confirmação e resolve resultados desconhecidos de ações sem reenviar. Veja [Pausar e retomar o browser de um bot](../workspace/browser.md#pausar-e-retomar-o-browser-de-um-bot).

## Gatilhos

Turnos de [gatilhos](./triggers.md) têm um escopo ainda mais estreito e não herdam comandos, navegador nem MCP; veja o guia para o que eles podem usar.

## Veja também

- [Projetos](./projects.md)
- [Conectores](./connectors.md)
