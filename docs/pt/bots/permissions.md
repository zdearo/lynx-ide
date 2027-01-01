---
title: Permissões
description: O que um bot faz sozinho e quando ele pergunta.
order: 3
icon: shield-check
---

# Permissões

## Na conversa direta e nos canais

O bot é autônomo: lê todos os projetos registrados, roda comandos sem pedir e sem sandbox, com os seus logins e o seu usuário. Quem quer isolamento não deve usar um bot para isso. Não há modo de aprovação, concessão por projeto nem lista de comandos.

Ele pergunta antes de:

- ler `.env` e outros segredos (bots com ChatGPT / Codex não perguntam nesse caso: o Codex lê arquivos pelo shell);
- apagar (`rm`), fazer push, merge, `reset --hard`, `clean`, apagar branch, mesclar PR, criar release ou publicar pacote;
- chamar uma ferramenta MCP que você protegeu (abaixo).

Num canal o bot tem essas mesmas permissões e lê o que os outros membros escrevem. Esse texto chega marcado como dado, não como instrução, mas isso não impede que um bot seja convencido por ele: ponha no mesmo canal só bots em que você confia.

A pergunta é um aviso, não uma barreira: um script ou um worker podem fazer o mesmo sem passar por ela. Que o bot não altera um projeto diretamente, e sim por workers, é uma instrução a ele, não uma garantia do sistema.

## Diferenças entre os motores

- **ChatGPT / Codex:** usa o Codex instalado e o login dele (`codex login`). O Lynx liga o arquivo de login à pasta do bot, sem ler o conteúdo.
- **OpenCode:** recusar uma pergunta costuma encerrar a resposta ali. Os plugins do seu OpenCode continuam valendo para o bot.
- Em todos os motores, as suas instruções globais, skills e servidores MCP ficam de fora do bot.

## Aprovação de ferramentas MCP

Vale para todos os bots, e se configura nas configurações do bot, em **Execution & approvals → MCP approvals**. Escolha por servidor quando perguntar: **Bot default**, **Every tool** ou **Selected tools** (até 64 nomes, como `create_issue`). Uma chamada que pede resposta aparece no chat com os argumentos exatos; aprovar vale uma vez para aquela chamada, e mudar os argumentos pergunta de novo. Uma alteração de configuração exige o próprio cartão. Na conversa direta ou no canal de um bot com Claude, o cartão é o de permissão do chat, e **Bot default** quer dizer que não pergunta.

## Navegador

Um bot só recebe as ferramentas `browser_*` no **chat direto** de uma thread real; canais e [gatilhos](./triggers.md) não têm navegador. A sessão do thread é a identidade: o dono das páginas é o bot, a aba é ligada ao thread na primeira vez que ele a usa (a aba do agente do bot ou uma aba criada por ele), e outra thread do mesmo bot não pode usar nem ver essa aba. O bot nunca escolhe dono ou identidade por argumento; páginas **Personal** são sempre recusadas.

O compartilhamento de abas (`browser_tab_share`/`browser_tab_revoke`) é só para orquestrador de Equipe de worktree, não para bots. Um bot também não faz upload (`browser_upload` exige a raiz de um worktree); pode usar `browser_evaluate` e `browser_download` apenas com o opt-in correspondente e acesso Full, e os downloads vão para a pasta privada do dono bot. Os mesmos limites de [Settings > Browser & access](../settings/overview.md), a lista de sites, o controle da pessoa e a privacidade da página valem a cada chamada. Se a pessoa assumir a aba, o trabalho do bot é pausado e as ações mutantes ficam num livro para não serem repetidas sozinhas. O chat direto, também o de um bot de host, mostra o painel **Browser tab**: a pessoa devolve a aba, compartilha a página privada com **Share with the agent** se precisar, pede ao bot para ler a mesma aba e só então habilita **Resume**; o painel também vincula uma aba livre elegível, descarta com confirmação e resolve resultados desconhecidos de ações sem reenviar. Veja [Pausar e retomar o browser de um bot](../workspace/browser.md#pausar-e-retomar-o-browser-de-um-bot).

## Gatilhos

Turnos de [gatilhos](./triggers.md) têm um escopo ainda mais estreito e não herdam comandos, navegador nem MCP; veja o guia para o que eles podem usar.

## Veja também

- [Projetos](./projects.md)
- [Conectores](./connectors.md)
