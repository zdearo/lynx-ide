# Testes do workspace remoto

Os casos automatizados de interface usam Chromium com IPC simulado. O worktree SSH usa a linha, o canvas e os controles normais de Projects. Os testes ignorados por
padrão exercitam o código Rust com OpenSSH real e dois servidores de teste locais,
identidades próprias, checkouts Git descartáveis e a mesma porta remota. Nenhum deles
usa chaves do usuário, GitHub Actions ou um host fora do computador de teste.

## Interface

```sh
CHROME_PATH=/caminho/chromium REMOTE_CAPTURE_DIR=/tmp/lynx-captures node e2e/remote/workbench-ui.mjs
CHROME_PATH=/caminho/chromium node e2e/remote/host-surface.mjs
CHROME_PATH=/caminho/chromium node e2e/remote/preview-open.mjs
```

## Integração SSH e preview

Instale `asyncssh` num ambiente virtual Python de teste, as dependências do app e
Chromium. Execute no diretório do repositório. O fixture escreve seu próprio
`ssh_config`, `known_hosts` e um wrapper de teste fora do repositório.

```sh
fixture="$(mktemp -d)"
python3 e2e/remote/ssh-fixture.py --dir "$fixture/hosts" --allow-dev-servers --allow-git-write --host-pty &
fixture_pid=$!
trap 'kill "$fixture_pid" 2>/dev/null || true' EXIT
# Aguarde a criação de "$fixture/hosts/fixture.json".
install -m 755 e2e/remote/fixture-worker.py "$fixture/hosts/bin/claude"
install -m 755 e2e/remote/fixture-worker.py "$fixture/hosts/bin/codex"
export PATH="$fixture/hosts/bin:$PATH"
export LYNX_REMOTE_FIXTURE="$fixture/hosts/fixture.json"
export LYNX_REMOTE_SSH_FIXTURE="$LYNX_REMOTE_FIXTURE"
export CHROME_PATH=/caminho/chromium
cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-ide --lib remote:: -- --ignored --test-threads=1 --nocapture
```

Os testes mutam e desconectam os hosts temporários, então devem rodar em série. O origin local aceita leitura por padrão; `--allow-git-write` permite testar commit e push nesse origin descartável. Os executáveis de teste emitem os eventos locais de Claude e Codex sem acessar APIs nem contas reais.
O caso Vite navega por dois túneis reais, salva um arquivo via SSH e verifica
que a página certa recebe a atualização via WebSocket sem recarregar. Depois,
derruba só um SSH e confirma que o túnel retoma no mesmo endereço, preserva
rota, query, hash e dados locais da página, e volta a receber HMR sem afetar
o outro host. Isso não substitui a validação do `tmux` e do CEF com um
desktop nativo nem a verificação em hosts físicos diferentes.

O teste de bootstrap clona de um Git origin descartável e autenticado por SSH,
cria worktrees independentes nos dois hosts e verifica que commits que só existem
no checkout local não são enviados ou usados como base.

## Git, PR e terminal persistente

O fixture padrão não aceita push. Para rodar os testes Git contra um origin
descartável e gravável via SSH, inicie um novo fixture com a opção explícita
`--allow-git-write`. `--host-pty` aloca um terminal de verdade no host quando
o cliente pede PTY. Ambos ficam restritos aos hosts locais autenticados.

```sh
git_fixture="$(mktemp -d)"
python3 e2e/remote/ssh-fixture.py --dir "$git_fixture/hosts" --allow-git-write --host-pty &
git_fixture_pid=$!
# Aguarde a criação de "$git_fixture/hosts/fixture.json".
python3 e2e/remote/git-sync.py "$git_fixture/hosts/fixture.json"
PATH="$git_fixture/hosts/bin:$PATH" LYNX_REMOTE_SSH_FIXTURE="$git_fixture/hosts/fixture.json" \
  cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-ide --lib \
  desktop_git_transport_commits_with_ssh_identity_and_publishes_one_branch -- --ignored
kill "$git_fixture_pid"
python3 e2e/remote/github-pr.py
```

O teste Git faz commit, push, pull e testa proteções num repositório real
descartável. O teste PR usa servidores SSH reais e um `gh` simulado no host;
nenhum repositório ou conta do GitHub é acessado. A retomada do terminal tem
um cenário SSH que verifica identidade e estado da sessão com o substituto
isolado de `tmux` em `e2e/remote/tmux-fixture.py` quando o espaço de teste não
permite que um servidor `tmux` real abra seu socket.

## Reconexão do terminal do canvas

Para validar com uma instalação real de tmux (3.3 ou mais recente), suba o
fixture com `--host-pty` e execute só o caso de persistência:

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-ide --lib \
  team_terminal_shell_and_agent_use_ssh_and_rejoin_same_remote_process \
  -- --ignored --test-threads=1 --nocapture
```

Em contêineres que não permitem o socket Unix do tmux, inicie o fixture com
`--host-pty --tmux-fixture`. Continua usando OpenSSH autenticado, PTYs
reais, shell/processo persistente e Git local nos dois hosts descartáveis.
O comando tmux nesse caso é um dublê de teste; isso não valida a renderização
do tmux real. Em produção o host precisa de tmux, e o histórico anterior
à reconexão fica no histórico do painel remoto (modo de cópia do tmux: `Ctrl+b`, depois `[`).

### Workers do Team

Com os executáveis de teste instalados conforme o primeiro bloco, rode apenas a
integração do worker ou a bateria do orquestrador:

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-ide --lib \
  remote::worker::tests -- --ignored --test-threads=1
cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-ide --lib orchestration::service_tests
```

O teste SSH usa CLIs simulados em terminais persistentes. Confere que dois
workers no mesmo host usam uma conexão de eventos, que um consumidor atrasado
não bloqueia o outro, que outro host continua recebendo eventos durante a queda
e que os relatórios produzidos offline chegam depois da reconexão. As
confirmações só são enviadas após o processamento e o orquestrador deduplica
relatórios reentregues. Um segundo teste cobre um worker aberto antes do novo
protocolo.

O relay espera notificações de uma fila local (FIFO), sem abrir porta adicional.
Há uma varredura local infrequente de recuperação caso o processo grave no
SQLite e caia antes de sinalizar. Workers criados na versão anterior não
sinalizam; até serem reiniciados, só esses workers são verificados localmente
pelo relay, pelo mesmo canal SSH.

## Preparação inicial de hosts

`python3 e2e/remote/host-setup.py` valida o helper POSIX com executáveis de teste (não usa o APT do sistema). Cobre check sem instalar, falta de permissão, filtro de pacotes de APT/DNF/YUM/Pacman/Zypper/APK, sudo, versões, falha do socket e repetição sem reinstalar as dependências. `node e2e/remote/host-surface.mjs` valida o mesmo onboarding, os estados de falha/rechecagem, o terminal de sudo e o botão Connect em Chromium com IPC simulado; configure `CHROME_PATH` se necessário.

Para testar o diagnóstico pelo OpenSSH, suba o fixture com `--host-pty`, num ambiente sem `tmux` e sem `--tmux-fixture`. Adicione o `bin` do fixture ao PATH, aponte `LYNX_REMOTE_SSH_FIXTURE` para seu `fixture.json` e execute o teste Rust `vacant_ssh_host_reports_missing_tmux_before_registering_a_project` com `--ignored`.
