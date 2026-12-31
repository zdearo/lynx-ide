# AGENTS.md

Contexto do projeto para agentes de IA (Claude Code, Codex e similares) que trabalham aqui. Leia antes de mexer no código. As tarefas e a ordem de execução estão em [TODO.md](./TODO.md).

## Guias por área

Antes de mexer numa área, **leia o guia dela**: as regras e as armadilhas estão lá, não aqui. Mudou o comportamento, atualize o guia junto.

- [docs/agents/structure.md](./docs/agents/structure.md): pastas do frontend e do backend, sidebar, área de trabalho, Files, editor, Changes, janelas.
- [docs/agents/interface.md](./docs/agents/interface.md): faixa do topo, rodapé, Settings, logos, licenças, sessão e membro, WebGL.
- [docs/agents/config.md](./docs/agents/config.md): `config.json`, criar um ajuste, temas, modo de lançamento.
- [docs/agents/bots.md](./docs/agents/bots.md): bots, canais, memória, avatar, bot do Lynx, bots no host.
- [docs/agents/chat.md](./docs/agents/chat.md): conversa, protocolos dos agentes, fila, histórico, sidebar de sessões, bots no núcleo.
- [docs/agents/agents.md](./docs/agents/agents.md): hooks, status, retomada, Fix with AI, notificações.
- [docs/agents/orchestration.md](./docs/agents/orchestration.md): Equipe, workers, ferramentas `lynx_*`.
- [docs/agents/browser.md](./docs/agents/browser.md): CEF, motor, ferramentas `browser_*`, CLI e skill `lynx`.
- [docs/agents/terminals.md](./docs/agents/terminals.md): PTY, xterm, replay, daemon, ambiente do AppImage.
- [docs/agents/remote.md](./docs/agents/remote.md): SSH, `lynx-server`, previews.
- [docs/agents/git.md](./docs/agents/git.md): `changes/`, `pull_request/`.
- [docs/agents/files.md](./docs/agents/files.md): explorador, vigia de arquivos, pastas vinculadas.
- [docs/agents/usage.md](./docs/agents/usage.md): `usage/`, rodapé de limites.
- [docs/agents/performance.md](./docs/agents/performance.md): leia antes de otimizar qualquer coisa.
- [docs/agents/releases.md](./docs/agents/releases.md): lançar versão, updater, publicação.

## O projeto

**Lynx** (nome técnico: `lynx-ide`, ver `PRODUCT.md`) é um ADE (Agentic Development Environment) desktop. Ele roda vários agentes de código em paralelo (Claude Code, Codex, OpenCode e outros CLIs), cada um isolado no seu próprio `git worktree`, com terminais, estado e revisão reunidos num lugar só.

O foco atual é o **núcleo**: worktrees, terminais de agentes e estado básico. Revisão de diff, integrações (GitHub, Linear, Jira), orquestração e CLI própria entram depois, nas fases do TODO.

## Direção do produto

Decisões do dono do projeto. Valem para todo trabalho novo; mude só se ele pedir.

- **A conversa é a tela principal.** O canvas saiu e não volta. Terminais, arquivos, diff, PR, notas, browser e emulador ficam na área de trabalho, à direita dela. A referência de UI e UX é o OpenCode desktop.
- **Agnóstico ao agente e por protocolo.** O chat fala com o agente pelo protocolo dele, com implementação própria em Rust, sem adaptador npm. Delegação é pelos workers do Lynx, não pelos subagents nativos.
- **Comportamento certo por padrão, sem opção.** Antes de criar uma chave ou um seletor, pergunte se o comportamento pode ser fixo (um worker vive por uma tarefa; o modo vem da configuração e `/plan` é um comando).
- **Home e Inbox.** A Home é onde se trabalha; o Inbox junta o que espera decisão. Perguntas, permissões e cartões dos bots e dos workers entram no Inbox; relatórios de workers e checks de PR ficam para depois.
- O que o Lynx injeta no contexto de um agente soma aos arquivos do usuário, sem substituí-los, e o agente responde no idioma da pessoa.

## Stack

- **Desktop:** Tauri v2
- **Backend:** Rust (comandos Tauri, processos, PTYs, chamadas ao Git)
- **Frontend:** React + TypeScript + Vite
- **UI:** Tailwind CSS + shadcn/ui (primitivos em `src/components/ui/`)
- **Terminal:** xterm.js
- **Plataformas:** Linux (ambiente atual), macOS e Windows

Versões atuais: Tauri 2.12, tauri-specta 2.0.0-rc.25, React 19, Vite 8, TypeScript 6, Tailwind 4, shadcn (preset Nova, base Radix) e ícones Phosphor, Rust stable 1.99 (edition 2024).

## Estrutura

- `src/`: frontend React. Primitivos shadcn em `src/components/ui/`; `@/` aponta para `src/`; textos em `ui-copy/`; backend simulado em `dev/mock-tauri.ts`.
- `src-tauri/`: backend Rust do app. `crates/lynx-core` guarda o que roda sem Tauri (o `lynx-server` também o usa).
- `src/bindings.ts`: contrato IPC gerado pelo Rust.
- `src-tauri/capabilities/`: permissões do Tauri por janela. Adicione só o que o código usa.

## Princípios de arquitetura

1. **O worktree é a unidade de trabalho de projeto.** Terminais, abas de terminal, layout e diff pertencem a um worktree. O navegador pertence a quem pediu a página (o worktree de quem lançou a sessão, a própria pessoa ou, depois, um bot), não ao lugar onde o agente roda.
2. **O backend Rust é dono dos processos e do estado.** PTYs, worktrees e persistência ficam no Rust. O React renderiza e envia comandos pelo IPC do Tauri. Assim a mesma lógica pode servir depois a uma CLI e a um companion mobile.
3. **Agnóstico ao agente.** Trabalhando, ocioso e encerrado vêm dos hooks do próprio agente, sem saber qual agente roda; sem hook o estado é desconhecido. "Precisa de você" vem de hooks do próprio agente, e por isso fica na Fase 1b (agentes), depois da Fase 1. O estado dos agentes nunca depende de API proprietária de um provedor. Já o cérebro do bot é o próprio Lynx, que fala com os provedores por um adaptador por provedor (ver Bots); as CLIs entram só como workers nos worktrees.
4. **Git pelo binário do usuário.** Operações de worktree e branch chamam o `git` instalado via subprocesso. Assim valem a config, os hooks e as credenciais do próprio usuário. Baseline: Git 2.25.
5. **Multiplataforma desde o início.** Monte caminhos com `PathBuf` e `Path::join`, nunca com `/` ou `\` fixos. Atalhos de teclado usam `Cmd` no macOS e `Ctrl` nos demais.
6. **Escopo enxuto.** Não adiante funções de fases posteriores dentro do núcleo.

## Interface

A direção visual é a do OpenCode desktop: escura, em blocos, sem contorno, com a conversa no centro, sessões à esquerda e a área de trabalho à direita. Priorize estados legíveis e navegação por teclado (ver `PRODUCT.md`). As diretrizes de cada tela ficam em `.impeccable/surfaces/`.

- **Pouco texto.** Sem título, aviso, dica, atalho ou ícone de marcado que a pessoa não precise para decidir.
- **Seletor mostra o que está em uso.** Sem opção "default": o botão diz o modelo e o effort.
- **Menus.** O segundo nível é um submenu ao passar o mouse, não um modal; o clique direito abre o mesmo que o `⋯`, e o `⋯` só abre no clique.
- **Tudo entra e sai animado**, curto (200–300 ms) e desligado com `motion-reduce`: sidebars, área de trabalho, blocos e linhas da conversa. A animação não pode espremer o conteúdo nem redimensionar terminal a cada quadro.
- **O que precisa de espaço vai para a área de trabalho**, nunca cobre a janela inteira. A conversa mantém a largura; quem cresce ou encolhe é a área.
- **Na conversa o que o agente faz fica sempre visível**: o passo em andamento aparece, passos seguidos viram um bloco só minimizado, os workers aparecem no meio dela e o texto usa a largura toda da coluna.
- **Listas não fazem esperar**: mostre o que já se sabe (cache) e atualize por trás.

- Todo texto visível vem de `ui-copy/`. Não escreva strings soltas em componentes.
- Cores e tamanhos vêm dos tokens de `src/index.css`: `bg-live` (terminal rodando), `text-agent` (glifos de agente), `text-ui` (13px, nome do worktree), `text-nested` (12px, linhas aninhadas) e `text-meta` (12px, idade). Nada de valores fixos. Tamanho de fonte novo precisa ser declarado em `src/index.css` e também em `src/lib/utils.ts` (o `cn` lê `text-*` sem isso como cor e descarta a classe quando uma cor vem depois). A única exceção é o tema do xterm, que desenha em canvas e não lê tokens oklch.
- **Janela em blocos.** O fundo é `bg-frame`. Painel da view, área central e área de trabalho são blocos (`surface-block`: `rounded-lg`, sem borda) com `gap-1.5` entre si. Faixa do topo, barra de atividades e rodapé ficam soltos no `bg-frame`, sem borda. Painéis laterais usam `bg-sidebar`; o centro, `bg-background`. A seleção de worktree usa `bg-card`.
- **Escala da janela.** A raiz usa `font-size: calc(100% * 14 / 13)` (a proporção do OpenCode): os tamanhos abaixo são os de desenho e aparecem ~8% maiores. Largura ou altura nova vai em rem; pixel fixo não escala.
- **Uma escala só.** Controle (botão, campo, select, aba, botão de ícone): 28 px, ícone de 16, texto de 13 (`text-ui`; `text-sm` vale o mesmo). Texto secundário: 12 (`text-meta`, `text-nested`). 24 px (`icon-xs`, `xs`) só dentro de linha de lista, e nada clicável abaixo disso. O tamanho vem do primitivo: não passe `h-*` ou `size-*` solto num controle.
- **Abas e filtros** têm um só estilo, pílula preenchida (`FilterStrip`, `SegmentedControl`, `Tabs` padrão). Não use aba sublinhada.
- **Respiro.** `gap-1` entre botões de ícone, `gap-2` entre controles, `px-3` nas laterais de um bloco. Linhas de lista e de árvore têm 28 px.
- **Sem contorno.** Cartão, campo, botão, seleção, menu, popover e bloco se distinguem pelo preenchimento (`bg-muted`, `bg-card`, `bg-sidebar`) e, nos que flutuam, pela sombra, nunca por `border` nem `ring`. Selecionado é preenchido e suave, não contornado. Cartão usa `bg-muted/40`. Restam: anel de foco, borda tracejada de área vazia ou de soltar, bolinhas de estado e erro (`border-destructive`). Sem divisória sob header.
- Raios em três passos: `rounded-md` para controles e linhas (botão, campo, aba, item de lista), `rounded-lg` para superfícies (cartão, diálogo, menu) e `rounded-sm` para marcas e chips. `rounded-full` só em bolinha e avatar. Não use `rounded-xl`, `rounded` puro nem valor fixo.
- O estado nunca depende só de cor: ponto cheio significa que há terminal rodando, ponto vazado que não há.
- Atalhos: Cmd no macOS e, nos demais, Ctrl+Shift para as letras que o shell usa (T/W/N/B) e Ctrl puro para as outras (configurações: Cmd/Ctrl+`,`). Eles são capturados na fase de captura da janela, antes do terminal.
- Ícones: `@phosphor-icons/react` (MIT), sempre com o sufixo `Icon` (`ArrowUpIcon`; sem o sufixo colide com `Map`, `File`, `Link`). O tamanho padrão é 16 px e o peso padrão é `regular` (traço), definidos no `IconContext` em `main.tsx`. Os ícones de tipo de arquivo na árvore mantêm o peso `fill`. Marcadores de estado mantêm o preenchimento quando ele representa um estado. Espelhado: `mirrored`. Tipo de um ícone passado como dado: `IconComponent` (`components/icons/icon-component.ts`). Não use Nucleo: a licença limita a 100 ícones em repositório público.
- Toda ação por ícone usa `TooltipIconButton` (nome acessível e dica). Listas dentro de `ScrollArea` já têm `[&>div]:block!` para truncar com reticências.
- Para conferir o visual, rode o Vite e abra `?mock=full` num Chrome headless. Não capture a tela do monitor: a captura pode pegar outras janelas do usuário. Várias sessões do `bun run e2e` (`e2e/ui-smoke.mjs`) ainda dirigem a interface antiga (projetos, worktrees, browsers e preview remoto; as de bots e conexões do GitHub já seguem a nova): não o rode inteiro sem o dono pedir.

## Persistência

O estado do app fica em SQLite (`rusqlite` com SQLite embutido), no arquivo `app.db` do diretório de dados. A conexão, as migrações e as tabelas do chat ficam em `lynx-core` (`storage/`, `Database`), atrás da feature `storage`, que o app e o `lynx-server` ligam. As demais tabelas ficam em `src-tauri/src/persistence/`, onde `AppDatabase` envolve o `Database` e faz `Deref` para ele.

- Mudança de schema é uma nova entrada no fim de `MIGRATIONS` em `storage/schema_migrations.rs` do `lynx-core`. Nunca edite uma migração já lançada.
- Um banco criado por versão mais nova é recusado sem alteração; um arquivo que não é SQLite é guardado como `app.db.corrupt-<timestamp>`.
- O Git continua sendo a fonte da verdade sobre worktrees: o banco só guarda o que o Git não sabe (repos abertos, base ref de cada worktree).
- Workspaces e grupos reutilizam a tabela `folders` e `repos.folder_id`. O serviço só permite criar grupos diretamente no workspace. A hierarquia antiga continua armazenada para preservar IDs e vínculos; a sidebar achata o que estiver abaixo dos grupos. Excluir uma pasta promove os filhos na estrutura original, sem tocar no disco.

## Documentação pública

Ao alterar comportamento visível ao usuário, atualize no mesmo PR os guias correspondentes em `docs/pt` e `docs/en`. Use o mesmo slug e ordem nos dois idiomas, frontmatter YAML com title, description, order e icon, H1 e links relativos .md. Coloque imagens em docs/assets. Valide com `(cd scripts/distribution && bun install --frozen-lockfile) && bun scripts/distribution/docs.mjs`. O desktop e a ferramenta lynx_docs incorporam os guias offline. A Action Documentation publica latest no bucket separado lynx-docs. O build arquiva a documentação de cada release. O Worker, broker e site estão no repositório lynx-ide-web.

## Convenções

- **Idioma:** documentação e comunicação com o dono do projeto em português (pt-BR). Código, identificadores, nomes de arquivo, logs e mensagens de commit em inglês.
- **Nomes:** não use `helpers`, `utils`, `common`, `misc` nem `shared-stuff`. Nomeie pelo conceito que o arquivo contém, por exemplo `worktree_manager.rs` ou `terminal_session.rs`. Se o nome genérico parecer necessário, o arquivo provavelmente tem responsabilidades demais e deve ser dividido.
- **Comentários:** curtos, uma linha quando possível, só para o porquê não óbvio.
- **Rust:**
  - `cargo fmt` e `cargo clippy -- -D warnings` limpos.
  - Erros tipados com `thiserror`.
  - Sem `unwrap()` nem `expect()` fora de testes e da inicialização.
  - Comandos Tauri são finos: validam a entrada e delegam ao módulo de domínio.
- **Frontend:**
  - Antes de criar um componente, verifique se o shadcn já cobre o caso.
  - Cores, raios e espaçamentos vêm dos tokens do tema (variáveis CSS), não de valores fixos.
- **Contrato IPC:** os tipos de comandos e eventos são definidos só no Rust (`tauri-specta`) e o TypeScript é gerado em `src/bindings.ts`. Nunca edite esse arquivo à mão e não chame `invoke("...")` direto: use `commands.*` de `@/bindings`. Para criar um comando: derive `serde::Serialize` e `specta::Type` nos tipos, anote a função com `#[tauri::command]` e `#[specta::specta]`, registre em `src-tauri/src/ipc.rs` (`collect_commands!`) e rode `bun run bindings`. O teste `committed_bindings_match_rust_contract` falha se o arquivo ficar desatualizado. As versões de `specta` e `tauri-specta` estão fixadas com `=` porque ainda são release candidates: atualize-as juntas e deliberadamente.
- **Testes:** a lógica de Git é testada com repositórios temporários criados dentro do próprio teste (crate `tempfile`).
- **Log:** `log::info!` e `log::error!` gravam em `LYNX_HOME/logs/lynx.log` (`app_log.rs`; nível info para cima; ao passar de 5 MB, o arquivo vira `lynx.1.log` na próxima abertura). Use o log para o que a tela não deve mostrar, como a resposta completa de um erro do provedor. Nunca logue token, código de autorização nem verificador.
- **Commits:** só quando o dono do projeto pedir, o mesmo para push, PR e versão. Nunca ponha atribuição de IA (`Co-Authored-By`, "Generated with…") em commit, PR ou qualquer texto de git. Ao fazer um trabalho em etapas, são commits na mesma branch, não um PR por etapa.

## Como trabalhar aqui

- Verificação proporcional à mudança: rode o que ela pode quebrar e não repita o que já passou e não foi tocado. Diga o que não foi verificado.
- `bun run tauri dev` roda quando o dono pedir (ele testa na janela real). O hot reload cobre o frontend, e o Rust recompila sozinho.
- Quando ele apontar uma referência (app, imagem, vídeo, código do OpenCode), olhe a referência antes de desenhar: vídeo vira quadros com `ffmpeg`.

## Verificação local

- Os testes e2e (`bun run e2e` e o fixture de `e2e/remote`) não precisam rodar localmente para toda mudança: são pesados e demorados.
- Basta testar o que foi implementado e o que a mudança afeta: os testes dessas partes, `bun run check` no frontend e `bun run rust:check` / `rust:test` no backend. Na interface, confira as telas afetadas no backend simulado (`?mock=`).
- Mudou um comportamento que o e2e cobre? Atualize o teste junto, mesmo sem rodá-lo.

## Estado atual

- Versões publicadas pelo canal estável (ver `CHANGELOG.md`), com pacotes de Linux e Windows. A tela principal é a conversa; o canvas saiu.
- Pendências conhecidas: parte das sessões do e2e ainda dirige a interface antiga; o caminho do Windows é conferido só pelo CI; o backend da Equipe continua (orquestração e notas), sem tela de membros: onde este arquivo fala em "cartão" ou "Team" de membros, a tela não existe mais.
- Ambiente de desenvolvimento: Arch Linux (Hyprland), Node 24 e Bun. O Rust padrão da máquina é nightly, mas o projeto usa a estável via `rust-toolchain.toml`. As bibliotecas GTK e WebKit 4.1 já estão instaladas.

## Comandos

Gerenciador de pacotes: Bun (`bun install`, lockfile `bun.lock`).

- `bun run tauri dev`: sobe o Vite e o app desktop com hot reload.
- `bun run tauri build`: gera o pacote de release. `bun run tauri build --no-bundle` só compila o binário.
- Build para Linux e Windows: `bun run tauri build` gera `.deb`, `.rpm` e `.AppImage` no Linux (em `src-tauri/target/release/bundle/`). O Windows (`.exe` NSIS e `.msi`) é gerado no CI, `.github/workflows/build.yml` (disparo manual ou tag `v*`), que também roda `check`, `rust:check` e `rust:test` nos dois sistemas; não dá para gerar o instalador do Windows daqui sem `makensis` e um SDK de cross-compile.
- `bun run e2e`: sobe o Vite numa porta própria e roda `e2e/ui-smoke.mjs` no Chrome headless (precisa de Chrome; use `CHROME_PATH` se não estiver no caminho padrão). `E2E_ONLY=<regex>` roda só as sessões cuja query ou corpo casam.
- `bun run check`: typecheck, ESLint, Prettier (verificação) e Vitest do frontend. Rode antes de concluir uma tarefa no frontend.
- `bun run rust:check`: `cargo fmt --check` e `cargo clippy -D warnings`.
- `bun run rust:test`: testes do backend (inclui a checagem de sincronia dos bindings).
- `bun run bindings`: regenera `src/bindings.ts` a partir do Rust.
- `bun run format`: formata o projeto com Prettier.
- Adicionar componente shadcn: `bunx shadcn@latest add <componente>`.

`bun run tauri dev` abre uma janela na tela do usuário. Evite rodá-lo sem necessidade e nunca tire capturas de tela do monitor para validar a UI: a captura pode pegar outras janelas do usuário.

## Fora de escopo por enquanto

Automações agendadas, companion mobile e pastas que não são repositórios git. A CLI do Lynx (`--cli`) é usada pelos agentes e pelos bots; ainda não é uma CLI pública para a pessoa.
