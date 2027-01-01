# Remote do Lynx: especificação

Status: **aprovada, em implementação**. O que já existe está em `docs/agents/remote.md` e `docs/agents/bots.md`; o que falta, na seção 7.2.

Regra: **um projeto remoto se usa exatamente como um local; a máquina onde ele roda é só um detalhe.** O produto é entregue inteiro, sem versão parcial para a pessoa.

Decisões: host só Linux (x86-64 e ARM64); dois ou mais computadores podem usar o mesmo host ao mesmo tempo; o host roda muitas coisas ao mesmo tempo (agentes, chats, bots, workers, terminais); celular fica fora, mas o protocolo não pode impedi-lo; o único transporte é SSH (sem relay, conta ou porta exposta).

## 1. Experiência

### 1.1 Adicionar uma máquina

**Add project → On another machine**, numa tela só:

1. Campo de host, com as sugestões do `~/.ssh/config`; aceita também `usuario@endereco`, que o Lynx grava no config como um alias novo, mostrando antes o bloco que vai escrever.
2. O Lynx confere e resolve na própria tela, um item por linha (Ready / o botão que resolve):
   - host desconhecido: mostra a impressão digital e pede confirmação;
   - sem chave: copia a chave num terminal temporário, onde a senha é digitada uma vez e não é guardada;
   - sem Git ou agente: instala;
   - agente sem login: abre o terminal de login.
3. Escolher uma pasta do host (navegador de pastas) ou clonar. Com o projeto aberto localmente, a URL vem preenchida. Mudanças locais nunca são enviadas.

#### 1.1.1 Contas

No setup (e depois em tela de máquinas), **Use my accounts on this machine** lista o que há no desktop; nada é copiado sem a pessoa marcar.

| Conta                    | Como vai para o host                                                                                                                                                                    |
| ------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Claude Code              | token próprio de `claude setup-token` (longa duração, só inferência), gravado no host e usado pelas sessões do Lynx                                                                     |
| Codex                    | cópia do `~/.codex/auth.json` (documentado pela OpenAI, só com credencial em arquivo). A OpenAI orienta uma cópia por máquina, então o login por código é a alternativa se o token cair |
| GitHub CLI               | token do `gh` local, entregue a `gh auth login --with-token` no host                                                                                                                    |
| OpenCode e chaves de API | cópia do arquivo ou da variável (a confirmar para o OpenCode)                                                                                                                           |
| ChatGPT dos bots do Lynx | login próprio do host, num clique no navegador do desktop: cada instalação tem identidade própria                                                                                       |

Chaves privadas SSH não são copiadas. As cópias ficam `0600`, vão só pelo SSH, nunca aparecem em log e são apagadas ao remover a máquina. Quem tem root no host pode usar essas contas. Isto abre uma exceção, só para a cópia pedida, à regra do `AGENTS.md` de não ler logins de CLI.

### 1.2 Uso diário

- O projeto aparece na mesma Home, com um selo da máquina e o estado dela. A Home é onde se trabalha; a **tela de máquinas** (a view Remote refeita) é onde se administra (§1.2.2).
- Funciona igual ao local: chat, workers, terminais, arquivos, editor, Git, PR, notas, bots, browser, emulador, anexos, `@`, Fix with AI, Inbox.
- Um bot mora na máquina escolhida ao criá-lo (neste computador ou num host). No host ele tem pasta, memória, skills e MCP lá, e conversa, coordena workers e responde a gatilhos com o app fechado.
- Claude e ChatGPT usam as contas configuradas no host (1.1.1). Um bot do host pode usar os projetos liberados para ele naquele host.
- Sem o desktop conectado, o browser segue funcionando no host; o emulador responde que está indisponível.
- Browser: ver 1.2.1. O emulador é o do desktop; o agente remoto o controla e o APK é transferido sozinho.
- Quando um servidor de desenvolvimento abre uma porta, o projeto oferece **Open preview**.
- Modelos, limites de plano, logins e argumentos de lançamento refletem o que vale no host.

### 1.2.1 Browser

- A página de um projeto ou bot do host roda **no host**: abre o `localhost` dele sem túnel e continua com o desktop fechado.
- Ela aparece na mesma aba Browser do desktop, onde a pessoa vê e usa (mouse, teclado, copiar e colar) como uma página local. As páginas pessoais continuam locais.
- O host só manda imagem, comprimida e só das áreas que mudaram, enquanto alguém está olhando.
- Logins salvos de um perfil local podem ser copiados para o perfil do host, a pedido.
- Exige o motor no host (baixado sozinho). Hoje só há motor Linux x64; o de ARM64 precisa ser criado.

### 1.2.2 Tela de máquinas

Responde “o que está rodando em cada máquina e o que precisa de mim”. Adicionar máquina e ajustes ficam nela, sem cópia em Settings.

- **Lista:** cada máquina com o estado, o que está rodando e um aviso quando algo espera por você.
- **Agora na máquina:** chats, bots, workers, terminais e portas; cada item abre o lugar dele ou pode ser parado.
- **Ações:** reconectar, terminal, preview de porta, atualizar o servidor (avisando o que interrompe), copiar contas, copiar diagnóstico, remover.
- **Saúde:** agentes instalados e logados, `git`, `gh`, disco e memória, com o que fazer quando algo falta.

### 1.3 Falhas

| Situação                         | Comportamento                                                                                                    |
| -------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| Rede cai                         | O agente continua. A tela mantém o conteúdo, mostra "Reconnecting" após 2 s e volta sozinha.                     |
| Envio offline                    | A mensagem fica "Pending", pode ser editada ou apagada, e é entregue uma única vez.                              |
| App fechado ou notebook dormindo | O trabalho continua. Ao voltar, aparece tudo o que houve, inclusive pedidos esperando.                           |
| Outro computador                 | Vê as mesmas sessões. Numa permissão, vale a primeira resposta. O terminal usa o tamanho de quem está digitando. |
| Host reinicia                    | A sessão aparece como interrompida, com **Resume**. Nenhum comando é repetido sozinho.                           |
| Lynx atualiza                    | Sessões em andamento terminam na versão antiga; as novas usam a nova.                                            |

Com o app fechado não há notificação (exigiria serviço externo). Elas chegam ao abrir.

Todo erro diz o que houve, o que continua intacto e o botão que resolve, com **Copy diagnostics**.

### 1.4 Remover

Remover uma máquina lista o que está rodando e pergunta se deve parar. Arquivos do host nunca são apagados.

## 2. Comunicação

### 2.1 Princípios

1. **Uma fonte da verdade:** o host é dono de sessões, conversas e estado. O desktop guarda cache.
2. **Uma porta de entrada no host:** um serviço só conhece as sessões, o estado, o watcher e as portas. O `lynx-server` por SSH é apenas a ponte até ele.
3. **Um jeito de sincronizar:** assinar um recurso entrega snapshot (ou só o que veio depois do último `seq` visto) e depois deltas. Sem polling.
4. **Um caminho de código:** o desktop fala com uma interface de host. Local é chamada direta, remoto são as mesmas mensagens por SSH. Função nova nasce funcionando nos dois.
5. **O host empurra o dado, não o aviso:** hoje o watcher avisa que mudou e o desktop pede de novo (uma ida e volta a mais). Passa a mandar o delta do status e das pastas abertas.

### 2.2 Canais

Duas conexões SSH por host, para um fluxo grande não travar o resto (inclusive no nível do TCP):

- **Interativa:** digitação, saída de terminal, chat, permissões, estado.
- **Volume:** arquivos, imagens, diffs grandes, portas encaminhadas, atualização do servidor.

Dentro de cada uma, canais multiplexados com créditos (como hoje). Mensagem grande vai em pedaços de 64 KiB, e entrada e permissões passam na frente.

### 2.3 Formato

- Cabeçalho JSON e **corpo binário cru** para terminal, arquivo, imagem e túnel. Hoje o quadro inteiro é JSON e `TunnelData.data: Vec<u8>` vira uma lista de números, várias vezes maior que os bytes originais.
- Compressão na conexão de volume; na interativa, só se a medição mostrar ganho.
- Saída agrupada como no local (primeiro byte na hora, rajadas a cada poucos ms); deltas de chat juntados antes de enviar.
- Arquivos e diffs com hash: o que o desktop já tem não é reenviado.

### 2.4 Garantias

- Toda ação que muda algo leva um id; repetir depois de uma queda não executa de novo (o journal atual vira o do daemon).
- Eventos têm `seq` por sessão; lacuna pede o trecho, e trecho descartado pede snapshot.
- Heartbeat de 5 s; ao acordar ou mudar de rede, reconecta na hora.
- Versão negociada por capacidades: desktop novo fala com daemon antigo que ainda tem sessões vivas.

### 2.5 Latência

- A interface nunca espera a rede para responder a um clique: mostra o cache, marca o que está pendente e confirma depois.
- Conexão aberta em segundo plano ao abrir o app, para as máquinas dos projetos visíveis.
- Eco preditivo no terminal fica de fora: erra com facilidade em TUIs de agentes. Reavaliar só com medição.

## 3. No host

- Daemon por usuário, socket `0600` em pasta `0700`, com token, como o daemon atual.
- **Um daemon por conta** roda bots, chats de projeto e workers (o da branch `feat/improve-bots`, `lynx-server --bot-daemon`, generalizado), com o mesmo código de chat de `lynx-core` do local. Cada agente já é um processo por conversa; os terminais seguem no daemon de PTY. O `lynx-server` compila com `panic = "unwind"`, para um erro ficar na thread da conversa; uma queda do daemon é reiniciada e as conversas retomam do histórico. Atualizar espera o daemon ficar ocioso, ou a pessoa pede pela tela de máquinas. Só se separa em processos se quedas reais mostrarem a necessidade.

### 3.1 Muitas coisas ao mesmo tempo

- Sem limite fixo de sessões e sem trava global: cada sessão tem a sua fila, o seu `seq` e os seus créditos, e uma saída pesada não atrasa as outras.
- Só o que está na tela recebe o fluxo ao vivo. O resto manda estado (trabalhando, precisa de você, pronto) e é buscado ao abrir.
- tela de máquinas mostra CPU e memória por sessão e permite encerrar.
- Dois agentes no mesmo projeto usam worktrees separados, como no local.
- Conversas em SQLite no host (`0600`), apagadas quando a pessoa apaga a sessão.
- Versões instaladas lado a lado; a antiga sai quando a última sessão dela termina.

## 4. Segurança

Mantém as opções atuais do SSH (sem forwarding de agente, nada do ambiente local repassado, verificação de chave). As duas exceções do primeiro setup, confirmar a impressão digital e digitar a senha, acontecem num terminal visível, a pedido.

## 5. Critérios de aceite

- A mesma suíte de cada função passa no local e por SSH.
- Testes com queda no meio de um turno, app fechado, dois clientes, reboot e atualização: nada perdido nem duplicado.
- Teste de carga: 10 agentes e 3 bots ativos num host, com a digitação dentro da meta.
- Metas com 100 ms de latência simulada (ainda não medidas):
  - tecla até o eco: latência da rede + no máximo 10 ms;
  - abrir projeto já visto: menos de 100 ms, pelo cache;
  - reconectar depois que a rede volta: menos de 3 s;
  - digitação sem atraso perceptível durante a transferência de um arquivo grande.

## 6. Validações

Host de referência: `oracle-a1-lynx` (ARM64, Ubuntu 24.04, 4 núcleos, 23 GB). **ARM64 é suportado em tudo, como x86-64.**

### Confirmado (31/12/2026)

- Os 8 testes de host real passam (`real_host_tests.rs` e `browser_real_host_test.rs`): terminal, watcher, worktrees e reconexão, preview de porta, turno de chat que sobrevive à queda, tela de máquina, token copiado e browser no host.
- Um processo desligado do SSH continua vivo depois do logout (`Linger=no`).
- Ida e volta pelo SSH desta máquina: mediana de 14 ms, p90 de 16 ms (30 amostras).
- `lynx-browser-host` compila em ARM64 com o CEF `linuxarm64` e, sob `xvfb-run`, o `probe` entrega 60 frames/s e 44 verificações ok. Sem tela virtual o Chromium não sobe.

### Falhas e carga (31/12/2026, etapa 7)

Código real do app (`real_host_tests.rs`) contra a Oracle, com o `lynx-server` ARM64 da branch e agentes `claude` de mentira (cada um escreve 20 trechos por segundo). Os 100 ms são `netem` na saída do host (86 ms somados aos 14 a 16 ms reais). Mediana / p95, 60 teclas; "rede" é uma linha até um `cat` pelo mesmo SSH.

| Medida                           | Sem latência somada | Com ~100 ms de RTT    |
| -------------------------------- | ------------------- | --------------------- |
| Rede                             | 16 / 20 ms          | 102 / 114 ms          |
| Tecla até o eco, host parado     | 22 / 36 ms          | 106 / 110 ms          |
| Com 10 agentes e 3 bots          | 23 / 29 ms          | 107 / 113 ms          |
| E transferindo um arquivo grande | 22 / 32 ms (60 MB)  | 107 / 115 ms (200 MB) |

- A meta "rede + 10 ms" passa pela mediana. Antes desta etapa a digitação ficava 30 ms acima da rede (45 contra 14 a 18 ms).
- Reconexão a ~100 ms, depois que a rede volta: 0,6 s (queda de 4 s), 1,6 s (20 s) e 1,7 a 2,1 s (45 s, três vezes). Antes da correção, 45 s levavam 4,9 a 5,4 s. Meta: menos de 3 s.
- Queda no meio do turno, app fechado, dois clientes (vale a primeira resposta), daemon morto (no lugar do reboot) e atualização com turno vivo têm testes em `crates/lynx-server/tests/stdio.rs`.
- Não medido: abrir um projeto já visto em menos de 100 ms, um reboot de verdade, Codex e OpenCode, e a digitação no browser do host.
- Ainda não atende: um chat de projeto não aparece num segundo computador (a lista de conversas é de cada desktop; bots, terminais e a tela de máquinas aparecem), e o cartão respondido num computador continua visível no outro até o turno acabar.

### Achados que mudam o trabalho

- Browser no host precisa de: pacote ARM64 no CI e no manifesto, tela virtual (ou `--ozone-platform=headless`, não testado), bibliotecas do sistema e um perfil AppArmor para o sandbox (hoje roda sem).
- No `probe`, copiar e colar falha em ARM64 sob Xvfb e passa aqui. "profile B loads the isolation page" falha nas duas máquinas.
- Os bots dependem de `team`, `orchestration`, `workspace`, `persistence`, `browser` e `windows` do app. Levar bots ao host é levar também a Equipe e a orquestração; 44 arquivos fora de `bots/` os usam.

### Ainda sem validar

- Retomada de Claude, Codex e OpenCode depois de reboot (exige login no host).
- Cópia de contas e sobrevivência delas à renovação.
- Convivência de duas versões do serviço com sessões vivas (depende do serviço novo).
- Qualidade e banda das imagens do browser pela rede.

## 7. Plano de construção

Ordem por dependência. Tudo numa branch; só é lançado quando a seção 5 passar.

1. **Protocolo:** corpo binário, duas conexões, assinatura com `seq`, capacidades. Uma interface de host com implementação local e SSH.
2. **Serviço no host:** o daemon único, com bots, chats de projeto e workers de Claude, Codex e OpenCode, e histórico no host.
3. **Equipe e orquestração** num crate compartilhado; workers e ferramentas `lynx_*` no host.
4. **Bots** no host: conversas, memória, skills, MCP, gatilhos.
5. **Browser** no host: motor ARM64, imagem pela rede, entrada remota.
6. **UX:** adicionar máquina, contas, tela de máquinas, estado, portas.
7. **Falhas e carga** na Oracle: os critérios da seção 5.

### 7.1 Divisão com a branch de bots (acordo de 31/12/2026)

- A organização do `lynx-core` (`storage/`, `team/`, `orchestration/`, `chat/`, `bots/`) e o daemon são os da `feat/improve-bots`, já juntada aqui (até `f754b92`) sem passar pela `main`.
- Desta branch: corpo binário e conexão de volume (protocolo 8), motor ARM64, anexos remotos, chat de projeto dentro do daemon, browser no host, tela de máquinas e contas. O musl no CI é o da branch de bots (`zig`).
- `chat_host.rs` continua, agora dentro do daemon. Os workers do chat de projeto usam o mesmo `WorkerRuns` e `WorkerHost` dos bots.
- Depois: o que falta nos bots do host e os testes de falha e carga.

### 7.2 O que falta

- Bots do host: publicar review do GitHub e a fila para quando este computador está desligado (as contas conectadas passam por ele).
- Etapa 7: os testes de falha e de carga da seção 5.

## 8. Paridade entre bots locais e remotos (acordo de 01/01/2027)

Um bot num host faz tudo o que um local faz, e os dois conversam. Um backend só: o que um bot precisa vive no `lynx-core`, o app e o daemon rodam o mesmo código, e o app só encaminha pelo `@host` e desenha. Nada é reescrito no `lynx-server`: o que ele hoje duplica passa a vir do core.

Este computador é a ponte entre máquinas. Com ele desligado, o que um bot remoto pedir daqui (projeto local, bot local) fica na fila; o resto continua no host. Acesso de um bot remoto a um projeto local é liberado projeto a projeto, porque equivale a deixar o host executar comandos nesta máquina.

1. **Backend compartilhado**, uma fatia por área, cada uma com teste no host:
   - comandos em segundo plano (`bot_start_command`) e chaves por bot;
   - canais (entre bots do mesmo host);
   - workers do host na tela (ver e parar) e a aba Work;
   - Files, Connections (inclui o teste de servidor MCP), janela separada e pedidos no Inbox;
   - mover bot de qualquer motor; bot interno do Lynx; emulador e terminais quando o host os tiver.
2. **Ponte:** bot ↔ bot e canais entre máquinas; bot remoto em projeto local e bot local em projeto de host, e host ↔ host por aqui.
3. **Critério:** nenhuma seção ou ferramenta escondida por o bot ser de host.
