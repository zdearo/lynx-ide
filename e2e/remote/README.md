# Testes do workspace remoto

Os casos automatizados de interface usam Chromium com IPC simulado. O worktree SSH usa a linha, o canvas e os controles normais de Projects. Os testes ignorados por
padrão exercitam o código Rust com OpenSSH real e dois servidores de teste locais,
identidades próprias, checkouts Git descartáveis e portas HTTP distintas. Nenhum deles
usa chaves do usuário, GitHub Actions ou um host fora do computador de teste.

## Interface

```sh
CHROME_PATH=/caminho/chromium REMOTE_CAPTURE_DIR=/tmp/lynx-captures node e2e/remote/workbench-ui.mjs
CHROME_PATH=/caminho/chromium node e2e/remote/host-surface.mjs
CHROME_PATH=/caminho/chromium node e2e/remote/preview-open.mjs
```

## Integração SSH e preview

Instale `asyncssh` num ambiente virtual Python de teste, as dependências do app e
Chromium. Execute no diretório do repositório após preparar o binário estático para a arquitetura local com `scripts/build-lynx-server.sh`. Os fixtures entram pelo mesmo canal stdio usado pelo app. O fixture escreve seu próprio
`ssh_config`, `known_hosts` e um wrapper de teste fora do repositório. Use um
diretório curto em `/tmp`. O fixture recusa caminhos de socket do daemon PTY
com mais de 107 bytes, incluindo o nome do arquivo.

```sh
fixture="$(mktemp -d /tmp/lynx-ssh.XXXXXX)"
python3 e2e/remote/ssh-fixture.py --dir "$fixture/hosts" --allow-dev-servers --allow-git-write --host-pty &
fixture_pid=$!
trap 'kill "$fixture_pid" 2>/dev/null || true' EXIT
# Aguarde a criação de "$fixture/hosts/fixture.json".
export PATH="$fixture/hosts/bin:$PATH"
export LYNX_REMOTE_FIXTURE="$fixture/hosts/fixture.json"
export LYNX_REMOTE_SSH_FIXTURE="$LYNX_REMOTE_FIXTURE"
export CHROME_PATH=/caminho/chromium
cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-ide --lib remote:: \
  -- --ignored --skip remote::real_host_tests:: --test-threads=1 --nocapture
```

O comando roda os seis casos do fixture em série, pois eles mutam e desconectam os hosts temporários. A opção `--skip` exclui os testes de máquina real, que exigem `LYNX_REMOTE_REAL_HOST`. O origin local aceita leitura por padrão; `--allow-git-write` permite testar commit e push nesse origin descartável.
Com `--allow-dev-servers`, o teste Vite sobe um servidor em uma porta loopback
distinta para cada checkout. O `lynx-server` disca essas portas pelo canal do
protocolo. O teste navega pelos dois túneis, salva um arquivo via SSH e verifica
que a página certa recebe a atualização via WebSocket sem recarregar. Depois,
derruba só um SSH e confirma que o túnel retoma no mesmo endereço, preserva
rota, query, hash e dados locais da página, e volta a receber HMR sem afetar
o outro host. Isso não substitui a validação do CEF com um
desktop nativo nem a verificação em hosts físicos diferentes.

O cenário `git-sync.py` clona de um Git origin descartável e autenticado por SSH e cria worktrees independentes nos dois hosts. O teste sem SSH de `lynx-server` exercita o handshake, framing, Files, status, stage, commit e a recuperação de um resultado ainda sem ACK.

## Bot no host

O teste usa um `claude` falso, sem plano nem login: copie o `FAKE_CLAUDE` de `src-tauri/crates/lynx-server/tests/stdio.rs` para um arquivo `claude` executável numa pasta própria, ponha essa pasta primeiro no `PATH` do fixture e rode:

```sh
PATH="$fake:$PATH" python3 e2e/remote/ssh-fixture.py --dir "$fixture/hosts" &
# Aguarde "$fixture/hosts/fixture.json"; exporte PATH e LYNX_REMOTE_SSH_FIXTURE como acima.
cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-ide --lib a_bot_over_ssh -- --ignored
```

## Git, PR e terminal persistente

O fixture padrão não aceita push. Para rodar os testes Git contra um origin
descartável e gravável via SSH, inicie um novo fixture com a opção explícita
`--allow-git-write`. `--host-pty` aloca um terminal de verdade no host quando
o cliente pede PTY. Ambos ficam restritos aos hosts locais autenticados.

```sh
git_fixture="$(mktemp -d /tmp/lynx-ssh.XXXXXX)"
python3 e2e/remote/ssh-fixture.py --dir "$git_fixture/hosts" --allow-git-write --host-pty &
git_fixture_pid=$!
# Aguarde a criação de "$git_fixture/hosts/fixture.json".
python3 e2e/remote/git-sync.py "$git_fixture/hosts/fixture.json"
kill "$git_fixture_pid"
python3 e2e/remote/github-pr.py
```

O teste Git faz commit, push, pull e testa proteções num repositório real
descartável. O teste PR usa servidores SSH reais e um `gh` simulado no host;
nenhum repositório ou conta do GitHub é acessado. A retomada do terminal tem
um cenário SSH que verifica identidade e estado da sessão no daemon PTY do host.

## Reconexão do terminal do canvas

Suba o fixture com `--host-pty` e execute só o caso de persistência:

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-ide --lib \
  team_terminal_shell_and_agent_use_ssh_and_rejoin_same_remote_process \
  -- --ignored --test-threads=1 --nocapture
```

O terminal remoto roda no daemon PTY do host (subido pelo `lynx-server`),
sobrevive à queda da conexão SSH e é reanexado sozinho, com o replay das
saídas perdidas pelo número de sequência. Em produção não há tmux.

### Workers do Team

O caso stdio usa um Codex simulado com os hooks realmente instalados no perfil descartável. Confere o status, `lynx_report` e `browser_snapshot` pelo canal, a resposta na CLI, o resumo de mudanças e o Land. A bateria da orquestração cobre o lançamento e o relatório pelo caminho comum.

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-server --test stdio   stdio_worker_uses_installed_codex_hooks_and_the_normal_cli
cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-ide --lib orchestration::service_tests
```

## Preparação inicial de hosts

`python3 e2e/remote/host-setup.py` valida o helper POSIX com executáveis de teste (não usa o APT do sistema). Cobre check sem instalar, falta de permissão, filtro de pacotes de APT/DNF/YUM/Pacman/Zypper/APK, sudo, versões e repetição sem reinstalar as dependências. `node e2e/remote/host-surface.mjs` valida o mesmo onboarding, os estados de falha/rechecagem, o terminal de sudo e o botão Connect em Chromium com IPC simulado; configure `CHROME_PATH` se necessário.

Para testar o diagnóstico pelo OpenSSH, suba o fixture com `--host-pty`. Adicione o `bin` do fixture ao PATH, aponte `LYNX_REMOTE_SSH_FIXTURE` para seu `fixture.json` e execute o teste Rust `vacant_ssh_host_reports_ready_git_before_registering_a_project` com `--ignored`.
