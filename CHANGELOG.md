# Changelog

## 0.16.0

### pt

Máquinas remotas que funcionam como este computador

#### Novidades

- Máquinas em Settings → Machines, em mapa ou lista, com o que está rodando, saúde, previews e terminal de cada uma.
- Conectar uma máquina é um clique num host do `~/.ssh/config`.
- Abrir pasta, clonar repositório ou criar projeto do mesmo jeito em qualquer máquina.
- Clonar um repositório neste computador pelo **Add project**.
- Bots de um host ganham canais, mensagens privadas entre máquinas, workers na tela, acesso a projetos deste computador e comandos em segundo plano.
- Conversas em projetos de um host delegam a workers que rodam no próprio host.

#### Melhorias

- A máquina de cada projeto, sessão, item do Inbox e bot aparece no mesmo selo.
- O worktree criado numa máquina fica selecionado quando pronto.
- Mensagens para um host fora de alcance ficam na fila até a conexão voltar.
- A tela Remote saiu: o que ela fazia está em Settings → Machines.

#### Correções

- Agentes instalados no host são encontrados pelo PATH do login.
- O terminal remoto volta a mostrar o que é digitado.
- Mensagens longas não passam mais da borda do balão na conversa.

### en

Remote machines that work like this computer

#### Added

- Machines in Settings → Machines, as a map or a list, with what runs on each one, its health, previews and terminal.
- Connecting a machine is one click on a host from `~/.ssh/config`.
- Open a folder, clone a repository or create a project the same way on any machine.
- Clone a repository on this computer from **Add project**.
- Bots on a host get channels, private messages across machines, workers on screen, access to projects of this computer and background commands.
- Conversations in projects on a host delegate to workers that run on that host.

#### Improved

- The machine of every project, session, Inbox item and bot shows in the same badge.
- A worktree created on a machine is selected when it is ready.
- Messages to a host out of reach wait in a queue until it is back.
- The Remote view is gone: what it did is in Settings → Machines.

#### Fixed

- Agents installed on the host are found through the login PATH.
- The remote terminal shows what you type again.
- Long messages no longer run past their bubble in a conversation.

## 0.15.0

### pt

Bots autônomos, em Claude, Codex ou OpenCode

#### Novidades

- A conversa dos bots passa a usar a mesma tela do chat: o que o bot faz aparece na conversa, com fila, workers e permissões.
- Bots também rodam no Codex e no OpenCode, cada um com os modelos do próprio motor.
- Bot interno do Lynx, para configurar o app, criar bots e desenhar avatares.
- Respostas com cartões visuais, mensagens privadas e avatares próprios, com estúdio de aparência.
- Bot num host SSH (com Claude), que continua trabalhando com o Lynx fechado, e mudança de um bot entre máquinas.
- Chaves por bot e importação de skills a partir de uma pasta.

#### Melhorias

- O bot com ChatGPT agora roda pelo Codex, que precisa estar instalado e logado. O login próprio do ChatGPT no Lynx saiu.

### en

Autonomous bots, on Claude, Codex or OpenCode

#### Added

- Bot conversations now use the chat screen: what the bot does shows in the conversation, with queue, workers and permissions.
- Bots also run on Codex and OpenCode, each with its own engine's models.
- A built-in Lynx bot to configure the app, create bots and design avatars.
- Visual reply cards, private messages and custom avatars, with an appearance studio.
- Bots on an SSH host (on Claude) that keep working with Lynx closed, and moving a bot between machines.
- Per-bot keys and skill import from a folder.

#### Improved

- A ChatGPT bot now runs on Codex, which must be installed and signed in. Lynx's own ChatGPT sign-in is gone.

## 0.14.0

### pt

Contexto da conversa

#### Novidades

- No topo da conversa, um anel mostra quanto do contexto está em uso. Clique para ver a porcentagem, o cache hit, a evolução e, no Claude Code, o que ocupa espaço.
- **Compact** resume a conversa e libera contexto quando você quiser.

### en

Conversation context

#### Added

- At the top of the conversation, a ring shows how much of the context is in use. Click it for the percentage, the cache hit, how it grew and, with Claude Code, what fills it.
- **Compact** summarises the conversation and frees context whenever you want.

## 0.13.2

### pt

Workers do chat voltam a iniciar

#### Correções

- Um worker aberto por uma conversa do chat não fica mais travado ao iniciar.

### en

Chat workers start again

#### Fixed

- A worker started by a chat conversation no longer hangs on start.

## 0.13.1

### pt

Conversas mais rápidas e janelas próprias

#### Melhorias

- Conversas longas abrem rápido e continuam fluidas: a tela mostra os turnos mais recentes e carrega os anteriores conforme você sobe.
- Cada janela separada tem um layout próprio para o que foi movido para ela.
- A sessão continua marcada como trabalhando enquanto um worker dela ou um comando em segundo plano do Claude Code ainda roda, e o comando aparece acima da caixa de mensagem.

#### Correções

- Um worker que ganha uma ação ou termina não move mais o que você está lendo.

### en

Faster conversations and windows of their own

#### Improved

- Long conversations open quickly and stay smooth: the latest turns are shown and earlier ones load as you scroll up.
- Each separate window has a layout of its own for what was moved into it.
- A session stays marked as working while one of its workers or a Claude Code background command is still running, and the command is listed above the message box.

#### Fixed

- A worker taking a step or finishing no longer moves what you are reading.

## 0.13.0

### pt

Arquivos alterados na conversa

#### Novidades

- Cada arquivo que o agente altera aparece na conversa na hora, com as linhas somadas e removidas. A seta mostra o diff e o nome abre o arquivo na área de trabalho.

### en

Changed files in the conversation

#### Added

- Each file the agent changes shows in the conversation as it happens, with the lines added and removed. The arrow shows the diff and the name opens the file in the work area.

## 0.12.0

### pt

Workers na conversa

#### Novidades

- Os workers de uma conversa aparecem dentro dela, ao vivo: o que cada um está fazendo, há quanto tempo, o resultado, e o botão de parar.
- Cada worker vive por uma tarefa: termina, entrega o relatório e encerra. O agente pode retomar um deles quando precisar. A opção **Close finished workers** saiu.
- Uma mensagem que começa com `/plan` só planeja, sem mudar nada.

#### Melhorias

- O seletor de modo saiu da caixa de mensagem: o modo vem do **Launch mode** das configurações.
- Passos seguidos do agente ficam num bloco só, minimizado, que mostra o que está rodando. A conversa ficou mais larga e animada.
- A interface toda ficou cerca de 8% maior.
- A área de trabalho abre e fecha com animação.

### en

Workers in the conversation

#### Added

- A conversation's workers show inside it, live: what each one is doing, for how long, the result, and a stop button.
- Each worker lives for one task: it finishes, delivers its report and ends. The agent can bring one back when it needs to. The **Close finished workers** setting is gone.
- A message that starts with `/plan` only plans, changing nothing.

#### Improved

- The mode picker left the message box: the mode comes from **Launch mode** in Settings.
- Consecutive agent steps stay in one minimised block that shows what is running. The conversation is wider and animated.
- The whole interface is about 8% larger.
- The work area opens and closes with an animation.

## 0.11.1

### pt

Área de trabalho organizada na faixa do topo

#### Melhorias

- Files, Changes, Pull request e Notes viraram botões fixos na faixa do topo, e só o que você abre (terminal, arquivo, Browser, Emulator) vira aba. Changes mostra o número de arquivos alterados.
- A área de trabalho não tem mais uma barra própria, e o botão **New session** saiu do topo: ele continua na barra lateral.
- Os projetos ficaram separados na barra lateral, com uma linha ligando cada um às suas sessões.

### en

The work area, organised in the top strip

#### Improved

- Files, Changes, Pull request and Notes are now fixed buttons in the top strip, and only what you open (terminal, file, Browser, Emulator) takes a tab. Changes shows how many files changed.
- The work area no longer has a bar of its own, and **New session** left the top strip: it stays in the sidebar.
- Projects are spaced apart in the sidebar, with a line joining each one to its sessions.

## 0.11.0

### pt

Converse com os agentes no centro do workspace

#### Novidades

- Chat com Claude Code, Codex e OpenCode, com conversas salvas, escolha de modelo e effort, modos Plan, Ask e Full, pedidos de permissão, fila de mensagens, menção de arquivos com `@` e anexo de imagens e arquivos.
- Área de trabalho em abas ao lado da conversa: terminais, arquivos, Changes, Pull request, Notes, Browser e Emulator. ``Ctrl+` `` (``Cmd+` `` no macOS), a tecla de crase, abre o terminal.
- Home com as sessões de cada projeto, Inbox, busca de sessões e bots fixados.

#### Melhorias

- Janela reorganizada em blocos, com uma faixa no topo e o seletor de workspace nela.
- O mapa do Team e o antigo painel da direita saíram. Por enquanto não há tela para montar a equipe: quem delega são o chat e os bots.
- **Atenção:** os agentes agora começam sem pedir permissão (modo YOLO) por padrão. Para voltar a confirmar cada ação, escolha o modo manual nas configurações de agentes.

### en

Talk to your agents at the center of the workspace

#### Added

- Chat with Claude Code, Codex and OpenCode, with saved conversations, model and effort selection, Plan, Ask and Full modes, permission requests, queued messages, `@` file mentions, and image and file attachments.
- A tabbed work area beside the conversation: terminals, files, Changes, Pull request, Notes, Browser and Emulator. ``Ctrl+` `` (``Cmd+` `` on macOS), the backquote key, opens the terminal.
- Home with each project's sessions, an Inbox, session search and pinned bots.

#### Improved

- The window is laid out in blocks, with a top strip that holds the workspace switcher.
- The Team map and the old right panel are gone. For now there is no screen to assemble a team: the chat and bots delegate.
- **Note:** agents now start without asking for permission (YOLO mode) by default. To confirm each action again, pick manual mode in the agent settings.

## 0.10.3

### pt

Listas grandes em Changes e movimentos mais fluidos no Team

#### Melhorias

- O painel Changes abre mais rápido quando há muitos arquivos alterados. Você pode navegar por toda a lista com o teclado, e as ações em lote continuam valendo para a seção inteira.
- No mapa do Team, o zoom e o deslocamento ficaram mais fluidos. Ao arrastar um cartão, ele acompanha o ponteiro mais de perto.

#### Correções

- Soltar um cartão rapidamente após mudar de linha ou passar por outro cartão agora preserva a última posição escolhida.

### en

Faster Changes lists and smoother movement on the Team map

#### Improved

- The Changes panel opens faster when many files have changed. You can still navigate the entire list with the keyboard, and bulk actions apply to the whole section.
- Zooming and panning on the Team map are smoother. Cards follow the pointer more closely as you drag them.

#### Fixed

- Releasing a card quickly after moving it to another row or past a sibling now preserves the last drop position.

## 0.10.2

### pt

Workspace próprio para bots

#### Novidades

- Ative **Own workspace** para um bot Claude criar e editar arquivos e executar comandos em chats diretos, sem vincular um projeto. A opção vem desativada.
- No Linux, o recurso requer `bubblewrap` e `socat`. Use apenas com bots confiáveis: comandos podem ler arquivos fora do workspace e acessar a internet.

### en

Dedicated workspaces for bots

#### Added

- Enable **Own workspace** for a Claude bot to create and edit files and run commands in direct chats without linking a project. It is off by default.
- On Linux, the feature requires `bubblewrap` and `socat`. Use it only with trusted bots: commands can read files outside the workspace and access the internet.

## 0.10.1

### pt

Agents e Android no canvas do Team

#### Novidades

- Adicione agents por cards ou abra o chat de um bot existente no Team. A role é opcional.
- Configure roles globais e por projeto em Settings → Agents & Team → Roles. Sessões compatíveis do Claude Code recebem contexto do Lynx; notas vinculadas ficam disponíveis para consulta pela CLI.
- Anexe um emulador Android ou dispositivo ADB ao canvas para ver e controlar a tela. Vincule a sessão a um agent para conceder controle pelas ferramentas do Lynx; remova o vínculo para revogar.

#### Correções

- Melhore a nitidez das superfícies do navegador ao ajustar o zoom do canvas.
- Padronize os seletores do Browser e simplifique os cards de limite de uso no rodapé.

### en

Agents and Android on the Team canvas

#### Added

- Pick agents from cards or open the chat of an existing bot in Team. Roles are optional.
- Manage global and project roles in Settings → Agents & Team → Roles. Supported Claude Code sessions receive Lynx context; linked notes can be discovered through the CLI.
- Attach an Android emulator or ADB device to the canvas to view and control its screen. Link the session to an agent to grant control through Lynx tools; remove the link to revoke it.

#### Fixed

- Improve browser surface sharpness when zooming the canvas.
- Use consistent Browser selectors and simplify footer usage cards.

## 0.10.0

### pt

Navegador no Lynx

#### Novidades

- Organize navegadores pessoais, de workspaces e de bots em uma área dedicada.
- Use abas e perfis persistentes, ou abra páginas no canvas do Team e em previews remotos.
- Compartilhe uma aba com o agente sem dar acesso às outras abas.

### en

Browser in Lynx

#### Added

- Organize personal, workspace and bot browsers in a dedicated area.
- Use persistent tabs and profiles, or open pages on the Team canvas and in remote previews.
- Share a tab with an agent without exposing the other tabs.

## 0.9.19

### pt

Seu trabalho em múltiplas janelas

#### Novidades

- Abra workspaces, projetos, worktrees, bots e terminais do Team em janelas separadas, sem reiniciar o terminal ao mover.
- Mova o conteúdo para uma janela que já está aberta ou traga-o de volta à principal.
- Ao reabrir o Lynx, as janelas lembram sua posição, tamanho e o conteúdo que estava em cada uma.

#### Correções

- Corrigida uma falha de compilação no Windows no código que verifica gatilhos de bots.

### en

Your work across multiple windows

#### Added

- Open workspaces, projects, worktrees, bots and Team terminals in separate windows without restarting a terminal when moving it.
- Move content to an already open window or bring it back to the main window.
- When Lynx restarts, windows remember their position, size and assigned content.

#### Fixed

- Fixed a Windows build failure in the code that scans bot triggers.

## 0.9.18

### pt

Guias do Lynx ao alcance, mesmo offline

#### Novidades

- Abra a central de ajuda pela barra lateral e pesquise os guias em português ou inglês, mesmo sem conexão.
- Consulte a documentação online e o histórico de versões no site do Lynx.

#### Melhorias

- O Lynx passa a usar o domínio lynx.zdearo.dev para as atualizações, os downloads do navegador e a integração com o GitHub.

### en

Lynx guides at your fingertips, even offline

#### Added

- Open the help center from the sidebar and search the guides in English or Portuguese, even when offline.
- Browse the online documentation and release history on the Lynx website.

#### Improved

- Lynx now uses lynx.zdearo.dev for updates, browser engine downloads and the GitHub integration.

## 0.9.17

### pt

Webhooks chegam direto ao Lynx

#### Novidades

- Os webhooks de gatilhos (GitHub e personalizados) agora são recebidos pelo receptor HTTP local do Lynx, sem relay externo
- Nova preferência opcional de origem HTTPS pública, usada para montar as URLs de webhook que você copia

#### Melhorias

- Se a fila de um gatilho estiver cheia, o remetente recebe 503 e pode tentar de novo, sem perder eventos pela metade
- Eventos duplicados ou ignorados do GitHub recebem resposta 200 sem gerar novo trabalho

#### Correções

- Conexões antigas via relay aparecem como antigas e ficam pausadas até você criar uma conexão local

### en

Webhooks now reach Lynx directly

#### Added

- Trigger webhooks (GitHub and custom) are now received by Lynx's local HTTP receiver, with no external relay
- New optional public HTTPS origin preference, used to build the webhook URLs you copy

#### Improved

- When a trigger's queue is full, the sender gets a 503 and can retry, so no event is half-processed
- Duplicate or ignored GitHub events get a 200 reply without creating new work

#### Fixed

- Old relay-based connections are marked as legacy and stay paused until you create a local one

## 0.9.16

### pt

Contas compartilhadas e Bots mais enxutos

#### Novidades

- Contas dos bots ficam em Connections e são reaproveitadas por perfil do Lynx, com acesso por repositório e comentários de revisão opcionais por bot
- Eventos do GitHub podem ser compartilhados entre bots sem compartilhar permissões

#### Melhorias

- Barra lateral de conversas mais simples: Channels e Bots recolhíveis, com busca e nova conversa na linha do bot selecionado
- Foco e atividade do bot desenhados no próprio item, com três pontos animados quando está trabalhando (respeita movimento reduzido)

#### Correções

- O Codex agora abre na worktree correta ao reiniciar o AppImage

### en

Shared accounts and a leaner Bots sidebar

#### Added

- Bot accounts live in Connections and are reused per Lynx profile, with per-repository access and optional review comments per bot
- GitHub event sources can be shared across bots without sharing permissions

#### Improved

- Simpler conversation sidebar: collapsible Channels and Bots, with search and new conversation on the selected bot's row
- Bot focus and activity are drawn in place, with three animated dots while working (respects reduced motion)

#### Fixed

- Codex now opens in the correct worktree after an AppImage relaunch

## 0.9.15

### pt

Bots em altura total e conexão GitHub validada

#### Melhorias

- A configuração manual do GitHub só é ocultada quando o Client ID embutido no build é válido

#### Correções

- A área de Bots volta a ocupar a altura inteira da janela

### en

Full-height Bots and validated GitHub connection

#### Improved

- Manual GitHub setup is only hidden when the Client ID embedded in the build is valid

#### Fixed

- The Bots area fills the full window height again

## 0.9.14

### pt

Um só controle de trabalho nos Bots

#### Melhorias

- Na barra do bot, o nome abre a Configuration e "Follow work" e o menu viram um único botão de alternância
- O seletor de abas do navegador preenche a altura da coluna flutuante

#### Correções

- Os terminais são redesenhados ao voltar da visão Remote
- O Client ID do GitHub App agora é incluído nos builds de release

### en

A single work toggle in Bots

#### Improved

- In the bot top bar, the name opens Configuration and Follow work and the overflow menu become one icon toggle
- The browser tab picker fills the height of its floating column

#### Fixed

- Terminals repaint when you return from the Remote view
- The GitHub App Client ID is now included in release builds

## 0.9.13

### pt

Bots com atividade e gatilhos, e Remote via lynx-server

#### Novidades

- Bots ganham atividade persistente, histórico e cartões de decisão no chat
- Catálogo nativo de conectores, webhooks assinados e gatilhos configuráveis com execução durável
- Um app GitHub oficial para revisões de bots, com acesso por repositório e comentários
- Hosts remotos executam operações de worktree, terminais, hooks de agentes e workers do Team pelo lynx-server, com redirecionamento de portas
- Notas do Team alteradas pela CLI agora atualizam o canvas

#### Melhorias

- Cartões do Team se movem com mais suavidade e o terminal redimensiona ao vivo
- A saída do terminal é escrita direto, sem esperar quadros
- Barra do navegador mais compacta, com painel de gravação em uma linha
- Permissões de execução, arquivos e ferramentas dos bots mais simples

#### Correções

- Pull requests de worker remoto usam a identidade Git do próprio host
- Ajustes de compatibilidade com Windows, incluindo resposta de diagnóstico do daemon de terminal

### en

Bots with activity and triggers, and Remote through lynx-server

#### Added

- Bots get persistent activity, history and decision cards in chat
- Native connector catalog, signed webhooks and configurable triggers with durable execution
- An official GitHub app for bot reviews, with per-repository access and comments
- Remote hosts run worktree operations, terminals, agent hooks and Team workers through lynx-server, with port forwarding
- Team notes changed through the CLI now update the canvas

#### Improved

- Team cards move more smoothly and terminals resize live
- Terminal output is written directly instead of waiting for frames
- More compact browser toolbar, with a one-row recording panel
- Simpler bot execution, files and tool-approval settings

#### Fixed

- Remote worker landing uses the host's own Git identity
- Windows compatibility fixes, including the terminal daemon diagnostic reply
