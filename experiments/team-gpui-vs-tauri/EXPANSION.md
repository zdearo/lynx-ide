# Stress de expansão de terminais no canvas

O terminal cresce no próprio card do Team e renderiza a sessão dentro do canvas. Não é a troca de terminal no painel inferior do teste anterior.

**Ambiente:** Linux x86_64, X11/Xvfb 1280×800 e renderização por software. Foram 100 PTYs reais simulados, com 20 blocos/s cada (~2.000 blocos/s no conjunto). Não houve provedor de IA nem Lynx de produção neste teste.

**Cenários:** 1, 8, 24 e 48 cards de uma vez, cinco repetições por tamanho e modo. Cada tentativa começa com tudo recolhido e uma pausa de 500 ms. As sessões continuam vivas. O layout reposiciona os nós e enquadra o lote para manter os alvos na tela. Os terminais usam 80×18 e 120 linhas de scrollback. No Tauri, os xterms são criados ao expandir e reaplicam até ~8 KiB de saída por sessão; no GPUI, os parsers já mantêm a tela e a expansão cria a visualização nativa com o estado retido.

**Métricas:** tempo até todos os terminais ficarem prontos no callback do app e, separadamente, até o X11 mostrar o pixel verde de confirmação. O pixel fica verde após as superfícies receberem a saída; não é uma medição de monitor físico. O maior intervalo de atualização, da abertura até cerca de 250 ms após o lote pronto, serve de sinal de travada. A tabela usa a mediana dos cinco eventos; a última coluna é a pior pausa observada para aquele tamanho.

| Implementação | Cards | Prontos no app (ms) | Visíveis no X11 (ms) | Maior pausa típica (ms) | Pior pausa (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| GPUI, em lote | 1 | 17 | 38 | 46 | 66 |
| GPUI, em lote | 8 | 25 | 48 | 43 | 82 |
| GPUI, em lote | 24 | 31 | 59 | 49 | 183 |
| GPUI, em lote | 48 | 37 | 71 | 70 | 206 |
| Tauri, em lote | 1 | 218 | 304 | 116 | 133 |
| Tauri, em lote | 8 | 254 | 337 | 128 | 141 |
| Tauri, em lote | 24 | 623 | 659 | 432 | 499 |
| Tauri, em lote | 48 | 1797 | 1975 | 1376 | 1489 |
| Tauri, um por frame | 1 | 145 | 269 | 136 | 177 |
| Tauri, um por frame | 8 | 566 | 593 | 108 | 117 |
| Tauri, um por frame | 24 | 1880 | 1914 | 142 | 167 |
| Tauri, um por frame | 48 | 4558 | 4705 | 192 | 208 |

Eventos completos: **60/60**. Marcações de tela verificadas: **60/60**. Perdas detectadas pelo cursor do feed: **0**.

## Interpretação

O resultado mede o efeito combinado do layout, modo de renderização e ciclo de vida do terminal. Não isola o custo dos frameworks. No Tauri em lote, o código reabre xterms DOM e reprocessa a saída; o GPUI reaproveita a tela já analisada pelo parser. A abertura Tauri em fila é um controle para reduzir pausas sem trocar de framework, não uma tentativa de minimizar toda a latência até o último terminal.

O Lynx 0.8.2 já retém hosts de sessões abertas anteriormente e agenda parte da montagem, do replay e da ativação do renderer em frames separados. A fila desta POC não replica todos esses detalhes. Antes de mudar a arquitetura, o teste decisivo é medir separadamente a primeira abertura e a reabertura no Lynx real, separando layout, montagem, replay, ajuste de tamanho e renderer.

[Dados por evento](EXPANSION.csv) · [Reprodução](README.md)
