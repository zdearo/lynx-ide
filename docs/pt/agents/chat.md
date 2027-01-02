---
title: Chat
description: Converse com o Claude Code, o Codex ou o OpenCode sobre um worktree, sem terminal, com workers, browser e emulador do Lynx.
order: 3
icon: bot
---

# Chat

A conversa com o agente é a tela principal de um worktree. Ao lado dela fica a área de trabalho, com terminais, arquivos e o resto em abas.

## Começar

Escolha o agente ao lado da caixa de mensagem: [OpenCode](https://opencode.ai), [Claude Code](https://code.claude.com) ou [Codex](https://developers.openai.com/codex). Ele precisa estar instalado e logado, e é iniciado na sua primeira mensagem, no worktree selecionado. A conversa fica com o mesmo agente até você começar uma nova.

## Sessões

A barra lateral mostra cada projeto com as suas **sessões**: conversas e terminais, com o branch ao lado quando rodam fora do worktree original. Várias podem trabalhar ao mesmo tempo.

- **New session**, no topo da Home, abre uma sessão no worktree atual. Embaixo da caixa você troca o projeto e o worktree, ou cria um novo, antes de enviar.
- **Search sessions** é o histórico de todos os workspaces: aberto sem digitar, lista as sessões por data (Today, Yesterday, This week, Older); o filtro de projeto e a aba **Archived** reduzem a lista. Digitando, procura por título, projeto ou branch, inclusive nas arquivadas.
- Na tela de sessão nova, abaixo da caixa, ficam as 4 sessões mais recentes do projeto escolhido, para continuar uma delas.
- A barra lateral mostra só as sessões ativas: as que rodam ou esperam você, as que você ainda não viu, a da tela e as que você abriu desde que o app iniciou. Ao reabrir o app, as abertas antes não voltam para a lista. Terminais abertos sempre aparecem. Um projeto sem nada ativo mostra só o nome.
- Clique no **+** do projeto para abrir uma sessão nova. Clicar no nome recolhe ou expande; o projeto da sessão na tela fica sempre aberto.
- No **⋯** do projeto ficam **Worktrees**, um submenu para criar, remover e abrir sessões em cada um.
- As conversas ficam salvas: depois de fechar o app, elas voltam e o agente continua de onde parou. O que ele fazia no momento do fechamento é interrompido.
- O **×** de uma conversa só a tira da barra lateral: nada é encerrado, arquivado ou apagado. Ele não aparece enquanto ela trabalha ou espera você.
- **Archive**, no **⋯** da linha ou no clique direito, encerra o agente e guarda a conversa: ela sai da barra lateral e do Inbox, e os workers dela não são apagados. Abra ou restaure pela **Search sessions**; uma mensagem nela, como o relatório de um worker, também a traz de volta.
- Para apagar uma conversa de vez, use **Delete…** no **⋯** da linha ou no clique direito, e confirme.
- Um worker iniciado por um bot sai da barra lateral quando termina; ele continua abrindo pelo cartão na conversa que o pediu.

No ícone de filtro da lista você agrupa as sessões por **projeto**, **status** ou **nada**, ordena em **Manual** (arraste, ou use Alt+↑/↓) ou **Recent**, e mostra **só as ativas**.

## Área de trabalho

À direita da conversa fica a área de trabalho, controlada pela faixa do topo. Primeiro vêm as views do worktree, sempre disponíveis: **Files**, **Changes** (com o número de arquivos alterados), **Pull request** (com o estado dos checks, depois de aberto uma vez) e **Notes**. Depois vêm as abas do que você abriu: terminais, arquivos, **Browser** e **Emulator**. O **+** abre um terminal, um agente, o browser ou o emulador, e o botão à direita mostra ou esconde a área. `Ctrl+Shift+E` (macOS: `⌘⇧E`) abre Files e `Ctrl+Crase` (macOS: `⌘+Crase`) alterna o terminal. Esconder a área não encerra nada.

A conversa começa com 600 px e nunca fica menor que 450 px; arraste a divisória (ou use ← e →) para mudar. Ao alargar a janela, quem cresce é a área de trabalho. Em janela estreita, a área cobre a conversa.

## Usar

- Ao lado do agente fica o seletor de **modelo** e **effort** (quanto ele pensa): o botão sempre mostra o que está em uso. A lista é a que a própria CLI informa, com busca: no OpenCode, escolha o provedor e depois o modelo; no Claude, o modelo e depois a versão. O effort fica embaixo dela. Uma conversa nova começa com a sua última escolha para aquele agente. Dá para trocar entre uma mensagem e outra; a conversa continua.
- À esquerda do botão de enviar aparece a velocidade da resposta (**tok/s**), estimada pelo texto que chega, sem contar as pausas de ferramentas e permissões.
- A caixa de mensagem cresce com o que você digita, até um limite; depois disso, rola.
- **Enter** envia e **Shift+Enter** quebra a linha.
- O que o agente pode fazer vem de **Launch mode** em Settings → Agents & Team → Agents: em YOLO ele não pede nada, em Manual pede antes de agir. Uma mensagem que começa com `/plan` só planeja: o agente lê e propõe, sem mudar nada. A mensagem seguinte, sem `/plan`, volta ao modo das configurações.
- Cada arquivo alterado aparece na conversa assim que o agente o muda, com as linhas somadas e removidas. Clique no nome para abrir o arquivo e na seta para ver o diff. Entram as edições do próprio agente, não as de workers nem de comandos.
- Quando o agente pede permissão, o pedido aparece na conversa, com o texto que entra e sai nas edições.
- Quando ele pergunta algo (Claude Code e Codex), marque as opções ou escreva a sua resposta e clique em **Answer**.
- Enquanto ele trabalha, o que você enviar fica numa fila, acima da caixa, e vai quando a resposta terminar.
- **@** procura um arquivo do worktree e põe o caminho na mensagem.
- O **+** anexa imagens e arquivos: a imagem vai para o agente, e um outro arquivo entra como caminho na mensagem. Também dá para colar uma imagem na caixa. São até 4 imagens por mensagem (PNG, JPEG, WebP ou GIF, até 5 MB cada).
- A resposta mostra as imagens que o agente abre ou que uma ferramenta devolve, e as que ele cita por um caminho do worktree. Clique para ampliar. Imagens da internet não são carregadas.
- Uma conversa que terminou ou precisa de você aparece marcada na barra lateral e no Inbox, e avisa pelo sistema com a janela em segundo plano.
- A sessão continua marcada como trabalhando enquanto um worker dela ou, no Claude Code, um comando em segundo plano ainda roda. Os comandos em segundo plano aparecem acima da caixa de mensagem, e o agente responde sozinho quando eles terminam.
- Cada resposta começa com uma linha **Worked for**, com o tempo e o número de passos. Pensamentos e ferramentas em sequência ficam num bloco de uma linha, entre as falas do agente, que mostra o passo do momento; clique nele para ver todos.
- No topo, à direita da conversa, o anel mostra os tokens no **contexto** dela. Clique para ver a porcentagem usada, o cache hit, o que ocupa espaço (só no Claude Code), como cresceu e **Compact**, que pede ao agente para resumir a conversa e liberar espaço (o mesmo que enviar `/compact`). Aparece depois que o agente informa quanto está usando.
- **New session** abre outra conversa; a anterior continua na lista.

## Workers, browser e emulador

O agente do chat usa as ferramentas do Lynx como um terminal usa. Quando ele delega, a conversa entra na Equipe do worktree como orquestrador, e o relatório de cada worker chega a ela como uma mensagem.

Os workers de Claude Code, Codex e OpenCode aparecem num bloco no meio da conversa, com os passos ao vivo, o tempo, os pedidos de permissão e um botão de parar; ao terminar, ficam numa linha de resultado que se expande. A última mensagem do worker é o relatório. Cada um morre ao terminar, e o coordenador só retoma um deles quando a nova tarefa precisa do que ele aprendeu.

## O que o Lynx muda

Só no processo do chat, o Lynx desliga os subagents nativos do agente e acrescenta uma instrução para delegar por workers do Lynx. Seus arquivos de configuração não são alterados.

## Limitações atuais

- Num projeto de um host SSH o agente roda no host, com o login de lá, e o turno continua se a conexão cair ou o app fechar. O agente delega para workers de Claude Code, Codex e OpenCode no próprio host, na mesma pasta ou numa worktree nova; o relatório chega à conversa mesmo com o app fechado; browser e emulador ainda não funcionam ali, e anexos são imagens ou arquivos de texto de até 500 KB.
- O OpenCode não faz perguntas de múltipla escolha no chat.
