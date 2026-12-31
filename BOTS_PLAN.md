# Bots e agents no Lynx: arquitetura proposta

Caminhos relativos à raiz do worktree `feat-improve-bots`. Abreviações: `core/` = `src-tauri/crates/lynx-core/src/`, `rs/` = `src-tauri/src/`.
Origem das afirmações: código lido nesta tarefa, salvo onde está escrito **a verificar**.

**Recomendação em uma linha:** o bot deixa de ter motor, fila, histórico e tela próprios. Ele vira um _perfil persistente_ que conversa pelo mesmo núcleo de sessão do chat e delega código a agents. É o desenho do Orca (`bot-chat-session.ts:1`, `bot-chat-delivery.ts:14-70`).

## 1. O que é cada um

- **Agent:** quem faz o trabalho de código. Uma sessão ligada a um worktree, com as ferramentas e a configuração do usuário, que vale pelo resultado daquela tarefa.
- **Bot:** com quem a pessoa conversa ao longo do tempo. Um assistente com identidade, memória, acessos e gatilhos próprios, que não pertence a worktree nenhum e **delega** código a agents.

Regra de fronteira: _se depende de um worktree, é do agent; se continua valendo em qualquer projeto amanhã, é do bot._

|                | Agent                                    | Bot                                                            |
| -------------- | ---------------------------------------- | -------------------------------------------------------------- |
| Pertence a     | worktree                                 | pessoa (`~/.lynx/bots/<id>/`)                                  |
| Instruções     | as do usuário + contexto do Lynx         | `INSTRUCTIONS.md` + base do Lynx, sem o `CLAUDE.md` do usuário |
| Memória        | nenhuma no Lynx                          | `MEMORY.md` + tópicos                                          |
| Permissão      | modo plan/ask/all                        | acessos concedidos, um a um                                    |
| Altera projeto | sim                                      | nunca; só por worker                                           |
| Vive           | até a pessoa fechar (worker: uma tarefa) | sempre                                                         |
| Acorda sozinho | só com relatório de worker               | relatório, gatilho, aprovação, comando que acabou              |

## 2. Camadas e módulos

### Hoje: duas pilhas para a mesma coisa

| Função    | Chat (fica)                                                                                         | Bot (sai)                                                                                             |
| --------- | --------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| Processo  | vivo, retoma por id: `rs/chat/chat_sessions.rs:243`                                                 | um por turno, com `--no-session-persistence` (`rs/bots/claude_cli.rs:1087`) e limite de 120 s (`:45`) |
| Contexto  | na sessão do agente                                                                                 | reenviado, cortado em 12 mil caracteres (`rs/bots/bot_conversation.rs:25`)                            |
| Eventos   | texto, pensamento, ferramenta, diff, permissão, pergunta: `core/chat/chat_session.rs` (`ChatEvent`) | só texto e resultado (`stream_value`, `rs/bots/claude_cli.rs`)                                        |
| Histórico | `chats`/`chat_messages`/`chat_parts` no `app.db`                                                    | um SQLite por thread, texto plano                                                                     |
| Tela      | `src/chat/ChatView.tsx`, `Steps`, `WorkersBlock`, `ChangedFiles`                                    | `src/bots/Conversation.tsx` (1116 linhas), `BotComposer`, `bot-chat-store.ts` (879)                   |
| Workers   | conversa própria, visível no chat: `rs/chat/worker_runs.rs`                                         | terminal invisível em YOLO (`rs/orchestration/service.rs:979`)                                        |
| **Fila**  | só na tela: `src/chat/chat-store.ts:159`, `:249`                                                    | **no backend e durável**: `rs/bots/bot_turn.rs`, `bot_chat.rs:977`                                    |

O chat ganha em tudo, menos na fila. Nela, a _ideia_ do bot (persistida, dona do backend, turno interrompido não se repete sozinho) sobe para o núcleo. O código novo segue o formato do chat.

### Alvo

```
Tela        ChatView (transcript + composer) ── recebe conversa + "lugar"
              ├─ lugar = worktree  → cabeçalho e área de trabalho de agent
              └─ lugar = bot       → cabeçalho e área de trabalho de bot
Núcleo      rs/chat/: sessões · fila · histórico · permissões · workers
              recebe um LaunchProfile, não sabe se é bot ou agent
Perfis      agent: worktree, modo, config do usuário    (hoje em chat_sessions.rs:183)
            bot:   pasta, instruções, acessos, sandbox  (hoje em claude_cli.rs:397-850, 1053)
Protocolos  core/chat/: Claude · Codex · ACP   (bot com ChatGPT: Codex)
Delegação   rs/orchestration + rs/team: igual para os dois coordenadores
```

**Compartilhado (`rs/chat/`)**

- `chat_sessions.rs`: `send` passa a receber um `LaunchProfile` (comando pronto, pasta, contexto, variáveis e _impressão digital_) em vez de montar tudo por `match agent`. Mudou a impressão digital, reinicia o processo com `--resume`. É a generalização do que já existe em `:264`.
- `chat_queue.rs` (novo): fila e relatórios no backend (etapa 1).
- `chat_history.rs` e `persistence/chat_tables.rs`: um só histórico, com leitura paginada.
- `worker_runs.rs`: workers de qualquer coordenador local.

**Só do bot (`rs/bots/`)**: perfil e pasta (`bot_folder`), memória (`bot_memory`, `bot_topics`, `bot_recall`, `bot_memory_capture`), acessos (`bot_access`, `command_permissions`), skills e MCP (`bot_skills`, `bot_mcp`, `mcp_policy`), conexões e gatilhos (`bot_connections`, `bot_catalog`, `bot_triggers`), ferramentas `bot_*` (`bot_tools`) e um arquivo novo, `bot_profile.rs`, que transforma tudo isso num `LaunchProfile`.

**Só do agent:** modo plan/ask/all, escolha de agente e modelo no composer, `@arquivo`, diff, PR.

**Dependência em um sentido só:** `bots → chat → core`. `chat/` não importa `bots/`. Hoje há uma violação a corrigir: o catálogo de modelos mora em `bots/` e o chat o importa (`rs/chat/chat_commands.rs:22`, `chat_models.rs:9-10`); ele vai para `chat/`. No frontend, `ChatView` importa `@/bots/BotMarkdown`; esse componente vai para `src/chat/`.

**Peça que evita muita mudança:** o id da conversa do bot em `chats` é o texto que já existe, `bot:<bot>:<thread>` (`rs/bots/conversation_key.rs`). Hub, Team, `bot_of_session` e a entrega de relatórios já usam esse texto e continuam funcionando.

### Cuidados de segurança que o perfil do bot precisa manter

1. **Processo vivo não pode manter acesso revogado.** `--tools`, `--allowedTools`, `--add-dir` e MCP são fixados na partida. Acessos, comandos, MCP, skills, modo de aprovação e workspace entram na impressão digital, e revogar encerra o processo na hora.
2. **Sem "Always allow" para bot.** O chat devolve `updatedPermissions` ao Claude (`core/chat/claude_session.rs:216`), o que criaria permissão fora do controle do Lynx. O perfil do bot oferece só permitir ou negar.
3. **A exclusão dos `CLAUDE.md` do usuário continua.** O sandbox sai (ver Autonomia).
4. **Sessão no hub.** Hoje ela só existe durante o turno (`rs/bots/bot_bridge.rs`, `open_session`). Com processo vivo, o _gate_ de MCP continua abrindo e fechando por turno.
5. **`ChatTools` não serve direto:** `open` marca o worktree como dono das páginas e `join_team` adota a sessão como agente (`rs/chat/chat_tools.rs:72`). O bot usa `BotBridge` e `ensure_bot_worktree_team`.
6. **Gatilhos continuam de turno único e restritos** (`trigger_headless.rs`, `bot_trigger_runtime.rs`). Evento externo nunca entra na sessão viva do bot; só o resultado aparece na conversa.

## 3. Como a pessoa interage com o bot

**Princípio: falar com um bot é falar com alguém, não abrir uma sessão.**

- **Uma conversa principal contínua por bot, com threads opcionais.** A sidebar mostra só o bot, e o clique abre sempre a principal, no ponto em que parou. As threads só aparecem dentro do bot (lista no cabeçalho ou na área à direita); "New thread" cria uma. Thread que precisa da pessoa marca o bot na sidebar e vai para o Inbox, sem trocar a conversa que o clique abre. As threads atuais continuam como threads, e a mais recente vira a principal.
- **Mesma tela do chat:** passos, perguntas, permissões, imagens, fila e workers iguais aos do agent. A diferença está no cabeçalho (avatar e nome) e no composer, que **não** mostra agente, modelo nem modo, pois isso é do perfil.
- **Lugar na janela:** a lista de bots e canais é a view **Bots** da barra; a Home mostra só os fixados, em quadrados (até 6), acima de Projects. Decidido em 31/12/2026, no lugar de listar tudo na Home.
- **À direita, a área de trabalho** no lugar do inspetor próprio (`BotInspectorDock`, gaveta e splitter): Work, Files, Connections, Browser. Instruções, memória e acessos ficam nas configurações do bot.
- **Pedidos aparecem na conversa e no Inbox** como o mesmo cartão: acesso, chamada de MCP, pergunta. Hoje o bot tem a chamada negada, espera a aprovação e é acordado para repetir (`rs/bots/mcp_gate.rs`, `mcp_commands.rs:282`). Com o protocolo do chat a chamada espera a resposta.
- **O bot fala pouco:** não narra preparação, não repete bloqueio e diz o que falta para desbloquear (política observada no OpenBot, `agents.md:1050-1116`). Gatilho sem novidade não gera mensagem nem aviso.

### Apresentação do bot

Mesma base do chat, outra apresentação. A pessoa sempre sabe **que** o bot está trabalhando, **em quê** e **como está indo**, sem linguagem técnica.

- **Estado sempre visível** no cabeçalho do bot, na sidebar e no fim da conversa: trabalhando, esperando você, esperando um worker, pronto ou falhou. Continua visível depois do turno enquanto houver worker ou comando rodando.
- **Atividade em frases** ("Lendo o PR #42 do projeto X"), geradas pelo Lynx a partir do evento da ferramenta, sem depender do modelo; textos em `ui-copy/`. Ferramenta desconhecida vira uma frase genérica. O detalhe técnico abre sob demanda.
- **Sem** pensamento, comando cru nem bloco de arquivos alterados. O worker é um cartão: tarefa, projeto, estado e resultado.
- **Permissão** em frase clara; o comando exato continua nos detalhes do cartão, porque é o que a pessoa aprova.
- **Peças dentro da frase** (projeto, worker, PR, arquivo, status, valor, botão): links especiais no Markdown, sem HTML livre. Um botão só envia uma resposta na conversa; não autoriza nada.
- **Blocos entre parágrafos:** os `lynx-ui` atuais (`src/bots/generated-ui/`), sem mudança.

### Como o bot delega

1. A pessoa pede. O bot escolhe o projeto entre os liberados ou pede acesso com `bot_request`. Agente e modelo: os últimos usados naquele projeto, sem perguntar; aparecem no bloco do worker e a pessoa pode pedir outro (muda `rs/bots/base_instructions.rs:23`).
2. Ele cria a tarefa (`lynx_member_add` + `lynx_worker_start`), avisa em uma linha e encerra o turno.
3. O worker é uma **sessão de agent comum**, no worktree do projeto. Ele aparece dentro da conversa do bot pelo `WorkersBlock` e pode ser aberto, acompanhado e parado.
4. Pergunta ou permissão do worker aparece no bloco e no Inbox. Hoje ela só aparece no bloco (`shortcut` em `chat-store.ts`).
5. O relatório entra na fila da conversa que pediu; o bot lê e responde à pessoa.

O bot nunca edita o projeto. A área própria (`workspace`) continua para trabalho sem projeto. Worker em SSH, com OMP ou com concessão de uma tarefa (`one_task`) continua em terminal, como hoje (`service.rs:990`).

### Autonomia e configuração (substitui o modo Ask/Autonomous e as concessões)

- O bot nasce autônomo, como no OpenCode: comandos livres, **sem sandbox** (decisão do dono; quem quer isolamento usa outra coisa), e pasta própria como diretório de trabalho. Sem tela de permissões.
- Pergunta antes de ler `.env`/segredos e antes do que não dá para desfazer ou sai em nome da pessoa (apagar, push, merge, publicar, enviar mensagem; abrir PR com o push de um branch novo não pergunta), com "sempre". A pergunta é um aviso, não uma barreira: vale nas ferramentas do Lynx e nas conexões; shell e worker em YOLO passam por fora.
- **Gatilho externo também tem autonomia** (decisão do dono; substitui o cuidado 6 da seção 2), com proteções no harness: conteúdo externo marcado como dado; o que exige pergunta (`.env`, irreversível, em nome da pessoa) espera no Inbox; worker pedido por essa execução herda as mesmas regras e não roda em YOLO; origem filtrada (fork continua recusado). Isso reduz o dano de uma injection, não a impede.
- A configuração do bot fica com nome, instruções, modelo, conexões e gatilhos.
- Gatilhos: só dispara sozinho o que vier de quem tem permissão de escrita no repositório (o resto espera no Inbox); mudança de código sempre em worktree e branch novos; fork continua recusado. Sem sandbox, um bot enganado alcança tudo o que o usuário alcança (risco aceito pelo dono).
- O bot enxerga **todos os projetos registrados**.
- "O bot nunca altera um projeto" passa a ser regra de instrução, sem garantia do sistema.
- O que mais neste plano cita sandbox ou acessos concedidos (seções 1, 2 e 3 e etapas 4 e 10) fica substituído por esta seção.

### Onde o bot mora

Cada bot mora em **uma máquina**: este computador ou um host SSH cadastrado.

- Na máquina dele ficam motor, conversas, fila, memória, gatilhos e workers. O app só se conecta e mostra, pelo SSH atual, sem porta nova. No host o núcleo roda como daemon destacado, como o `pty-daemon`, e continua com o computador desligado.
- Sem sincronização: o bot existe num lugar só; trocar de máquina é movê-lo (pasta e histórico).
- "Todos os projetos" são os daquela máquina. Claude, Codex e `gh` usam o login dela.
- Sem o app conectado não há browser, emulador nem aviso no desktop.
- **Restrição desde a etapa 1:** sessão, fila, histórico e perfil de bot nascem em `core/` (`lynx-core`), sem depender do Tauri nem da janela, para o `lynx-server` reaproveitar. Onde a seção 2 diz `rs/chat/`, o `rs/` fica só com a ligação ao app.

### Regras da delegação (decididas)

- **Onde o worker mexe:** o bot decide (worktree atual ou novo); quando a escolha não for clara, pergunta antes.
- **Perguntas do worker:** o bot responde o que souber pelo pedido e pela memória; decisão de produto ou irreversível vai para a pessoa.
- **Depois do relatório:** o bot confere e manda corrigir se não atendeu, até um limite de rodadas, e entrega o resumo.
- **Visibilidade:** na conversa do bot e na sidebar do projeto, marcado com o bot que pediu. A pessoa pode falar direto com o worker, e o relatório continua indo para o bot.
- **Sessões da pessoa:** o bot vê estado e resumo; só escreve nelas se ela pedir.
- **Entrega:** o bot abre PR, incluindo o push do branch novo, sem perguntar. Outros push, merge e juntar branch continuam perguntando.
- Para continuar um trabalho, o bot retoma a conversa anterior do worker.

## 4. O que sai, fica e migra

### Sai (ao fim das etapas)

- `BotChat` como motor e fila (`rs/bots/bot_chat.rs`, 3720 linhas com testes): sobram aprovação de acesso, captura de memória e acordar.
- O caminho de conversa de `claude_cli.rs`. Fica a execução de turno único para gatilhos, captura de memória e revisão de artefato.
- `bot_turn.rs`, `bot_conversation/store/`, `BotReplyDelta`, `BotTurnsChanged`.
- `confidential_ledger.rs` **só depois de tratar os dados antigos**: em produção `plan_of` devolve sempre `open()` (`bot_chat.rs:153`), então nenhum turno novo é privado; as marcas antigas precisam ser respeitadas na importação.
- No frontend: `Conversation.tsx`, `BotComposer.tsx`, `bot-chat-store.ts`, `use-streamed-text.ts`, `conversation-*.ts`, `BotInspector*`, `BotWorkerProgress`.
- O motor de ChatGPT do Lynx (`chatgpt_bot.rs`, `chatgpt_engine.rs`) e o login OAuth próprio, se o teste do Codex passar.
- Os canais antigos, só depois de refeitos no núcleo (etapa 6).

### Fica

- Tudo da lista "Só do bot" acima, a pasta `bots/<id>/` com `bot.json`, `INSTRUCTIONS.md` e `MEMORY.md`, os `lynx-ui` das respostas (`generated-ui/`), artefatos, `browser-effects.json` e a pausa de browser.
- Team e orquestração, sem mudança de esquema.

### Migra

| Dado                                       | Destino                                 | Como                                                                             |
| ------------------------------------------ | --------------------------------------- | -------------------------------------------------------------------------------- |
| `threads/<id>/conversation.sqlite3`        | `chats` com id `bot:<bot>:<id>`         | cópia idempotente ao abrir a conversa; **o original não é apagado nem alterado** |
| `ChatMessage.id` (texto)                   | coluna nova `key` em `chat_messages`    | artefatos, ramificação e `after_reply` apontam para ele                          |
| `request`, `image`, `stopped`              | novos tipos em `ChatPart`               | o cartão precisa continuar decidível                                             |
| `turns.json`                               | `chat_queue`                            | "na fila" segue na fila; "rodando" vira interrompido e espera a pessoa           |
| `thread.json` (título, criação)            | linha de `chats`                        | a mais recente vira a principal                                                  |
| `channels/<id>/`                           | `chats`, uma sessão por par canal e bot | cópia na etapa 6; o original fica intacto                                        |
| Mensagens com marca privada                | copiadas, mas fora do resumo inicial    | nunca voltam ao provedor                                                         |
| `bot.json`, memória, skills, MCP, gatilhos | sem mudança                             |                                                                                  |

A conversa importada não tem sessão no Claude. O primeiro turno leva o histórico recente (a função `prompt`, `bot_conversation.rs:174`, já faz isso) e os seguintes usam `--resume`.

Volume nesta máquina: 5 bots, 19 threads, 0 canais; 4 bots com Claude e 1 com ChatGPT. A migração é pequena, mas outras instalações podem ter mais.

## 5. Etapas

Cada etapa funciona sozinha e pode ser lançada. Tamanho: P, M ou G.

| #   | Entrega                                                                                                                                                                                                                                      | Tam. | Risco                                                                                                                                                |
| --- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0   | ✅ Feito. **Corrigir a fila travada do chat.** `chat-store.ts:249` só avança em `turnEnded`; avançar também em `failed`, e tratar o erro de envio de `deliver`. Teste da store.                                                              | P    | Baixo. Agente morto emite `failed` e depois `closed`: avançar uma vez só, e não descarregar a fila inteira num agente que falha sempre.              |
| 1   | ✅ Feito. **Fila e relatórios no backend.** Tabela `chat_queue`; o `relay` (`chat_commands.rs:53`) puxa o próximo fora da thread do protocolo; `hand_to_chat` (`host.rs:98`) grava na fila em vez de emitir para a janela. A tela só mostra. | M    | Médio. Envio duplo e trava com o slot da sessão. Gravar o relatório **antes** de `sent()`.                                                           |
| 2   | ✅ **Histórico sob demanda.** `list_chats` (`chat_tables.rs:175`) lê todas as conversas com imagens; e `contains` (`chat_history.rs:105`) chama isso só para achar um id. Separar lista, página e existência.                                | M    | Baixo. Pré-requisito da importação.                                                                                                                  |
| 3   | ✅ **`LaunchProfile` e fim de processo ocioso.** Agent sem mudança visível; sessão parada encerra o processo e volta por `--resume`. Se a retomada falhar, começar nova com o resumo recente.                                                | M    | Médio. Mexe no caminho principal do chat; cobrir com os testes ignorados reais.                                                                      |
| 4   | ✅ **Bot Claude no núcleo:** `bot_profile.rs`, importação das threads e memória, autonomia (sem sandbox nem concessões, todos os projetos, perguntas fixas) e configuração enxuta.                                                           | G    | **Alto.** Dados e perguntas com processo vivo. Testar CLI encadeada, `CLAUDE.md` excluído e isolamento entre bots.                                   |
| 5   | ✅ **Tela única com a apresentação do bot.** `ChatView` recebe a conversa e o lugar; entram estado e atividade em frases, peças dentro da frase, `lynx-ui`, artefatos e threads. Ligar para todos e retirar a chave.                         | G    | Médio. Perder função pequena do `Conversation.tsx`; fazer a lista antes.                                                                             |
| 6   | ✅ **Canais no núcleo novo.** Uma sessão por par canal e bot, criada quando o bot fala pela primeira vez e encerrada quando ociosa; cada turno leva o que os outros disseram desde a última vez. Roteamento igual (`@`, Jev, roteador).      | M/G  | Médio. Contexto entre sessões, ordem das respostas e revogação em várias sessões do mesmo bot.                                                       |
| 7   | ✅ Feito. **Workers do bot como sessões de agent.** `runs_chat_worker` (`host.rs:528`) já aceita quem está em `chats`. O modo do worker do bot passa a ser explícito, sem herdar por acaso o da conversa.                                    | P/M  | Médio. Trabalho em terminal aberto na atualização termina no caminho antigo.                                                                         |
| 8   | **Interação nova.** Conversa principal, bots na Home, área de trabalho do bot, pedidos no Inbox; aprovação de MCP que espera em vez de negar e repetir. Gatilhos autônomos com as regras de Autonomia.                                       | M    | Médio. Mudança de hábito.                                                                                                                            |
| 9   | **Bot em máquina remota** (ver seção própria): o host SSH roda o núcleo como daemon; o app conecta, reanexa e move bots entre máquinas. Gatilhos e rotinas rodam sem o app. Substitui o `--bot-host`.                                        | G    | **Alto.** Daemon sempre ligado, reconexão sem perder nem repetir eventos, credenciais no host, cópia do bot ao mover e webhook com endereço público. |
| 10  | **Bot com ChatGPT no Codex** (`codex app-server`), sem sandbox, como o bot Claude. Ferramentas `bot_*` como dynamic tools; mudou o conjunto, sessão nova com resumo. Passa a exigir o Codex instalado e logado.                              | M    | **Condicionado a teste** das dynamic tools (API experimental) no Codex real.                                                                         |
| 11  | **Remoção** do que ficou sem uso, com `AGENTS.md` e guias `docs/pt` e `docs/en`.                                                                                                                                                             | M    | Baixo. Só depois de uma versão estável com as etapas 5, 6, 9 e 10.                                                                                   |

As etapas 0 a 3 melhoram o chat mesmo que o restante mude. O ponto sem volta fácil é a etapa 4: a mudança de esquema do `app.db` impede abrir a versão anterior do app (comportamento já existente do banco).

**A verificar no início da etapa 4, com a CLI real:**

- `--resume` combinado com `--system-prompt-file`, `--tools`, `--settings` e sandbox;
- compactação automática numa conversa que nunca termina;
- por quanto tempo o Claude guarda a sessão em disco;
- memória alterada durante a sessão: a proposta é mandá-la na mensagem só quando mudar, em vez de reiniciar o processo.

**Verificado (Claude Code 2.1.358):** `--resume` aplica o `--tools` novo, mas mantém o prompt de sistema da criação (`--system-prompt` e `--append-system-prompt` novos são ignorados). Por isso, mudança de instruções ou do texto base abre uma sessão nova com o resumo, sem `--resume`; a memória vai na mensagem quando muda. A sessão fica em disco por `cleanupPeriodDays` (30 por padrão); depois disso vale a retomada com resumo da etapa 3.

**Feito depois, ainda na etapa 4 (atrás de `LYNX_BOT_CORE`):** relatórios, comando que terminou e aprovação entram na fila do núcleo; workers pedidos pelo bot rodam na conversa (testado com o host em memória); memória nova vai na mensagem sem abrir sessão; apagar thread ou bot apaga a conversa do núcleo e a sessão do Claude em disco.

**Ficou da etapa 4 para a 5:** artefatos e imagens pela conversa nova, cartões das ferramentas `bot_*` (hoje gravados na thread antiga, não em `chats`), captura de memória depois dos turnos do núcleo, tela de configurações enxuta (sem modo Ask nem concessões) e apagar as sessões antigas do Claude que uma conversa deixou ao recomeçar (hoje somem pelo `cleanupPeriodDays`).

**Etapa 5, primeira parte (atrás de `LYNX_BOT_CORE`):** a conversa direta de um bot Claude usa o `ChatView`, com threads (título, ordem, "respondendo" e prévia vindos de `chats`), fila, workers, aviso e Inbox. **Falta, além da apresentação rica e de ligar para todos:** artefatos e revisão, ramificar, editar e reenviar, copiar mensagem, `lynx-ui` e `lynx-progress` (aparecem como código), cartões das ferramentas `bot_*` (acesso, configuração, review do GitHub), imagens que o bot entrega (`bot_attach_image`), busca e âncoras na conversa, "Stop and send", e a aba Activity do inspetor, que ainda lê a thread antiga.

**Etapa 5, segunda parte (atrás de `LYNX_BOT_CORE`):** feita a apresentação do bot: estado, atividade em frases, permissão em frase, cartão de worker, peças `lynx:`, `lynx-ui`/`lynx-progress` (com o guia no texto base), copiar, imagem do `bot_attach_image`, cartões das ferramentas `bot_*`, tentar de novo, "Stop and send", rascunho por thread e a aba Activity. **Falta:** ligar para todos e retirar a chave, artefatos (salvar resposta como relatório), ramificar, editar e reenviar, busca e âncoras, captura de memória depois dos turnos do núcleo e a tela de configurações enxuta.

**Etapa 5, terceira parte (feita, para todos):** `LYNX_BOT_CORE` e `?botcore` saíram. Na importação, a fila antiga segue na fila, o que rodava vira interrompido e o que era privado não volta ao provedor. Pedido pendente em thread não aberta marca o bot. Recall e captura de memória funcionam na conversa nova. As regras de aprovação de MCP viram o cartão de permissão do chat. Configurações enxutas para bot Claude (comandos, aprovação e execução só se ele está num canal; "Own workspace" saiu). Guias em `docs/pt` e `docs/en`.

**Fora, por decisão nesta parte:** editar e reenviar, ramificar, busca e âncoras na conversa. **Artefatos:** salvar resposta como artefato nunca existiu no app (os comandos de `bot_artifact_commands.rs` não são compilados nem registrados, e `ArtifactReview` não é usado), então nada se perdeu; fazer a tela é função nova.

**Sessão gravada pelo Claude:** hoje os bots não deixam sessão em disco fora do Lynx. Para retomar, deixarão, na pasta de projetos do Claude. Apagar o bot ou o tópico deve apagar também esse arquivo.

**Etapa 7 (feita):** o worker de um bot é uma sessão de agent em `bypassPermissions`, no bloco da conversa, na sidebar do projeto (com o nome do bot) e no Inbox quando pergunta; a pessoa abre, fala e para, e o relatório volta ao bot. Agente e modelo são os últimos do projeto, sem perguntar; o bot confere o relatório com até duas rodadas de correção. Trabalho em terminal aberto antes termina pelo caminho antigo. **Fora:** janelas separadas não listam os workers; acompanhamento de worker de canal não volta ao canal. **Não verificado:** com a CLI real.

**Etapa 8, parte A (feita):** conversa principal por bot; threads dentro do bot; bots e canais na Home (a view Bots saiu; voltou em 31/12/2026, e a Home ficou só com os fixados); área de trabalho no lugar do inspetor (Work, Files, Connections, Browser); perguntas, permissões e cartões no Inbox. **Fica:** aprovação de MCP que espera (motor antigo).

**Etapa 8, parte B (feita):** gatilho do GitHub só dispara sozinho com remetente que escreve no repositório (`gh api .../permission`); o resto e todo fork ou webhook genérico espera no Inbox (Run/Dismiss). `NO_UPDATE` apaga a conversa da execução. Mudança de código: `bot_trigger_change_code`, uma por execução, cria worktree e branch novos e uma conversa `triggered-` do Claude em modo restrito (sem configurações, hooks, MCP ou skills; `ask` para Bash, web e segredos), conferida com a CLI real. O turno do gatilho em si continua com as ferramentas restritas de antes: shell livre nele não teria como garantir que o irreversível pergunte. **Fora:** o resultado do worker não volta ao bot; serviço headless sem mudança; publicar revisão segue pela autorização prévia de antes. **Fica da parte A:** aprovação de MCP que espera (motor antigo).

**Etapa 6 (feita):** a conversa do canal é o chat `channel:<id>` (`bots/channel_turns.rs`); cada membro Claude tem a sessão `bot:<bot>:ch-<canal>`, sem memória, e membro com ChatGPT responde pelo motor antigo na mesma conversa. **Fora:** imagens (o canal não as aceitava); cartões das ferramentas `bot_*` pedidos num canal continuam na thread do bot; turno que um membro começa sozinho enquanto outro escreve não aparece; `history_page`/`activity` do canal saem na etapa 11. **Não verificado:** um turno de canal com a CLI real.

**Etapa 10 (não feita; teste do Codex 0.180.0 em 31/12/2026):** dynamic tools funcionam no `app-server` real (`thread/start.dynamicTools`, chamada por `item/tool/call`, continuam na retomada), e `developerInstructions` novo na retomada é ignorado (mudou o prompt, thread nova com resumo). Testado com provedor de modelo falso local: a conta do Codex desta máquina responde `402 deactivated_workspace`, então **nenhum turno real rodou**. Isolamento: `~/.codex/AGENTS.md` e os MCPs do usuário só saem com um `CODEX_HOME` próprio do bot, que perde o login. **A decidir:** ligar o `auth.json` do usuário por link nesse `CODEX_HOME` ou pedir um login separado. Ainda falta: desligar `~/.agents/skills` (vai mesmo com `CODEX_HOME` próprio) e os subagents nativos, que continuam oferecidos com `features.multi_agent=false` (vale também para o chat com Codex de hoje).

## Etapa 9: desenho

**Etapa 9b (feita, só conversa):** `lynx-server --bot-daemon` roda o chat do núcleo no host; criar, conversar (streaming, permissões, perguntas, Stop, histórico, imagens), turno que continua sem o app e reanexação por `(época, seq)` sem perder nem repetir. O app guarda os bots de cada host em `remote-bots.json` e mostra a mesma tela. Padrões adotados: o daemon sobe na primeira conexão e sai ocioso (gatilhos ainda não existem no host), permissão espera sem expirar, sem aviso com o app fechado, só Claude. Testado com `claude` falso por stdio e por OpenSSH (fixture).

**Etapa 9b2, parte feita:** threads extras, captura de memória no host, edição de nome, descrição, instruções, modelo, equipe e memória, prévia e "precisa de você" na lista sem abrir a conversa, e bots criados por outro computador (ao conectar o host). Testado com `claude` falso por stdio; o caso SSH da 9b repassado com o binário musl.

**Etapa 9b3 (feita):** Team e orquestração desceram para o `lynx-core` (movidos, não reescritos; o app entra pelo `WorkerHost`), e o daemon do host o implementa: o bot delega a workers Claude na máquina dele, em worktree novo ou no checkout, com as ferramentas `lynx_*`, `bot_list_workspaces` e a memória. Testado com `claude` falso por stdio (delegar, worker, relatório de volta) e o caso SSH das etapas anteriores repassado com o binário musl novo; a delegação em si não rodou por SSH nem com a CLI real. O gatilho do host continua só relatório: a conversa restrita que muda código (`triggered-`) ainda é do app.

**Falta no host:** tela dos workers (ver e parar), workers Codex/OpenCode, `bot_start_command`, `bot_request`, `bot_attach_image`, skills e MCP (e aprovações por regra), canais, Work/Files/Connections/Browser e janela separada; mudança de código por gatilho.

Ideia: o app e o host rodam o **mesmo núcleo** (`lynx-core`). Cada máquina é dona dos próprios bots; o app só mostra e repassa. Nada é sincronizado entre máquinas.

### 9a. Núcleo sem Tauri

`lynx-core` recebe sessões do chat, fila, histórico, banco (mesmo arquivo e esquema, atrás da feature `storage`), perfil, pasta e memória do bot. O app fica com comandos, eventos, Team, navegador e emulador, ligados por traits (`SessionTools`; depois um para a entrega de eventos). Sem mudança de comportamento.

- ✅ Banco, migrações, `chats`/fila, `ChatSessions`, `ChatHistory`, `ChatQueue`, chaves de conversa e regras da conversa restrita (`triggered-`).
- ✅ Pasta do bot, política de execução, memória, tópicos, recall, captura (`lynx-core/src/bots/`), `bot_profile` com `base_instructions`, `bot_mcp`, `mcp_policy` e as peças de `claude_cli` (`claude_launch`), catálogo de modelos do Claude, laço da fila (`chat/chat_dispatch.rs`) e workers do chat com a entrega de relatórios (`chat/worker_runs.rs`). O app entra por `BotTools` (hub e skill) e `ChatHost` (tela, canais, Team).
- Fica no app até o 9b precisar: o que chama a captura (`BotChat::after_turn`), canais, conversas, `bot_skills`, `command_permissions`, o catálogo do ChatGPT, e Team/orquestração.

### 9b. Daemon de bots no host

`lynx-server --bot-daemon <pasta>`, destacado como o `pty-daemon`: socket `0600` com token, um por usuário, com o próprio `app.db` e `LYNX_HOME` em `~/.lynx-server/bots`. `lynx-server` (SSH) só faz proxy, pelo canal multiplexado, sem porta nova. Sobe o `VERSION` do protocolo.

- Pedidos: listar/criar/configurar bot e thread; `chat_send`, `answer`, `reply`, `cancel`, `history` (paginado, como hoje), fila; assinar eventos.
- Todo pedido que muda algo leva um UUID do app; o journal que o `lynx-server` já tem passa ao daemon, e repetir devolve o mesmo resultado (mensagem não duplica).
- Entrega: o app escolhe o destino pela máquina do bot (`local` ou host). A tela é a mesma.
- Sem app conectado: sem navegador, emulador nem notificação; a ferramenta responde "indisponível" em vez de esperar. Permissões e perguntas ficam pendentes e entram no Inbox ao reconectar.
- Workers: nesta parte só em projetos registrados no host, pelo mesmo código de orquestração. Team e worktrees precisam então descer para o core: é o maior pedaço de 9b e pode virar 9b2 (primeiro, bot só conversa).

### 9b: reconexão sem perder nem repetir

- O histórico no `app.db` do host é a verdade. Cada evento do daemon leva `(época, seq)`; a época muda quando o daemon reinicia.
- O app guarda o último `(época, seq)` por conversa e assina `after`. O daemon mantém um anel limitado por conversa.
- Se a época mudou ou o intervalo saiu do anel, o daemon manda `reset`: o app descarta a conversa em memória e relê página, fila e pedidos pendentes, e segue do `seq` que vier nessa resposta.
- O texto em streaming ainda não gravado vai junto no `reset` (hoje só o `flush` de bloco o grava).
- Consumidor lento usa os créditos por canal do protocolo 5.
- Daemon que cai no meio de um turno: ao voltar, o turno vira "interrompido" e espera a pessoa (regra que a fila já segue).

### 9c. Mover um bot

**Feita** (só bots Claude; `lynx-core/src/bots/bot_move.rs`). Testada no core com falha em cada passo e por OpenSSH (fixture) entre dois hosts. Não viajam conversas de workers e gatilhos; canais e gatilhos ligados impedem a mudança; só o computador que começou retoma ou cancela.

Só parado (sem turno, comando, worker nem fila) e com confirmação. Origem exporta pasta do bot e conversas num pacote com hash; destino importa com o importador idempotente (`ImportedChat`), confere contagens e confirma; só então a origem marca o bot como movido e o esconde. A cópia antiga fica arquivada, não é apagada. A sessão do agente (`--resume`) não viaja: o primeiro turno leva o resumo, como na etapa 3. Segredos de MCP e conexões **não** viajam: o destino pede de novo. Caminhos de projeto não se traduzem; a memória que os cita continua texto.

### 9d. Gatilhos, rotinas e webhooks no host

**Feita em parte.** Gatilhos e webhooks (loopback) rodam no daemon, que fica de pé enquanto houver gatilho ligado; execuções são só relatório, sem ferramentas. **Falta:** ler o PR, checks, publicar, mudança de código e conectores no host; skills; o daemon voltar sozinho após reboot; e a migração que aposenta o `--bot-host`, que **continua** porque a cobertura ainda não é equivalente. Rotinas não existem.

O daemon roda o que `bot_trigger_runtime`/`bot_triggers` rodam hoje, com as mesmas regras (origem filtrada, `triggered-`, Inbox). Substitui o `--bot-host` (`trigger_headless.rs`), que sai depois de uma migração dos gatilhos inscritos. Webhook continua só em loopback no host; o endereço público é do dono (proxy/túnel dele), como hoje.

### Credenciais

`claude`, `codex` e `gh` usam o login feito no host, por quem administra o host. O app nunca copia `auth.json`, login do Claude ou token do `gh`. Chaves que o Lynx guarda (webhook, Jev, ChatGPT) são digitadas de novo no host e ficam `0600`.

### Riscos

- Daemon sempre ligado com bot autônomo e sem sandbox: no host o dano possível é o do usuário SSH inteiro, sem ninguém olhando.
- Versão: daemon antigo vivo depois de atualizar o app. Handshake de versão; daemon incompatível só é trocado quando ocioso.
- `rusqlite` embutido exige compilador C para musl (`x86_64` e `aarch64`): o `build-lynx-server.sh` e o CI mudam quando o servidor ligar `storage`.
- Duas cópias do mesmo bot depois de um mover interrompido: a origem só libera com a confirmação do destino, e um bot "movendo" não responde.
- Gatilho duplicado entre `--bot-host` antigo e o daemon novo.

### Decisões do dono

1. Daemon sobe sozinho no boot do host (systemd user + linger) ou só na primeira conexão, e morre no reboot?
2. O daemon fica sempre ligado, ou sai quando não há bot com gatilho nem turno?
3. Bot no host já nasce com workers (9b inteiro) ou primeiro só conversa e comandos (9b1)?
4. Permissão pendente sem app: espera para sempre ou expira?
5. Mover copia os segredos de MCP (mais cômodo) ou pede de novo (proposto)?
6. Aviso quando o app está fechado (push/e-mail) fica fora?

## 6. Decisões do dono

Fechadas:

1. **Canais:** refeitos no núcleo novo (etapa 6).
2. **Bot com ChatGPT:** roda no Codex, como no OpenBot, sem sandbox (etapa 10, condicionado ao teste).
3. **Conversas:** uma principal por bot; threads opcionais, visíveis só dentro dele.
4. **Delegação:** o bot usa o último agente e modelo do projeto, sem perguntar.
5. **Autonomia:** sem sandbox nem concessões, todos os projetos; pergunta só em `.env` e no irreversível ou em nome da pessoa.
6. **Onde mora:** cada bot numa máquina, local ou host SSH (etapa 9).

Em aberto: o dono tem outras decisões a discutir antes de implementar.

## Referências e licença

- **OpenBot** é PolyForm Noncommercial: nada de código, textos de prompt ou esquema copiados. Aqui entram só ideias: conversa durável, fila no backend, contexto volátil na mensagem e política de silêncio.
- **Orca** é MIT: copiar seria permitido com o aviso de copyright, mas é TypeScript/Electron. Usamos o desenho.
- **Não adotado:** acesso total por padrão, 18 provedores, fluxos em canvas, conectores de mensageria e federação entre hosts.
- **OpenMausBot** não foi consultado, por não ter sido necessário. O conceito de pesquisa externa continua sem estudo.

## O que ficou de fora

Estado ao fim da etapa 11 (31/12/2026). Nada daqui está feito.

- **Etapa 4:** o bot não passa pela política de execução separada; o Lynx não apaga as sessões antigas do Claude que uma conversa deixou ao recomeçar (somem por `cleanupPeriodDays`).
- **Etapa 5:** editar e reenviar, ramificar, busca e âncoras na conversa; salvar resposta como artefato (nunca existiu no app).
- **Etapa 6:** imagens em canal; cartões `bot_*` pedidos num canal ficam na thread do bot; o turno que um membro começa sozinho enquanto outro escreve não aparece; um turno de canal com a CLI real não foi verificado.
- **Etapa 7:** janelas separadas não listam os workers; o acompanhamento de um worker de canal não volta ao canal; não verificado com a CLI real.
- **Etapa 8:** aprovação de MCP que espera (motor antigo); o resultado do worker de um gatilho não volta ao bot; o serviço headless não mudou.
- **Etapa 9:** no host, tela dos workers (o Stop e o apagar os param, mas não há como ver nem parar um só), workers Codex/OpenCode, `bot_start_command`, `bot_request`, `bot_attach_image`, skills, MCP e aprovações, canais, Work/Files/Connections/Browser, janela separada e aviso com o app fechado; gatilho do host só relata, o `--bot-host` continua e o daemon não volta sozinho depois de um reboot; mover leva só bot Claude, sem workers nem gatilhos; a delegação no host não rodou por SSH nem com a CLI real.
- **Etapa 10:** não feita (ver acima). O motor de ChatGPT e o login dele ficam.
- **Etapa 11:** só saiu o que estava comprovadamente sem chamador (o "Own workspace" e os dois comandos IPC dele). Fica para depois de uma versão estável: o motor antigo (`BotChat`, caminho de conversa do `claude_cli.rs`, `bot_turn.rs`, o armazenamento por thread, `Conversation.tsx`, `BotComposer.tsx`, `bot-chat-store.ts`), hoje usado por ChatGPT, gatilhos, canais (atividade e histórico antigo) e dados antigos; o `confidential_ledger.rs`. Já estavam sem uso antes das etapas e não foram mexidos: `BotWorkerProgress.tsx`, `use-worker-progress.ts`, `BranchMessageDialog.tsx`, `ArtifactReview.tsx`, `BotBrowserPausePanel.tsx`, `PalettePreview.tsx`, `PresetIcon.tsx`, `team-browser.ts` e módulos Rust com `allow(dead_code)`.
- **e2e:** as sessões antigas de bots que testavam o motor do ChatGPT na tela (paginação de histórico longo, cartão de acesso, comandos, skills e MCP nas configurações) foram removidas e não reescritas; as que não são de bots e ainda dirigem a interface antiga continuam falhando.
