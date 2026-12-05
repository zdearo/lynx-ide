# Benchmark: Lynx corrigido × GPUI

**Estado: protocolo preparado.** Ainda não há resultado A/B em GPU física. Este guia complementa [as instruções da POC](README.md), [os resultados de carga contínua](RESULTS.md) e [o benchmark anterior de expansão](EXPANSION.md). Não substitui esses resultados.

## O que já sabemos

No Lynx real, com 100 PTYs locais sob carga sintética e renderização por software no Linux, a correção reduziu a mediana do **maior intervalo entre callbacks de quadro** na reabertura de oito terminais de 1.027 para 95 ms (dois ensaios por versão). Com um terminal, foi de 118 para 111 ms (quatro por versão). Isso não mede quando a imagem chegou ao monitor. O lote de 24 não teve prontidão completa confirmada.

Na POC anterior, o GPUI usou 36% menos memória proporcional (PSS), mas cerca de 3× a CPU do Tauri sob aquela carga, também com renderização por software. A POC de GPUI já mantinha a tela do terminal processada; a de Tauri criava a visualização e reaplicava saída na expansão. Esses números são referências, não uma comparação com a correção.

## Duas comparações, duas perguntas

1. **Produto:** Lynx 0.8.2 sem correção (controle), Lynx com a correção e POC GPUI. Responde qual experiência é melhor na prática. Reporte a diferença de transporte (PTY/IPC nativo do Lynx versus feed HTTP local da POC) e de escopo. Não atribua toda a diferença ao framework.
2. **Renderização isolada:** POCs Tauri e GPUI com o mesmo feed, estado inicial, histórico, geometria e política de abertura. No cenário quente, ambas devem montar a visualização a partir de estado já processado. No frio, ambas começam sem estado de terminal processado e recebem o mesmo replay. Se não houver paridade, identifique a diferença e não apresente o resultado como efeito isolado do framework. O runner existente executa o teste histórico das POCs; **não** aceita o binário do Lynx corrigido como substituto direto nem mede prontidão no sentido abaixo.

## Fixar e preparar as versões

- **Lynx controle:** `aad744b9bd0abdbae54af147bfcf9645c4359f16`.
- **Lynx corrigido:** mesmo commit mais o arquivo entregue separadamente como **Lynx - reabertura dos terminais.patch**. Nenhum patch da aplicação é aplicado automaticamente por este guia.
- **GPUI:** POC em `eab52186a808dcb34b00cde6fe2c19a396fc1efd`. Guarde o identificador de qualquer instrumentação adicional aplicada em cada variante.

No clone do Lynx, com Bun, Rust e as dependências nativas instaladas (veja [Build on Linux](README.md#build-on-linux)):

```sh
base=aad744b9bd0abdbae54af147bfcf9645c4359f16
git worktree add --detach ../lynx-bench-base "$base"
git worktree add --detach ../lynx-bench-fix "$base"

# Abra um shell em ../lynx-bench-fix e aponte PATCH para o arquivo entregue.
git apply --check "$PATCH"
git apply "$PATCH"
git diff --check
sha256sum "$PATCH"

# Execute em cada worktree do Lynx para obter o binário release.
bun install --frozen-lockfile
bun run build
cargo build --locked --release --manifest-path src-tauri/Cargo.toml \
  --features tauri/custom-protocol -p lynx-ide
```

Para o GPUI, use o build release do README no commit indicado. Rode em uma sessão local com GPU física, não no Xvfb nem no GitHub Actions. Confirme o **renderizador de cada app**, não apenas a presença de placa. Registre CPU, GPU/driver, distro, compositor, resolução, escala, taxa de atualização, versões de Rust/Bun/WebKitGTK, commit/patch, hash dos binários e se o hardware ou software renderizou. A primeira passagem proposta é Linux X11 com GPU física para reaproveitar o observador de pixel; trate Wayland ou software em rodadas separadas. Não use perfis pessoais nem agentes reais.

## Rodada comparável

- Uma sessão Team, **100 PTYs vivos**, mesmos 100 IDs, mesma saída ANSI determinística e mesmos marcadores de sequência. Alvo: **20 blocos/s por PTY** (~2.000/s), registrando bytes/s e blocos/s realmente recebidos. Use também 0 blocos/s com os PTYs vivos como controle secundário. Reaproveite o padrão do [gerador sintético](bench/fixture.py); conecte a mesma rotina de geração a cada backend, sem acrescentar o feed HTTP ao Lynx real. Fixe fonte, scrollback, tamanho final em linhas/colunas e zoom dentro de cada cenário.
- **8 visíveis e 24 visíveis:** enquadre todos os alvos, confirme os IDs totalmente visíveis depois do layout, expanda no mesmo gesto de teste e teste abertura fria (nunca exibido) e reabertura quente (aberto, pronto e fechado sem matar o PTY). Para um dado lote, mantenha layout, viewport e alvos iguais entre variantes.
- **24 solicitados em viewport normal:** confirme quais IDs estão visíveis ou selecionados. Meça apenas os elegíveis na primeira fase. Depois faça pan até os restantes e meça a partir do momento em que entram em vista, registrando que não houve perda de sequência, reinício de PTY ou troca de foco indevida. Não conte a espera fora de vista como latência de renderização. Registre separadamente se alguma variante os monta antes de ficarem visíveis.
- Em cada variante e cenário: aqueça a carga por 10 s, faça pelo menos 10 tentativas válidas, alterne a ordem das variantes em blocos e rode um app por vez. Para cada tentativa fria, recrie o estado visual inicial num perfil descartável; para quente, prepare os mesmos alvos. Um timeout deve aparecer como timeout, não ser descartado ou anotado como zero. Guarde saída bruta e anote repetições inválidas, com motivo.

## O que medir

Use relógio monotônico e o mesmo ponto de partida nas variantes: o comando de expansão recebido, antes de atualizar o layout. Para o observador externo, sincronize o evento de início e o marcador no mesmo domínio de relógio, ou registre o desvio. Guarde os eventos por card: **elegível → geometria → host anexado → dimensões corretas → saída pós-ajuste visível**. Host anexado, `aria-busy=false` e callback de escrita não são prontidão visual.

- **Fluidez:** maior intervalo entre callbacks de quadro numa janela fixa de 800 ms após o gesto, p95 dos intervalos e quantidade de intervalos acima de 50 ms. Reporte também o maior intervalo da janela até o último elegível ficar pronto. Não misture callback com quadro apresentado.
- **Prontidão:** latência até o primeiro e até o último card elegível mostrarem saída com linhas/colunas corretas. Aplique um marcador pós-ajuste por PTY e valide que o parser recebeu a sequência na dimensão esperada; confirme a pintura na janela por um observador externo. O [observador X11 atual](bench/x11-marker.c) detecta um pixel de confirmação, não valida texto, dimensões nem scan-out do monitor. Para usá-lo neste teste, faça a confirmação mudar de estado só depois de validar os terminais; em pelo menos uma tentativa de cada cenário, confira o conteúdo e a quebra de linha na captura nativa.
- **Recursos e integridade:** CPU em núcleos lógicos equivalentes e pico de PSS da árvore do app, medidos na mesma janela; CPU/PSS do gerador à parte. Registre PTYs vivos, lacunas de sequência, foco e eco de entrada no selecionado.

O novo observador de prontidão e os adaptadores de carga para este A/B ainda precisam ser ligados nas duas variantes. Até lá, use os scripts existentes só para reproduzir a POC antiga, não para preencher como se fosse o A/B novo.

## Como registrar e decidir

Um CSV por execução, com um registro por tentativa e os eventos por card em JSONL. Campos mínimos:

```text
variant,revision,renderer,scenario,trial,requested,eligible,ready,timeout,pty_live,bytes_per_s,first_visible_ms,last_visible_ms,max_frame_gap_800ms,p95_frame_gap_ms,gaps_over_50ms,cpu_cores,peak_pss_mib,sequence_gaps,input_ok
```

Mostre mediana e pior tentativa por cenário e número de timeouts, sem esconder correção funcional. Antes de medir, combine uma margem de CPU aceitável; **+20%** sob a mesma carga é um ponto de partida, não um resultado. Eu só levaria a migração do canvas adiante se o GPUI reduzisse **tanto as pausas do canvas quanto a espera pela saída utilizável** nos lotes de 8 e 24, sem regressão de foco, de saída ou de CPU além da margem. Ganho só no lote extremo não justifica migrar a aplicação inteira.
