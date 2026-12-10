# Lynx

**Lynx** (`lynx-ide`) é um ADE (Agentic Development Environment) desktop: roda vários agentes de código em paralelo (Claude Code, Codex, OpenCode, OMP), cada um isolado no seu próprio `git worktree`, com terminais, estado, diff, PR e browser reunidos num lugar só.

Versão atual: **0.4.0**.

## O que faz

- **Worktrees como unidade de trabalho**: cada tarefa ganha um worktree com terminais, abas, diff e browser próprios. Projetos organizados em pastas, inclusive pastas vinculadas a um diretório do disco.
- **Agentes com status**: trabalhando, precisa de você, concluído ou ocioso, detectados por hooks do agente e pela saída do terminal. Notificações do sistema e retomada de sessões encerradas.
- **Editor e Git**: explorador de arquivos, editor (CodeMirror), diff unificado/lado a lado, stage, commit (com mensagem gerada pelo CLI do agente), push, pull e amend.
- **Pull requests** via `gh`: criar, ver checks e logs, discussão, merge e limpeza do worktree depois do merge.
- **Browser embutido** (Chromium/CEF) que os agentes podem controlar por ferramentas `browser_*`.
- **Orquestração**: um agente ou bot coordena workers em outros worktrees.
- **Bots**: assistentes com memória, threads e canais, usando Claude Code ou a conta ChatGPT conectada ao Lynx. O seletor lê os modelos disponíveis no provedor, e a coordenação de workers continua sujeita às permissões do bot.
- **Limites dos planos** de Claude e Codex no rodapé.
- **Atualização automática**.

## Download

Instaladores são publicados pelo CI a cada release (tag `v*`) em `downloads.zdearo.dev`:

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

Use **Remote** para conectar o Lynx a uma máquina que já tem seu repositório. O app continua no seu computador; arquivos, Git e comandos rodam no host escolhido.

1. No host Linux, instale OpenSSH Server, Git 2.25+, Python 3.9+ e, para o terminal persistente, `tmux`. Também instale as ferramentas do projeto que vai rodar lá.
2. Configure um alias no OpenSSH do seu computador, verifique a chave do servidor e confirme que `ssh <alias>` conecta. O Lynx usa o cliente OpenSSH já configurado, sem cadastrar senhas ou copiar chaves.
3. Em **Remote → Add host**, preencha o alias. Selecione o host e abra o caminho absoluto de um checkout Git existente. **Files** permite editar texto; **Git** mostra alterações e diffs e permite criar ou abrir worktrees desse repositório.
4. Em **Terminal**, rode o build, teste ou servidor no host. Desconectar o shell encerra o transporte, não a sessão `tmux`. Reconectar ao mesmo checkout retoma a sessão se o host e o `tmux` ainda estiverem ativos.
5. Com o servidor ouvindo em `127.0.0.1` no host, abra **Previews → Forward port** e informe a porta. O Lynx cria um endereço local diferente para cada host, mesmo que todos usem a porta 5173. Abra no browser integrado (se habilitado) ou no padrão. O túnel não publica porta na rede nem envia tráfego a um serviço intermediário.

**Active** indica que o túnel SSH está aberto, não que o servidor web já iniciou. Se um host cair, use **Retry tunnel** nele; os demais continuam independentes. Na primeira versão, o workspace remoto é separado de Projects e Team: não move bots ou worktrees locais para outro host automaticamente. O túnel encaminha TCP/HTTP/WebSocket, mas assumirá a configuração do seu servidor (por exemplo, URLs absolutas ou HMR configurado para uma porta diferente precisam apontar para a origem do preview).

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

Se o executável não estiver no PATH, passe o caminho para ele ou para o AppImage. Use `--instructions -` para enviar o Markdown pelo stdin. O provedor é opcional (`claude` por padrão; também aceita `chatgpt`). Com `--model ID`, o ID fica salvo sem consultar o provedor; sem a opção, vale a seleção padrão do Lynx para aquele provedor.

A CLI devolve o bot criado em JSON, com o ID. O bot fica disponível na lista Bots ao abri-la, no mesmo perfil do Lynx (ou no perfil indicado por `LYNX_HOME`). Ele não recebe acesso a projetos nem começa a rodar.

## Stack

Tauri 2 · Rust (edition 2024) · React 19 · TypeScript · Vite · Tailwind 4 · shadcn/ui · xterm.js · CodeMirror 6 · SQLite · CEF.

## Estrutura

```
src/             frontend React (UI, stores, textos em ui-copy/)
src-tauri/       backend Rust (processos, PTYs, Git, persistência, IPC)
  crates/        browser-protocol, browser-host, pty-daemon
services/        update-worker (Cloudflare Worker de atualizações)
e2e/             testes de interface e benchmarks
scripts/         build e publicação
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
