# Testes do workspace remoto

Os casos de interface usam o app em Chromium com IPC simulado. Os testes ignorados por
padrão exercitam o código Rust com OpenSSH real e dois servidores de teste locais,
identidades próprias, checkouts Git descartáveis e a mesma porta remota. Nenhum deles
usa chaves do usuário, GitHub Actions ou um host fora do computador de teste.

## Interface

```sh
CHROME_PATH=/caminho/chromium REMOTE_CAPTURE_DIR=/tmp/lynx-captures node e2e/remote/workbench-ui.mjs
```

## Integração SSH e preview

Instale `asyncssh` num ambiente virtual Python de teste, as dependências do app e
Chromium. Execute no diretório do repositório. O fixture escreve seu próprio
`ssh_config`, `known_hosts` e um wrapper de teste fora do repositório.

```sh
fixture="$(mktemp -d)"
python3 e2e/remote/ssh-fixture.py --dir "$fixture/hosts" --allow-dev-servers &
fixture_pid=$!
trap 'kill "$fixture_pid" 2>/dev/null || true' EXIT
# Aguarde a criação de "$fixture/hosts/fixture.json".
export PATH="$fixture/hosts/bin:$PATH"
export LYNX_REMOTE_FIXTURE="$fixture/hosts/fixture.json"
export LYNX_REMOTE_SSH_FIXTURE="$LYNX_REMOTE_FIXTURE"
export CHROME_PATH=/caminho/chromium
cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-ide --lib remote:: -- --ignored --test-threads=1 --nocapture
```

Os testes mutam e desconectam os hosts temporários, então devem rodar em série.
O caso Vite navega por dois túneis reais, salva um arquivo via SSH e só passa
quando o navegador atualiza a página certa por WebSocket sem recarregar nenhuma
das duas. O teste de queda interrompe só um servidor, confere o outro e
reabre a conexão. Isso não substitui a validação do `tmux` e do CEF com um
desktop nativo nem a verificação em hosts físicos diferentes.
