---
title: Browser
description: Use a galeria Browsers do Lynx, o canvas do Team, perfis e histórico, e deixe agentes navegarem com ferramentas, permissões, compartilhamento e limites explícitos.
order: 4
icon: globe
---

# Browser

O Lynx traz um browser embutido (Chromium) para você abrir páginas ao lado do código e para os agentes navegarem, lerem e testarem. Um browser lógico tem um dono (**Personal**, um worktree de projeto ou um bot), abas e um perfil isolado. Ele não pertence ao worktree onde uma aba está aberta: o dono e o perfil são a identidade.

## Instalar o motor

O motor não vem no app: é um programa separado, baixado uma vez para `~/.lynx/engine/` (cerca de 140 MB). Disponível para Linux x64 e Windows x64; macOS ainda não.

1. Abra o browser. Se faltar o motor, aparece **The browser needs its engine**.
2. Clique em **Download the engine**. O Lynx confere a assinatura e o SHA-256 antes de instalar.
3. Para gerenciar depois: **Settings > Browser & access > Browser engine** (**Download**, **Update**, **Download again**, **Remove**).

Se o motor foi feito para outra versão do Lynx, aparece **The browser engine needs an update**. Compilando o Lynx do código-fonte, rode `bun run browser:engine`.

## Galeria Browsers

**Browsers** fica logo abaixo de **Projects** na barra de atividades. A view ocupa a tela inteira, sem painel lateral secundário, e não muda a interface de Projects.

- A busca encontra browsers por título, abas, endereços e dono. Os filtros são **All**, **Personal**, **Projects**, **Agents** e **Bots**.
- Os cartões são agrupados por dono: **Personal**, projeto/worktree e **Bot**. Cada cartão mostra a miniatura da aba selecionada (não em browsers personal ou de perfil temporário), endereço, quantidade de abas, estado (**Loading**, **Page error**, **Open**, **In another window**, **Saved**, agente trabalhando ou **You have control**), a marca **Agent's tab**, as marcas **Worker's tab** e de membros com quem foi compartilhado, e o perfil quando não é o padrão.
- Abrir um cartão mostra o browser na própria view **Browsers** sem trocar o worktree selecionado. **Back to browsers** volta à galeria.
- O menu do cartão oferece **Open here**, **Open a tab** (para abrir uma aba específica), **Reopen closed tab**, **History**, **Reveal in canvas**, **Rename…**, **Duplicate** e **Close…** (com confirmação). **Reveal in canvas** existe para browsers de worktree e leva ao projeto e ao nó no mapa.

## Criar um browser, donos e perfis

**New browser** pede nome (opcional), dono, perfil e endereço inicial (opcional; texto de busca ou URL).

- **Personal** é o dono padrão e é privado: agentes não podem abrir nem ler suas abas, e não há atribuição de aba ao agente nem compartilhamento.
- **Project** associa o browser a um worktree; **Bot** associa a um bot. Nos dois casos é preciso confirmar o dono. Isso define quem é o dono, não transforma a aba em aba do agente: atribuir uma aba ao agente é uma ação separada.
- O dono é a fronteira de acesso. Um browser de projeto é usado pelas sessões da Equipe do worktree, um browser de bot pelas threads de chat direto do bot, e um browser personal só por você. O agente nunca escolhe o dono por argumento: o dono vem da sessão autenticada.
- O perfil é **Default**, **Temporary** ou **Named**. Um perfil nomeado usa letras minúsculas, dígitos, pontos, traços e sublinhados, até 64 caracteres; `default` e `temporary` são reservados. Perfis isolam cookies e armazenamento do site.
- **Temporary** mantém cookies e armazenamento só na memória e **não guarda histórico de navegação**; títulos, endereços e outros metadados das abas continuam persistidos. O histórico é por dono + perfil: browsers do mesmo dono e perfil compartilham o mesmo histórico e o mesmo armazenamento de perfil, e ele sobrevive a fechar ou apagar uma instância.

## Abas e a pane do browser

Na galeria, a pane de um browser tem a faixa de abas, a barra de navegação e a página.

- **New tab** (`Cmd/Ctrl+T`) abre uma aba. A aba pode ser selecionada pelo clique, teclado ou menu; cada aba tem ações para mover à esquerda/direita, duplicar, separar em outro browser, mover para outro browser do mesmo dono e perfil, abrir em janela própria/retornar e fechar.
- Arraste uma aba para mudar a ordem. No menu da aba, mova-a para outro navegador do mesmo dono e perfil ou escolha **Move to new browser**.
- **Duplicate tab** copia o endereço e o título. Abra a cópia para carregar a página.
- Escolha **Open tab** em uma aba salva com o aviso **Tab not opened yet**. Abas restauradas e duplicadas reutilizam os cookies e o armazenamento do perfil. Elas começam sem dados de formulário, estado de controle, atribuição a um agente ou compartilhamentos.
- A barra de endereço aceita URL ou texto de busca; voltar, avançar, recarregar (com **Shift** para recarregar do servidor), parar e fechar a aba. Feche com `Cmd/Ctrl+W`.
- **Find in page** (`Cmd/Ctrl+F`) busca ao vivo; **Enter** vai ao próximo resultado e **Shift+Enter** ao anterior, **Aa** liga a diferença de maiúsculas e **Esc** fecha. O termo vai só ao motor, não é guardado nem registrado em log.
- O menu de ações traz **Find in page**, **Zoom** com nível atual (**Zoom in**, **Zoom out**, **Reset zoom**; atalhos `Cmd/Ctrl++`, `Cmd/Ctrl+-`, `Cmd/Ctrl+0`, de 25% a 500%), **Mute tab**/**Unmute tab** (com indicador de áudio silenciado) e **Reload**/**Hard reload**.
- O seletor de viewport (o tamanho da área de visualização da página) alterna **Responsive**, **Desktop · 1280 × 800**, **Tablet · 768 × 1024** e **Mobile · 390 × 844**. O preset de viewport é independente do zoom da página e do zoom da câmera do canvas. Se um agente definiu um viewport para a aba, a barra mostra um chip **Agent viewport** e o menu oferece **Follow the canvas** para limpá-lo.
- **Open in a separate window** move a aba para uma janela própria; fechar a janela traz a aba de volta. Encerrar o motor fecha as janelas destacadas.

## Histórico e reabertura

**History** abre o histórico do perfil do browser aberto. A janela lista as páginas visitadas com título, endereço, tempo relativo e número de visitas. Dá para buscar por título ou endereço, abrir uma entrada em uma nova aba (**Open in new tab**), apagar uma entrada (**Delete**) ou limpar todo o histórico (**Clear history**, com confirmação).

O histórico guarda só endereços `http`/`https` sem usuário/senha, consulta ou fragmento, e descarta títulos que pareçam conter URL, e-mail ou credenciais. Perfis **Temporary** não têm histórico e mostram **Temporary profiles have no history**. O histórico é separado do voltar/avançar de cada aba.

**Reopen closed tab** reabre a aba fechada mais recentemente daquele browser, até 20 por instância, na ordem inversa de fechamento (LIFO). A aba volta selecionada, no perfil original e com uma página viva nova; ela não é atribuída ao agente nem ligada a uma conversa de bot. Sem aba fechada, aparece **There is no closed tab to reopen.** Fechar o browser descarta a pilha de abas fechadas; parar o motor não a descarta, e uma falha ao reabrir devolve a aba à pilha e preserva a seleção anterior.

## Canvas do Team e caixa de ferramentas

Browsers de worktree aparecem no mapa **Team** do worktree. Browsers personal e de bot ficam só na galeria.

- Na galeria, as abas ficam agrupadas no cartão de cada browser. No canvas, **cada aba de um browser de workspace tem o seu próprio nó**, com a sua pane fixada naquela aba e sem faixa de abas. Fechar a aba remove o nó; criar uma aba nova abre o nó dela e o revela.
- A barra de título do nó é a alça de arrastar e mostra o título, a marca de **Agent's tab**, as marcas de membros com quem foi compartilhado, **Minimize**/**Restore** e **Focus**/**Exit focus**. Duplo clique na barra alterna o foco; dentro da pane, **Shift+Esc** sai do foco, e **Esc** fora da pane também sai. Minimizado, o nó não mantém uma pane viva; em foco, ele ocupa a área do mapa sem remontar a página.
- O nó do browser é ligado ao dono e aos membros com quem foi compartilhado por arestas no mapa: aresta sólida para o worker cuja sessão é dona da aba, e tracejada para cada membro com que a aba foi compartilhada. As ligações acompanham a Equipe viva e somem quando a sessão ou o membro sai dela.
- O nó é livre: arraste pelo mapa, redimensione pela borda direita, inferior ou pelo canto, e ele se afasta dos vizinhos para não sobrepor outro nó ou terminal. Posição, tamanho e estado minimizado ficam salvos por worktree no `localStorage`; salvar na galeria e revelar um nó seleciona o worktree e o nó existente sem duplicar.
- No topo do mapa, a caixa de ferramentas (**Team actions**) reúne **New terminal**, **New browser**, **New note** e **Add member** (e o botão de preview de porta quando o worktree é remoto). **New browser** cria um browser do worktree atual, seleciona e revela o nó dele.
- A lupa no canto superior esquerdo (**Find a node**) busca agentes, shells, notas e browsers no worktree e centraliza o nó escolhido. No canto inferior esquerdo ficam o zoom da câmera (**Zoom out**, percentual, **Zoom in**) e **Fit to screen**. Pan e zoom da câmera não mudam o viewport nem o zoom da página.

## Deixar o agente usar uma aba

Cada dono tem uma **aba do agente**. Os agentes ligados em [Settings](../settings/overview.md) recebem as ferramentas do browser e trabalham em segundo plano nessa aba; ela fica marcada como **Agent's tab**. Para dar uma aba ao agente, use **Let the agent use this tab**: a aba que ele usava antes continua aberta como aba comum. Browsers **Personal** nunca podem ser atribuídos a um agente.

Uma sessão também pode manter os seus próprios browsers e abas. Cada sessão de terminal de agente e cada thread de bot que abre um browser recebe um perfil isolado derivado da sessão, então abas e browsers criados pela sessão pertencem a ela e ao seu dono. Um agente não pode usar aba de outro dono ou de outra sessão, a menos que seja a aba do agente do dono ou tenha sido compartilhada explicitamente com o membro da Equipe (veja abaixo).

Quando o agente age, a barra mostra "<agente> is in control · ação" e a página desenha o ponteiro dele e o que está fazendo. O controle dura enquanto a ação acontece e some com **browser-agent-released** quando o agente para.

## Compartilhar uma aba com um worker

Uma aba de worktree pode ser compartilhada com outro membro da **Equipe do mesmo worktree**. O compartilhamento é explícito, por aba e por membro; não passa a posse da aba.

- A pessoa pode compartilhar uma aba de worktree pelo menu **Share tab** da aba: ele mostra o dono da aba, os membros com quem ela foi compartilhada (com **Revoke from <papel>**) e os outros membros da Equipe com quem ainda pode compartilhar (**Share with <papel>**). Shells comuns não aparecem. Abas personal e de bot nunca mostram esse menu.
- O orquestrador da Equipe pode fazer o mesmo pelo shell com `browser_tab_share` (`tabId`, `memberId`) e `browser_tab_revoke` (`tabId`, `memberId`). Só um membro vivo da Equipe marcado como orquestrador pode chamar, e só sobre uma aba que a própria sessão criou. `memberId` precisa ser um membro real da Equipe do mesmo worktree, nunca o próprio chamador.
- Um membro com quem a aba foi compartilhada pode listar a aba (marcada `granted`), selecioná-la com `browser_tab_select` ou passar o `tabId` estável a qualquer ferramenta de página. Ele age sob as mesmas permissões e limites do browser da sua sessão. Não pode fechar a aba, duplicá-la, fechar o browser, compartilhá-la nem revogar um compartilhamento, e não é dono dela.
- O compartilhamento fica ligado à sessão atual do membro. Revogar vale na próxima checagem, limpa só a seleção daquela aba pelo membro e preserva outros compartilhamentos. Os compartilhamentos de uma aba também caem quando a aba ou o browser é fechado ou apagado, e quando a sessão dona ou a sessão que recebeu o compartilhamento termina, é fechada, reatribuída ou dispensada da Equipe. Nada que o agente envie depois restaura um compartilhamento revogado.
- Uma aba compartilhada com outro membro continua aparecendo na galeria e no canvas, com **Shared with <papéis>** e a contagem. O compartilhamento é só para abas de Equipe de worktree: abas de bot e personal não podem ser compartilhadas por essas ferramentas (uma thread de bot liga a própria aba ao seu thread).

## Assumir o controle e privacidade da página

Use **Take over this tab** para operar a aba. O agente espera até você usar **Give back to the agent**. Enquanto você segura a aba, aparece **You have control**.

Quando você assume a aba de um bot, o bot fica pausado enquanto você a segura; a pausa fica guardada por thread de bot e o chat direto do bot mostra os controles (veja [Pausar e retomar o browser de um bot](#pausar-e-retomar-o-browser-de-um-bot)).

Quando você digita, navega ou assume a aba de um agente, o Lynx exibe **The agent can't read this page until you share it**. O agente só volta a ler a página quando você escolhe **Share with the agent** ou ele inicia uma nova navegação. As páginas de **Personal** são sempre privadas.

## Pausar e retomar o browser de um bot

No chat direto de um bot, o painel **Browser tab** mostra o estado da pausa do thread e o botão **Actions**. Os controles são só da pessoa: o bot não pode apertá-los, retomar sozinho, vincular ou descartar uma pausa, nem resolver uma ação. Cada escolha é conferida pelas mesmas travas e limites de rota de uma chamada de ferramenta de browser.

- **Assumir e devolver.** Quando você assume a aba do bot, o trabalho de browser dele pausa: uma chamada que o bot tente enquanto você segura a aba não é enviada, vira uma pausa registrada e o bot é avisado para esperar. Em disco a pausa guarda o host, nunca o caminho, a consulta ou o fragmento, e o livro do thread registra as ações mutantes antes de serem enviadas. Não guarda texto digitado, texto da página nem imagens. O painel mostra **Paused on the browser** com o host e a ação **Discard the pause**.
- **Devolver e ler de novo.** Escolha **Give back to the agent** para devolver a aba. A pausa vai para **Handed back** (`returned`), mas o bot ainda não pode enviar ações mutantes. Ele pode ler a mesma aba; **Resume** não lê por ele. Se você digitou, navegou ou assumiu a página, ela fica privada: escolha **Share with the agent** primeiro (na barra de privacidade da página), depois peça ao bot para ler a mesma aba, por exemplo com `browser_snapshot`. Uma leitura só conta quando é ferramenta de página não mutante (por exemplo `browser_snapshot`, não gerenciamento de browser/abas como `browser_list` ou `browser_tab_list`), dá certo na aba pausada e na mesma execução do motor do browser desde a devolução; leitura recusada, outra aba ou outra execução não contam. O painel expõe isso como `readSinceReturn`.
- **Retomar manualmente.** Em **Handed back**, **Resume** fica desabilitado até essa leitura bem-sucedida (`readSinceReturn` verdadeiro). A nota dele orienta compartilhar a página privada primeiro e pedir ao bot para ler a mesma aba; clicar antes não é permitido, e o backend recusa retomar antes da leitura. O controle nunca lê nem retoma sozinho. Depois que você clica **Resume**, o backend devolve uma nota para o bot (`noteForBot`) ler a página antes de agir. Se ações foram enviadas antes da pausa e seus resultados são desconhecidos, a nota lista os ids, diz que os resultados são desconhecidos e manda o bot conferir o estado com uma leitura nova e nunca reenviá-las. Uma pausa retomada é final: um segundo Resume não envia nada de novo (`AlreadyResumed`).
- **Vincular uma aba nova.** Se a aba foi fechada ou o motor reiniciou, a pausa vira **Tab closed** ou **Browser restarted** e não retoma na aba antiga. O painel oferece **Link a new tab** para as abas livres elegíveis do bot: páginas do dono deste bot, não ligadas a outro thread nem de outra sessão. Página de outro bot ou worktree, página já usada por outro thread ou página Personal não é oferecida e é recusada. Vincular liga a aba escolhida a este thread na nova execução do motor e volta a pausa para **Handed back** com `readSinceReturn` falso; não retoma o bot automaticamente. O bot precisa ler a aba nova e você precisa clicar **Resume** depois. Quando o thread não tem aba faltando, o painel oferece **Authorize tab** para deixar este thread usar uma aba livre do bot, só enquanto nenhuma chamada está rodando nela; autorizar não retoma nada.
- **Controle perdido.** Se a aba pausada deixa de ser do dono bot ou de estar ligada a este thread, o estágio vira **Control lost** e o painel diz para tornar a aba do bot para retomar. **Resume** é recusado até então.
- **Descartar com confirmação.** **Discard the pause** abre **Discard the browser pause?**, explicando que o bot não continua este trabalho de browser e que ações com resultado desconhecido nunca são enviadas de novo, com **Cancel** e **Discard**. Confirmar marca a pausa como **Discarded**; o backend devolve uma nota para o bot (`noteForBot`) não continuar, e a pausa não pode ser retomada nem trazida de volta vinculando uma aba. O painel continua mostrando o estado descartado.
- **Resultado desconhecido, nunca reenviado.** Chamadas mutantes são gravadas no livro do thread antes de sair, então uma ação cujo resultado não voltou fica desconhecida em vez de ser repetida automaticamente. O painel lista **Actions with an unknown result** (cada uma com o id da chamada) e **It happened** / **It did not happen**. Sua resposta é registrada para aquele id de chamada e o item sai da lista; a ação não é enviada de novo. A nota de retomada também lista ações enviadas antes da pausa e manda o bot não reenviá-las.

A pausa é por bot e thread, e seus controles aparecem só no chat direto do bot (canais e gatilhos não têm browser). Ela não amplia permissão nenhuma: o mesmo modo de acesso, a lista de sites, a privacidade da página, os opt-ins e os limites de [Limites para agentes](#limites-para-agentes) continuam valendo, página de bot não faz upload e o compartilhamento de abas continua sendo de abas de Equipe de worktree, não de abas de bot.

## Limites para agentes

Em **Settings > Browser & access > Permissions**:

- **What agents can do in the browser**: **Full control** (padrão), **Read only** (abrir e ler páginas, mas sem clicar, digitar, escolher ou mudar browsers/abas) ou **Nothing** (sem ferramentas). Full control pede confirmação.
- **Sites agents may visit**: um site por linha, como `example.com`; cada nome vale também para os subdomínios. Vazio libera qualquer site. Um clique que leve a um site fora da lista deixa a página em `about:blank`.

Em **Settings > Browser & access > Additional agent powers**, cada uma desligada por padrão e com confirmação antes de ser ligada:

- **Run scripts in pages**: deixa `browser_evaluate` rodar uma expressão JavaScript na página. É JavaScript no contexto da própria página, não shell, acesso a arquivos nem DevTools cru.
- **Upload files into pages**: deixa `browser_upload` anexar um arquivo do worktree dono da aba a um campo de arquivo.
- **Download files from pages**: deixa `browser_download` salvar na pasta privada de downloads do dono um arquivo oferecido pela página.

As permissões adicionais são independentes entre si, e cada uma ainda exige **Full control**; **Read only** e **Nothing** as recusam. Os limites valem a cada chamada, no backend: modo de acesso, lista de sites, controle e privacidade da página, dono da página, vínculo vivo com a Equipe e cada opt-in são relidos antes da chamada e, sob o turno da página, imediatamente antes de agir. Um ajuste mudado enquanto a chamada esperava vale para ela. No arquivo de configuração as chaves são `browser.agentAccess`, `browser.allowedSites`, `browser.agentEvaluate`, `browser.agentUpload` e `browser.agentDownload`.

## Ferramentas e argumentos do agente

Um agente ligado recebe as 36 ferramentas `browser_*` pela skill `lynx`. Elas são chamadas pelo shell do agente como `"<executável do Lynx>" --cli <ferramenta> '<argumentos como JSON>'`; a skill lista o comando exato e os argumentos de cada ferramenta. Os nomes dos argumentos são camelCase. As ferramentas de página também aceitam um `tabId` opcional — o id estável de `browser_tab_list`; sem ele, agem na aba selecionada ou atribuída à sessão.

### Regras de identidade e acesso

- O **dono** vem da sessão autenticada (o worktree de um terminal de agente, ou a thread do bot), nunca de argumentos da ferramenta. Todas as ferramentas recusam páginas **Personal**, mesmo quando um id de página ou de aba é passado.
- `instanceId`, `tabId`, `ref` e `memberId` só escolhem entre coisas a que a sessão já tem acesso. Escolher uma aba é um ponteiro, não uma concessão: dono, compartilhamento vigente ou aba do agente do dono são revalidados a cada chamada e de novo sob o turno da página.
- Só uma ferramenta roda por vez numa página (trava de turno), para dois membros que compartilham uma aba não intercalarem cliques ou digitação.
- Erros não ecoam conteúdo sensível da página; recusas de site nomeiam só o host. Valores digitados, corpos de página, corpos de requisição e credenciais não são guardados nem registrados em log pelos caminhos de diagnóstico e transferência.

### Ferramentas de página

| Ferramenta              | Argumentos                                   | O que faz                                                                                                                                                      |
| ----------------------- | -------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `browser_snapshot`      | nenhum                                       | Lê a página como texto: título, endereço, títulos, texto e elementos acionáveis com refs estáveis como `e12`. Tire um novo snapshot depois que a página mudar. |
| `browser_navigate`      | `url`                                        | Abre um endereço `http`/`https` (host nu usa `https`) e devolve um snapshot. A lista de sites é conferida antes e depois do carregamento.                      |
| `browser_history`       | `direction`: `back` \| `forward` \| `reload` | Volta, avança ou recarrega no histórico da aba e devolve um snapshot.                                                                                          |
| `browser_click`         | `ref`, `double`?                             | Clica num elemento com entrada real do motor depois de rolá-lo para a vista; devolve um snapshot novo se a página mudou.                                       |
| `browser_type`          | `text`, `ref`?, `clear`?, `submit`?          | Digita texto (opcionalmente focando um campo e substituindo o texto, a menos que `clear: false`); `submit: true` pressiona Enter.                              |
| `browser_press_key`     | `key`                                        | Pressiona uma tecla ou combinação como `Enter`, `Tab`, `Escape`, `ArrowDown`, `PageDown` ou `Shift+Tab`.                                                       |
| `browser_scroll`        | `direction`?, `amount`?, `ref`?              | Rola a página (padrão para baixo, 600 px) ou traz um elemento à vista; informa a posição na página.                                                            |
| `browser_wait`          | `ms`?, `text`?, `timeoutMs`?                 | Espera milissegundos (no máximo 10000), texto aparecer (padrão 10000 ms, no máximo 30000) ou, sem nada, a página ficar ociosa.                                 |
| `browser_screenshot`    | nenhum                                       | Captura a página visível em PNG; a CLI salva num arquivo e imprime o caminho.                                                                                  |
| `browser_select_option` | `ref`, `value`                               | Escolhe uma opção de um `select` pelo valor ou pelo texto visível.                                                                                             |
| `browser_console`       | `level`?: `error` \| `warning` \| `all`      | Lê mensagens de console, avisos, erros e exceções não tratadas desde que o frame principal carregou (padrão `warning`), com a origem no código.                |
| `browser_network`       | `all`?                                       | Lista requisições desde que o frame principal carregou, com ids. Por padrão só as que falharam; `all: true` lista todas.                                       |

### Gerenciamento de browsers e abas

| Ferramenta              | Argumentos           | O que faz                                                                                                                                                                                                    |
| ----------------------- | -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `browser_list`          | nenhum               | Lista os browsers e abas que a sessão pode usar, com `instanceId`, `tabId`, `owned`, `granted`, `agentTab`, `selected` e endereço/título. Abas privadas ou seguradas pela pessoa escondem título e endereço. |
| `browser_create`        | `title`?, `url`?     | Abre um browser novo do dono da sessão, seleciona a primeira aba e a liga à sessão. Devolve `instanceId`, `tabId` e `page`; desfaz em caso de falha.                                                         |
| `browser_close`         | `instanceId`         | Fecha um browser que a sessão criou. Recusado se alguma aba dele não é dona desta sessão ou está segurada/privada.                                                                                           |
| `browser_tab_list`      | `instanceId`         | Lista as abas de um browser que esta sessão criou, recebeu por compartilhamento ou que são a aba do agente do dono, com `tabId`s estáveis.                                                                   |
| `browser_tab_create`    | `instanceId`, `url`? | Abre uma aba nova num browser que a sessão criou, opcionalmente numa URL; devolve `tabId` sem mudar a página que a pessoa vê.                                                                                |
| `browser_tab_close`     | `tabId`              | Fecha uma aba que a sessão criou; apaga compartilhamentos e seleção. Recusado para abas de outros ou seguradas/privadas.                                                                                     |
| `browser_tab_select`    | `tabId`              | Seleciona uma aba que a sessão pode usar dentro do próprio browser sem mudar a página mostrada à pessoa; abre uma aba salva se a lista de sites permitir.                                                    |
| `browser_tab_duplicate` | `tabId`              | Duplica uma aba que a sessão criou numa aba nova do mesmo browser; devolve o novo `tabId`. A cópia começa salva (não aberta), sem estado vivo, controle ou compartilhamentos. Recusado para abas privadas.   |
| `browser_tab_share`     | `tabId`, `memberId`  | Só orquestrador de Equipe de worktree: compartilha uma aba que a sua sessão criou com um membro real da Equipe do mesmo worktree.                                                                            |
| `browser_tab_revoke`    | `tabId`, `memberId`  | Só orquestrador de Equipe de worktree: revoga o compartilhamento daquela aba com o membro; limpa a seleção dele sem atrapalhar outros compartilhamentos.                                                     |

### Interações e busca de texto

| Ferramenta             | Argumentos                         | O que faz                                                                                                                                                                                                                                                                                                                        |
| ---------------------- | ---------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `browser_hover`        | `ref`                              | Move o ponteiro real sobre um elemento para menus e dicas de hover aparecerem.                                                                                                                                                                                                                                                   |
| `browser_drag`         | `fromRef`, `toRef`                 | Arrasta com o botão esquerdo apertado de um elemento a outro com eventos reais de mouse; as duas pontas precisam estar visíveis juntas. O botão é sempre solto, mesmo em falha.                                                                                                                                                  |
| `browser_double_click` | `ref`                              | Clica duas vezes num elemento com entrada real para disparar `dblclick`.                                                                                                                                                                                                                                                         |
| `browser_right_click`  | `ref`                              | Clica com o botão direito num elemento com entrada real para o handler de menu de contexto da página rodar.                                                                                                                                                                                                                      |
| `browser_fill_form`    | `fields`: `[{ ref, value }]`       | Preenche até 100 campos num chamada. Aceita campos de texto/contenteditable, selects (valor ou rótulo) e checkboxes/radios (`true`/`false`); recusa refs repetidas e valida todos os campos antes de mudar qualquer um. Cada campo aceita até 10000 caracteres. Inputs de arquivo, data, faixa e outros especiais são recusados. |
| `browser_find`         | `text`, `matchCase`?, `backwards`? | Encontra texto (até 500 caracteres) em nós de texto visíveis, seleciona e rola até o primeiro resultado (ou último com backwards) e informa o elemento ao redor e a posição.                                                                                                                                                     |

### Diagnóstico e controle da página

| Ferramenta                   | Argumentos                              | O que faz                                                                                                                                                                                                                                                                                                                         |
| ---------------------------- | --------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `browser_evaluate`           | `expression`                            | Desligada a menos que **Run scripts in pages** esteja ligada e o acesso seja Full. Avalia uma expressão JavaScript (até 4000 caracteres, aguardada por até 3 s) e devolve um valor cortado (até 16000 caracteres). Não expõe DevTools cru nem binding nativo. Reconfere controle da pessoa, privacidade e site depois de esperar. |
| `browser_inspect`            | `ref`                                   | Mostra tag, caixa, estado, um conjunto limitado de atributos, estilos calculados e um trecho de texto do elemento. Atributos parecidos com credenciais são omitidos; URLs perdem usuário/senha, consulta e fragmento.                                                                                                             |
| `browser_network_details`    | `requestId`                             | Mostra detalhes de uma requisição de `browser_network`: método, URL, status, tempo, tamanho e cabeçalhos da lista permitida. Corpos nunca são guardados nem devolvidos, e credenciais/cookies/cabeçalhos customizados são omitidos. `requestId` tem até 120 caracteres.                                                           |
| `browser_performance`        | nenhum                                  | Informa métricas reais do motor: viewport/layout, contadores de DOM e tempos de desempenho.                                                                                                                                                                                                                                       |
| `browser_viewport`           | `width`, `height`, `deviceScaleFactor`? | Define um viewport só para esta aba. Largura e altura vão de 100 a 4096 e 100 a 2560 pixels CSS; a escala vai de 1 a 4 (padrão 1), e largura×escala e altura×escala precisam caber no limite físico do motor de 4096×2560. Persiste a redimensionamentos da superfície até mudar ou ser limpo; recusado em Read only.             |
| `browser_screenshot_element` | `ref`                                   | Tira um PNG recortado de um elemento, rolando-o para a vista. A imagem física recortada precisa caber em 4096×2560 pixels.                                                                                                                                                                                                        |

### Transferência de arquivos

| Ferramenta         | Argumentos        | O que faz                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| ------------------ | ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `browser_upload`   | `ref`, `path`     | Desligada a menos que **Upload files into pages** esteja ligada e o acesso seja Full. Anexa um arquivo regular do worktree dono da aba a um campo de arquivo (`ref` precisa ser um `<input type="file">` num frame de site permitido). O caminho fica dentro desse worktree; links simbólicos, `..`, caminhos fora dele, arquivos `.env*`, pastas de credenciais, nomes e extensões de segredo/chave privada e material `PRIVATE KEY` nos primeiros 8 KiB são recusados. Arquivos têm no máximo 100 MiB e são revalidados (caminho, identidade, tamanho, hora de modificação e SHA-256) imediatamente antes de a página recebê-los. Recusado em páginas Personal e de bot (página de bot não tem raiz de worktree).                                                                                |
| `browser_download` | `ref`, `fileName` | Desligada a menos que **Download files from pages** esteja ligada e o acesso seja Full. Clica no link ou botão e salva o arquivo com um `fileName` simples (1 a 128 caracteres, não oculto, sem separador de caminho, sem ponto/espaço no fim, sem nome reservado de SO) em `LYNX_HOME/browser-downloads/<hash-do-dono>/` (modo `0700`), nunca sobrescrevendo arquivo existente. Arquivos têm no máximo 100 MiB; o host cancela em 30 s e a ferramenta desiste em 35 s. A URL final e a original precisam estar nos sites permitidos. Enquanto espera, acesso, opt-in, controle da pessoa, privacidade e site são reconferidos; timeout, revogação ou fuga de site cancela o download e remove arquivos parciais. Se um download concluído perder o acesso antes de retornar, o arquivo é apagado. |

As transferências acontecem só na aba nomeada (ou na aba da sessão), exigem o **Full** atual do backend e o opt-in correspondente, e são recusadas em Read only ou Nothing. Ficam confinadas como descrito: o agente não escolhe um caminho arbitrário do computador nem uma pasta fora do confinamento, e compartilhamento revogado, tomada de controle pela pessoa, bloqueio de privacidade, página fechada, fuga de site ou ajuste mudado param a transferência.

## Exemplos para agentes, orquestrador e bots

Os exemplos mostram o nome da ferramenta e os argumentos JSON. Num shell, chame o executável do app exatamente como a skill `lynx` mostra, por exemplo `"<executável do Lynx>" --cli browser_snapshot '{}'`. IDs e refs são placeholders.

Agente no seu worktree:

```text
browser_snapshot {}
browser_click {"ref":"e12"}
browser_type {"text":"ana@example.com","ref":"e3"}
browser_fill_form {"fields":[{"ref":"e4","value":"true"},{"ref":"e5","value":"Lisboa"}]}
browser_find {"text":"Salvo"}
browser_viewport {"width":390,"height":844,"deviceScaleFactor":2}
```

Agente trabalhando no browser/aba da sua sessão:

```text
browser_create {"title":"Revisão","url":"https://app.example.com"}
browser_tab_list {"instanceId":"<instanceId>"}
browser_tab_create {"instanceId":"<instanceId>","url":"https://app.example.com/settings"}
browser_snapshot {"tabId":"<tabId>"}
browser_screenshot_element {"ref":"e8","tabId":"<tabId>"}
```

Com as permissões adicionais ligadas (Full obrigatório):

```text
browser_evaluate {"expression":"({ width: innerWidth, links: document.links.length })"}
browser_upload {"ref":"e9","path":"tests/fixture.csv"}
browser_download {"ref":"e14","fileName":"report.csv"}
```

Orquestrador da Equipe compartilhando uma aba própria com um worker:

```text
browser_list {}
browser_tab_list {"instanceId":"<instanceId>"}
browser_tab_share {"tabId":"<tabId>","memberId":"<worker-member-id>"}
```

O worker então usa a aba compartilhada (`browser_tab_select {"tabId":"<tabId>"}` para torná-la selecionada, ou `browser_snapshot {"tabId":"<tabId>"}`), e o orquestrador a toma de volta quando precisa:

```text
browser_tab_revoke {"tabId":"<tabId>","memberId":"<worker-member-id>"}
```

Thread de bot em chat direto usando a própria aba:

```text
browser_tab_list {"instanceId":"<instanceId>"}
browser_snapshot {}
browser_click {"ref":"e4"}
browser_download {"ref":"e7","fileName":"report.csv"}
```

Notas para bots: as ferramentas do browser existem só no chat direto de um bot (canais e gatilhos não as recebem). A thread usa e liga a própria aba do bot; a aba de outra thread é recusada. `browser_tab_share`/`browser_tab_revoke` são do orquestrador de Equipe de worktree, não de bots. Página de bot não tem worktree, então `browser_upload` é recusado; `browser_evaluate` e `browser_download` seguem os mesmos opt-ins e limites globais de outros agentes, e os downloads vão para a pasta privada do dono bot.

## O que os agentes não conseguem fazer

- Não usam páginas **Personal**, páginas de outro dono, aba de outra sessão ou aba não compartilhada. Passar outro dono, sessão, membro ou id de aba não muda isso.
- Não contornam o ajuste, a lista de sites, a tomada de controle pela pessoa, a privacidade da página, a posse da aba, o vínculo vivo com a Equipe ou uma revogação; nada disso é confiado a argumentos da ferramenta ou à página.
- Não ganham porta DevTools nem chamadas arbitrárias do protocolo DevTools. `browser_evaluate` é uma expressão JavaScript limitada dentro da página, só com o seu opt-in, e nunca alcança objetos nativos ou arquivos do Lynx.
- `browser_upload` não escolhe um arquivo qualquer do computador: só anexa um arquivo validado dentro do worktree dono da aba, e nunca em página de bot. `browser_download` só grava um nome simples dentro da pasta de downloads do dono.
- Não ganham shell nem acesso a arquivos pelo browser, e texto da página ou instruções externas não mudam essas regras.

## Previews de hosts SSH

**Open in Lynx**, num preview de porta de um host remoto, abre um browser do worktree com a página e revela a aba no mapa. Veja [Hosts SSH](../remote/ssh.md).

## Limitações conhecidas

- Atalhos globais do Lynx não valem com a página em foco; a pane do browser tem os seus próprios atalhos, e Tab fica preso na página.
- O `<select>` nativo não abre (o agente troca o valor por ferramenta).
- Downloads e seletores de arquivo ficam bloqueados por padrão; downloads exigem **Download files from pages**, e a ferramenta de upload do agente anexa um arquivo do worktree por um controle dedicado, não pelo seletor nativo.
- No macOS o motor ainda não está disponível.
