# Lynx

**Lynx** (`lynx-ide`) é um ADE (Agentic Development Environment) desktop: você conversa com agentes de código (Claude Code, Codex, OpenCode) e roda vários em paralelo, cada um no seu `git worktree` quando precisar, com terminais, estado, diff, PR e browser reunidos num lugar só.

Versão atual: ver o [CHANGELOG](CHANGELOG.md).

## O que faz

- **Worktrees como unidade de trabalho**: cada tarefa ganha um worktree com terminais, abas, diff e browser próprios. Projetos organizados em pastas, inclusive pastas vinculadas a um diretório do disco.
- **Conversa com o agente**: pelo protocolo de cada um, com os passos ao vivo, permissões no chat e `/plan` para só planejar. Workers de uma tarefa aparecem dentro da conversa.
- **Agentes com status**: trabalhando, precisa de você, concluído ou ocioso, detectados pelos hooks do próprio agente. Notificações do sistema e retomada de sessões encerradas.
- **Editor e Git**: explorador de arquivos, editor (CodeMirror), diff unificado/lado a lado, stage, commit (com mensagem gerada pelo CLI do agente), push, pull e amend.
- **Pull requests** via `gh`: criar, ver checks e logs, discussão, merge e limpeza do worktree depois do merge.
- **Browser embutido** (Chromium/CEF) que os agentes podem controlar por ferramentas `browser_*`.
- **Orquestração**: um agente ou bot coordena workers em outros worktrees.
- **Bots**: assistentes com memória, threads e canais, usando Claude Code, Codex ou OpenCode, com o login de cada um. O seletor lê os modelos disponíveis no provedor, e a coordenação de workers continua sujeita às permissões do bot.
- **Limites dos planos** de Claude e Codex no rodapé.
- **Atualização automática**.

## Documentação

Abra a ajuda pelo ícone de interrogação na barra lateral ou consulte os [guias em português](docs/pt/getting-started/installation.md) e [em inglês](docs/en/getting-started/installation.md). Agentes e bots podem listar os guias com `lynx_docs` e ler um deles com `{"locale":"pt","slug":"agents/team"}`.

O repositório lynx-ide-web serve a documentação em `/docs` e `/en/docs`, o GitHub Broker, as atualizações e os downloads. Para preparar os guias localmente, execute `bun install --frozen-lockfile` em `scripts/distribution` e `bun scripts/distribution/docs.mjs` na raiz. A publicação usa a variável `CLOUDFLARE_ACCOUNT_ID` e o secret `CLOUDFLARE_DOCS_TOKEN` com escrita no bucket `lynx-docs`.

## Download

Instaladores são publicados pelo CI a cada release (tag `v*`) em `lynx.zdearo.dev/downloads`:

| Sistema     | Formatos                    |
| ----------- | --------------------------- |
| Linux x64   | `.AppImage`, `.deb`, `.rpm` |
| Windows x64 | `.exe` (NSIS), `.msi`       |
| macOS       | ainda não                   |

O app se atualiza sozinho (Configurações → Updates). No Linux, só o AppImage se autoatualiza; `.deb` e `.rpm` ficam com o gerenciador de pacotes.

O motor do browser (~140 MB) não vem no instalador: é baixado de dentro do app na primeira vez (Configurações → Browser).

### Requisitos em tempo de uso

- `git` 2.25+
- Pelo menos um agente no `PATH`: `claude`, `codex`, `opencode` ou `omp`
- `gh` logado, para as funções de pull request (opcional)

## Desenvolvimento remoto por SSH

O Lynx fica no notebook; os comandos, os arquivos e o Git trabalham no host SSH escolhido. O host Linux pode rodar sem interface gráfica.

1. No host, instale OpenSSH Server. No notebook, configure um alias OpenSSH, verifique a chave do servidor e confirme que `ssh <alias>` funciona. O Lynx usa o OpenSSH existente, sem armazenar senhas ou encaminhar chaves.
2. Em **Remote → Add host**, informe o alias e continue para **Prepare host**. O Lynx verifica SSH, Git 2.25+, Python 3.9+ e tmux 3.3+, incluindo uma sessão de teste privada. O Lynx identifica APT (Debian e família), DNF/YUM (Fedora/RHEL), Pacman (Arch), Zypper (openSUSE) ou APK (Alpine). **Install required tools** instala apenas o que foi aprovado. Se precisar de senha, **Install with sudo** abre um terminal SSH temporário; a senha fica a cargo do prompt do sudo, sem ser armazenada pelo app. Sem permissão de administrador ou gerenciador reconhecido, instale no host e use **Check again**. No Arch, o Lynx não sincroniza índices sozinho nem atualiza o sistema inteiro. Em hosts já cadastrados, abra **Prepare host** no menu de ações. Ferramentas do projeto e credenciais Git continuam a cargo do usuário. **Terminal → Connect** abre a home do usuário remoto e **Previews** encaminha portas, sem precisar de um projeto.
3. Em **Projects → Add project**, escolha **Open from a remote host** para registrar um checkout existente pelo caminho absoluto, ou **Clone on a remote host** para preparar um repositório publicado a partir de uma URL Git HTTPS/SSH. Use **Files**, **Changes** e **Terminal** na área de trabalho. O ícone SSH na linha do worktree identifica o host; não existe uma tela separada para trabalhar nele.
4. No projeto local, abra **New worktree**, escolha o host em **Run on** e selecione uma base publicada. O Lynx usa o `origin` do projeto e prepara ou reaproveita um clone gerenciado no host. Você pode continuar navegando enquanto o item aparece como **Preparing**; quando ficar pronto, abra pela própria lista. O Lynx não envia arquivos, não faz push e não substitui uma base local inédita por outra silenciosamente.
5. Rode o servidor em `127.0.0.1` no host. Em **Remote → Previews → Forward port**, informe a porta. Cada host ganha um endereço local distinto, mesmo que todos usem 5173; nenhum túnel fica publicado na rede. **Abrir no Lynx** usa o browser embutido; a seta ao lado oferece a abertura no browser externo. **Active** indica túnel SSH aberto, não servidor web saudável. Se o SSH cair, reconecte na própria prévia: ela conserva o endereço e a aba enquanto o túnel existir. Os demais hosts continuam independentes.

O clone gerenciado usa o acesso Git do usuário no host. Para origens privadas por SSH, configure a chave e a confiança no servidor Git nesse host. O Lynx não envia senhas, tokens de provedor ou a chave privada do notebook.

- **Team:** shells, agentes e workers do bot executam no worktree SSH. Instale e conecte os CLIs no host com a mesma conta usada pelo SSH. Um único canal SSH de eventos por host entrega status, pedidos de aprovação e relatórios dos workers sem abrir outra porta. A fila no host guarda eventos ainda não confirmados e os reenvia se o SSH cair, sem reiniciar a tarefa.
- **Git e PR:** use os painéis normais para commit, fetch, push e pull. Para PRs, configure um origin direto em `github.com` e faça login com `gh` no host. O painel usa a branch do próprio repositório; PRs entre forks e GitHub Enterprise não são cobertos. Amend publicado, push com reescrita e merge exigem ação explícita. Rascunho por IA, descarte e limpeza automática do worktree ainda não estão disponíveis no painel SSH.
- **Retomar:** o processo do worktree fica numa sessão `tmux` privada no host. Ao perder a conexão ou reabrir o app, reconecte à mesma sessão sem reenviar comando ou prompt. **Close terminal** encerra a sessão; fechar só o app não a encerra. Feche os terminais SSH antes de remover o atalho do worktree.
- **Previews:** o túnel encaminha TCP, HTTP e WebSocket. URLs absolutas e portas anunciadas pelo servidor de desenvolvimento precisam apontar para a origem local do preview.

Não há sincronização automática das alterações locais nem movimentação de processos vivos entre hosts.

### Ícones dos projetos e hosts

No menu `⋯` de um projeto ou host, escolha **Change icon…**. A prévia mostra o recorte quadrado antes de salvar. O Lynx aceita PNG, JPG e WebP de até 5 MB e 4.096 px por lado. A miniatura fica no perfil local, sem modificar o repositório nem enviar a imagem ao host. **Use default** restaura o ícone original.

A versão que introduz os ícones atualiza o banco local na primeira abertura. Para testar sem alterar seu perfil principal, use um perfil isolado. Se precisar voltar a uma versão anterior, use uma cópia do perfil feita antes da atualização; o binário antigo não abre um banco já migrado.

## Build a partir do código

### Pré-requisitos

- [Bun](https://bun.sh)
- Rust estável (fixado em `rust-toolchain.toml`, com `rustfmt` e `clippy`)
- Dependências do Tauri v2 para o sistema: <https://v2.tauri.app/start/prerequisites/>
  - Linux: GTK 3 e WebKitGTK 4.1
  - Windows: WebView2 e Build Tools do MSVC

### Rodar em desenvolvimento

```bash
bun install
bun run tauri dev
```

Build de debug usa dados separados (`~/.lynx-dev/<branch>`), nunca os do app instalado.

Para ver só a interface no navegador, com backend simulado: `bun run dev` e abra a URL com `?mock=full` (ou `?mock=empty`).

### Gerar o pacote

```bash
bun run tauri build              # instaladores em src-tauri/target/release/bundle/
bun run tauri build --no-bundle  # só o binário
```

Com `createUpdaterArtifacts` ligado, o build exige `TAURI_SIGNING_PRIVATE_KEY` no ambiente. O instalador do Windows é gerado no CI (`.github/workflows/build.yml`).

### Motor do browser (desenvolvimento)

```bash
bun run browser:engine            # monta engine/current para desenvolvimento
bun run browser:engine -- --bundle  # gera o pacote distribuível
```

## Comandos

| Comando                  | O que faz                                                |
| ------------------------ | -------------------------------------------------------- |
| `bun run check`          | typecheck, ESLint, Prettier e Vitest                     |
| `bun run rust:check`     | `cargo fmt --check` e `clippy -D warnings`               |
| `bun run rust:test`      | testes do backend (inclui sincronia dos bindings)        |
| `bun run bindings`       | regenera `src/bindings.ts` a partir do Rust              |
| `bun run e2e`            | testes de interface no Chrome headless (inclui axe WCAG) |
| `bun run bench <rótulo>` | benchmarks de backend e frontend                         |
| `bun run format`         | formata com Prettier                                     |

## Criar bot pelo terminal

Use o executável do Lynx, inclusive fora de um terminal do app e sem deixar a janela aberta:

```bash
lynx-ide bot create --name "Revisor de PR" --instructions revisor.md --provider claude
```

Se o executável não estiver no PATH, passe o caminho para ele ou para o AppImage. Use `--instructions -` para enviar o Markdown pelo stdin. O provedor é opcional (`claude` por padrão; também aceita `chatgpt` e `opencode`). Com `--model ID`, o ID fica salvo sem consultar o provedor; sem a opção, vale a seleção padrão do Lynx para aquele provedor.

A CLI devolve o bot criado em JSON, com o ID. O bot fica disponível na lista Bots ao abri-la, no mesmo perfil do Lynx (ou no perfil indicado por `LYNX_HOME`). Ele não recebe acesso a projetos nem começa a rodar.

## Área de Bots

A sidebar de um bot reúne **Activity**, **Files**, **Tools** e **Connections**. O chat permanece aberto enquanto você navega entre elas.

- **Activity**: acompanhe pedidos, workers e entregas de integrações. As tarefas de código abrem no Team da worktree onde o worker executa, inclusive quando ela está em outro projeto ou host.
- **Files**: revise as instruções e a memória do bot, edite os tópicos e abra relatórios Markdown. Essa pasta pertence ao bot, não ao projeto. Credenciais, histórico interno e arquivos de configuração não aparecem no painel.
- **Tools**: adicione servidores MCP por URL, comando ou JSON, teste a conexão e revise uma skill antes de instalá-la. A interface mostra as permissões e as condições de execução. As regras antigas de comandos continuam disponíveis em **Advanced permissions**.
- **Connections**: receba avisos de falha de CI do GitHub e webhooks assinados. As conexões nascem pausadas, precisam passar pelo teste local da entrega e têm histórico. O receptor HTTP roda só em `127.0.0.1` dentro do próprio Lynx; publicar a rota por túnel ou proxy HTTPS seu é sua responsabilidade.

O **projeto padrão** é opcional e serve como contexto. Selecioná-lo não dá acesso ao código nem troca o destino de uma tarefa já atribuída.

**Worktree only** requer isolamento fornecido pelo ambiente de execução. A pasta de uma worktree não é uma caixa de isolamento por si só. Quando a máquina não oferece suporte à execução isolada, o Lynx não recorre sozinho a acesso amplo. Permitir acesso a um host expõe o que a conta do sistema naquele host já pode ler ou alterar, e não se estende a outros hosts. O isolamento de comandos também não se aplica a servidores MCP que você instalou separadamente; testar um servidor por comando inicia o programa configurado.

## Stack

Tauri 2 · Rust (edition 2024) · React 19 · TypeScript · Vite · Tailwind 4 · shadcn/ui · xterm.js · CodeMirror 6 · SQLite · CEF.

## Estrutura

```
src/             frontend React (UI, stores, textos em ui-copy/)
src-tauri/       backend Rust (processos, PTYs, Git, persistência, IPC)
  crates/        browser-protocol, browser-host, pty-daemon
docs/            guias em português e inglês para a web, a ajuda offline e lynx_docs
e2e/             testes de interface e benchmarks
scripts/         build, publicação e validação dos guias e das releases
```

## Configuração e dados

- Preferências: `~/.lynx/config.json` (editável à mão; `LYNX_HOME` troca a pasta).
- Estado do app: `app.db` (SQLite) na pasta de dados do sistema.
- Logs: `~/.lynx/logs/lynx.log`.

### Diagnóstico de desempenho ao vivo

Em **Settings → Advanced → Performance capture**, ative **Enable performance
capture**. Isso habilita o controle à direita no rodapé, sem iniciar uma
gravação automaticamente. Durante uma gravação, **Copy live connection** nas
configurações copia um comando para acompanhar as métricas no terminal. Use no
mesmo computador e compartilhe apenas com o agente que vai diagnosticar.

O endpoint local SSE `GET /v1/live` usa `127.0.0.1`, uma porta temporária e um
token Bearer da gravação. Não grave o comando em arquivos ou logs. Parar a
captura ou desativar a opção derruba as conexões; uma nova gravação gera outro
token. O servidor é só leitura e não expõe conversas, arquivos ou IDs de
sessões. Ele envia a última amostra agregada aproximadamente a cada dois
segundos (as métricas dos workers são medidas com menor frequência). Um
cliente lento perde amostras antigas, em vez de atrasar o app.

## Licença

Lynx é licenciado sob a [AGPL-3.0-only](./LICENSE). Veja também o [NOTICE](./NOTICE) (atribuição e licenças de terceiros) e a seção [Contribuir](#contribuir).

Lynx não é afiliado à Anthropic, à OpenAI nem aos projetos cujas logos aparecem no app (Claude, Codex, OpenCode e oh-my-pi). As logos só identificam cada agente e pertencem aos seus donos.

## Contribuir

- Bugs e pedidos de recurso: abra uma issue. Mudanças grandes: converse numa issue antes de escrever o código.
- Vulnerabilidades: não abra issue pública. Veja [SECURITY.md](./SECURITY.md).
- Antes do PR, rode `bun run check` (frontend), `bun run rust:check` e `bun run rust:test` (backend). Detalhes em [AGENTS.md](./AGENTS.md).
- Commits e títulos de PR seguem [Conventional Commits](https://www.conventionalcommits.org), em inglês, como o código.
- Sua contribuição entra sob a AGPL-3.0-only ("inbound = outbound"): você mantém o copyright do que escreve. Não há CLA nem DCO.
- Envie só código seu, ou código sob MIT, BSD, ISC, Apache-2.0 ou MPL-2.0, com os avisos originais. Nunca GPL, AGPL, sem licença ou proprietário.
- Código feito com IA é aceito; você responde pela origem dele.

## Documentação

- [AGENTS.md](./AGENTS.md): arquitetura e convenções em detalhe.
- [PRODUCT.md](./PRODUCT.md): produto e público.
- [TODO.md](./TODO.md): fases e tarefas.
- [NOTICE](./NOTICE): copyright, atribuição e licenças de terceiros.
- [THIRD_PARTY_LICENSES.md](./THIRD_PARTY_LICENSES.md): licença de cada dependência npm e Cargo, gerada.
