# Evidência: Lynx GPUI

## Validação do backend de terminais

O exemplo [`pty_stress`](../examples/pty_stress.rs) roda o **mesmo backend Rust da aplicação** em modo release, sem janela. Ele abriu processos em PTYs reais; cada processo gerou saída ANSI sintética, não uma sessão de Codex ou Claude. O teste passa pelo parser e lê cópias do viewport via a mesma API que a interface usa.

- Matriz de **24 execuções**: 1, 8, 24 e 100 PTYs, em repouso ou com 20 blocos/s por PTY durante 2 s; três processos de teste novos por combinação. A ordem da matriz alterna, sem perfis reais.
- Na carga de 100 PTYs, o gerador emite 4.000 blocos ANSI/rodada, aproximadamente 2.000/s em conjunto. Foram **798/798** marcadores de término e respostas a envios pelo PTY. Todas as contagens de bytes e a presença do último bloco no viewport conferiram; não foi feita comparação byte a byte de cada linha.
- Cada lote clona snapshots de até 24×100 células por terminal. Se o parser está ocupado, a leitura **não espera o lock**: a amostra registra o snapshot indisponível. O dado bruto conserva esse número e não trata ausência como sucesso.
- A latência de resposta mede envio de `CHECK` → `ACK` reconhecido pelo parser **após** a carga, não até o próximo pixel nem durante o streaming. A observação usa polling de ~12 ms.

| PTYs | Blocos/s por PTY | Todos prontos a frio, mediana | Cópia do lote já aberto, p95¹ | Pior cópia | CPU² | PSS de pico² |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 0 | 13,0 ms | 0,012 ms | 6,37 ms | 0,005 | 0,80 MiB |
| 1 | 20 | 12,7 ms | 0,046 ms | 5,89 ms | 0,015 | 0,94 MiB |
| 8 | 0 | 23,7 ms | 0,188 ms | 5,40 ms | 0,020 | 1,33 MiB |
| 8 | 20 | 18,5 ms | 0,311 ms | 6,99 ms | 0,030 | 2,76 MiB |
| 24 | 0 | 62,9 ms | 0,200 ms | 19,79 ms | 0,035 | 3,21 MiB |
| 24 | 20 | 70,8 ms | 0,618 ms | 25,56 ms | 0,050 | 7,47 MiB |
| 100 | 0 | 639,5 ms | 0,967 ms | 56,15 ms | 0,084 | 11,84 MiB |
| 100 | 20 | 422,6 ms | 21,439 ms | 47,25 ms | 0,217 | 29,60 MiB |

¹ Mediana dos p95 calculados por rodada, para um lote de tamanho igual ao número de PTYs do cenário. Inclui tentativas não bloqueantes; no lote de 100 sob carga, 36/10.200 leituras ficaram ocupadas. Não mede abertura, layout ou pintura de cards. No cenário 100×20, a mediana dos p95 de `CHECK` → `ACK` foi 17,87 ms, pior observação 33,80 ms.

² CPU é a mediana em núcleos equivalentes; PSS é o maior pico amostrado. Ambos cobrem **só o processo de teste/backend** (incluindo o custo das sondas), não os processos rodando no PTY, o servidor gráfico, a GPU ou o app completo. Ambiente Linux x86_64, AMD EPYC 9V74, 9 CPUs lógicas disponíveis, sem GPU física acessível; não trate três repetições em máquina compartilhada como limite garantido. O fato de as medianas de início a frio oscilarem entre os cenários não implica que a carga acelere a abertura: o gerador ainda nem iniciou nessa fase.

[Execuções individuais, JSONL](runtime.jsonl) · [Ambiente e SHA-256 do executável](environment.json)

### Carga sustentada: 100 PTYs

Foram feitas mais três rodadas de **10 s**, com os mesmos 100 PTYs e 20 blocos/s por terminal. As contagens corresponderam aos 60.000 blocos previstos ao todo (6.129.600 bytes incluindo início/fim; checagem por contagem de bytes e último bloco), **300/300** marcadores finais e **300/300** respostas ao probe. O lote de 100 snapshots teve p95 de **1,66 ms** (mediana entre rodadas), pior amostra de **81,81 ms** e 170/52.800 leituras ocupadas (0,32%). CPU mediana **0,225 núcleo**; maior PSS amostrado **129,56 MiB**. O uso de memória chegou muito mais alto que na matriz curta: o buffer mantém uma janela de scrollback por terminal, e não houve perfil detalhado para separar seu custo de outras alocações. Estes valores longos são mais informativos sobre cauda e memória, mas ainda não medem fluidez da interface.

Os p95 das três rodadas de 2 s, para o mesmo lote de 100, foram 2,93–44,71 ms. Nas de 10 s foram 1,58–1,68 ms, apesar do pior episódio isolado acima de 80 ms. A diferença entre janelas é descritiva: amostras curtas e condições variáveis de escalonamento pesam muito na cauda. Não use apenas o p95 da série de 10 s para declarar a operação sempre abaixo de um frame.

[Execuções de 10 s, JSONL](runtime-sustained.jsonl) · [Ambiente e SHA-256](environment-sustained.json)

### Reprodução local

A partir da raiz do repositório, em Linux com Rust, Python 3.11+, `stty` e `getconf`:

```bash
cargo build --manifest-path experiments/gpui-next/Cargo.toml \
  --release --locked --no-default-features --example pty_stress
python3 experiments/gpui-next/evidence/run-runtime.py \
  --bin experiments/gpui-next/target/release/examples/pty_stress \
  --output /tmp/lynx-pty-bench --rounds 3 --seconds 2
```

Para reproduzir a série sustentada, use `--counts 100 --rates 20 --rounds 3 --seconds 10` e outro diretório de saída. Se usar `CARGO_TARGET_DIR`, passe o caminho correspondente para `--bin`. O diretório de resultados deve ser novo. O script registra timeouts e erros, retorna código diferente de zero caso algum ensaio falhe e isola `HOME` e `TMPDIR` em cada ensaio.

## Prévia, não captura nativa

As imagens abaixo são ilustrações determinísticas a partir dos tokens e da estrutura de `src/ui.rs` e `src/desktop.rs`, com dados fictícios. Para regenerar: `python3 experiments/gpui-next/evidence/render-layout-preview.py`.

![Prévia ilustrativa de Team, não captura nativa](layout-team.svg)

![Prévia ilustrativa de Changes, não captura nativa](layout-changes.svg)

A máquina de testes não tinha display gráfico nem acesso à GPU. O Xvfb não conseguiu iniciar o listener X11 local, e o backend Linux sem display do GPUI 0.2.2 não consegue abrir uma janela. Por isso não há captura nativa nova, frame time, teste de resize ou confirmação visual da aplicação nessa máquina.

## Comparação com Tauri: referência anterior, não resultado desta versão

O experimento fixado em [`9aca8904`](https://github.com/zdearo/lynx-ide/tree/9aca890474bdb65060cb1fb4bff6acfd09eb9258/experiments/team-gpui-vs-tauri) documenta duas **POCs** com 100 PTYs e renderização por software. A 20 blocos/s por PTY, os callbacks tinham p95 GPUI 48 ms/Tauri 32 ms; o GPUI registrou menos intervalos acima de 50 ms (2 contra 12 por rodada). São métricas de callback, não FPS de monitor. Na expansão de cards, o GPUI reutilizava a saída analisada enquanto o Tauri recriava xterms e reaplicava parte do histórico. Essas diferenças invalidam uma conclusão causal sobre o framework e não dizem se o Lynx atual ficou mais rápido.

O adaptador [`run-renderer-poc.py`](run-renderer-poc.py) **reexecuta esse mesmo comparativo histórico**, sob X11, com o modo `--benchmark-fixture` do binário GPUI e um binário Tauri da referência acima. Use os comandos de build originais da referência para o Tauri. É um sanity check de ambiente separado da aplicação nova, não um teste de migração:

```bash
python3 experiments/gpui-next/evidence/run-renderer-poc.py \
  --gpui-next /path/to/lynx-gpui-next --tauri-poc /path/to/lynx-team-tauri-poc \
  --out /tmp/lynx-renderer-fixture --phase both
```

### Gate antes de substituir o Tauri

Comparar os dois aplicativos em builds release, na mesma máquina com GPU, carga/saída idênticas e 10 repetições alternadas por cenário. Conservar zoom, viewport, alvos, scrollback e sessão selecionada. Medir tempo até o **primeiro output visual** na abertura fria e reabertura quente; testar separadamente pan para terminais inicialmente fora da tela; amostrar pausa máxima e p95 de frame time, teclado→eco, resize e CPU/PSS dos processos do app. Informar quantos alvos ficaram invisíveis, quantos chegaram a renderizar no prazo e quantos não tinham equivalente implementado. Não converter o custo de clonar snapshots no tempo de abrir o node.
