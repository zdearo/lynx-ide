# Benchmark Team: GPUI vs Tauri

Dois aplicativos desktop release executados no mesmo Linux x86_64 em X11 (Xvfb, 1280×800), com renderização por software e sem GPU física. Cada execução começou com um processo novo e **100 pseudoterminais realmente ativos**. Os terminais rodaram simuladores, não Codex ou outro modelo. Os textos são sintéticos; o estado visível dos cartões também é sintético.

O teste principal teve três rodadas de 12 s por app e carga. A ordem alternou entre rodadas. Cada rodada executou pan/zoom, abriu o terminal e alternou agentes, e voltou a pan/zoom. A mesma origem de dados alimentou as duas UIs. Nas rodadas de 20 blocos/s/PTY, a origem entregou aproximadamente 2.000 blocos/s ao todo, cerca de 138 KiB/s; as UIs receberam cerca de 24 mil blocos por rodada. Não houve perda registrada, e os quatro ecos de cada rodada retornaram. A latência do eco inclui transporte e polling, não apresentação na tela.

## Fluidez

Mediana das três rodadas por célula, em **ms entre callbacks de renderização**. Isso não mede diretamente intervalos entre quadros exibidos nem input-to-photon.

| Carga por terminal | App | p50 | p95 | p99 | Intervalos >50 ms/rodada |
| --- | --- | ---: | ---: | ---: | ---: |
| 5 blocos/s | GPUI | 32,0 | 48,0 | 48,2 | 2,0 |
| 5 blocos/s | Tauri | 18,0 | 54,0 | 65,0 | 38,0 |
| 20 blocos/s | GPUI | 32,0 | 48,0 | 48,1 | 2,0 |
| 20 blocos/s | Tauri | 19,0 | 32,0 | 52,0 | 12,0 |

Na carga maior, o Tauri teve callbacks mais frequentes na maior parte da rodada. O GPUI teve menos pausas acima de 50 ms. O p95 do Tauri variou mais entre repetições; o resultado de 5 blocos/s por terminal não se deve interpretar como uma curva monotônica de performance.

## Recursos

Segunda passagem, na carga de 20 blocos/s/PTY, com amostragem por sessão de processos e cadeia de pais (inclui processos auxiliares do WebKit). Mediana de duas rodadas. A CPU do servidor X11 e os processos geradores são excluídos. A memória é o pico do PSS agregado por rodada.

| App | Núcleos médios de CPU | Pico de memória PSS | Processos amostrados |
| --- | ---: | ---: | ---: |
| GPUI | 2,9 | 198,9 MiB | 1,0 |
| Tauri | 1,0 | 309,6 MiB | 3,0 |


## Smoke de redimensionamento

Com as UIs já carregadas e 100 PTYs produzindo saída, ambas passaram por 1024×650, 1150×700 e 1280×800 e abriram o terminal selecionado depois das três mudanças. Isso foi uma verificação visual separada, não uma medição de latência de resize. Uma tentativa mais cedo capturou a janela Tauri antes de o conteúdo aparecer; o ensaio aquecido não reproduziu uma tela vazia.

## Escopo da conclusão

Os números comparam duas implementações experimentais, não todo o Lynx atual. A POC Tauri usa DOM/SVG, xterm headless por sessão e xterm na sessão focada. A POC GPUI usa vt100 por sessão, desenho nativo e descarte visual de cartões fora da área visível, sem parar de processar sua saída. O desenho, os sistemas de texto e os componentes diferem. As duas mostram 100 cartões, com o mesmo tamanho e carga de trabalho aproximados, mas não são um microbenchmark isolado dos frameworks.

Não houve medição nativa no Windows, em Wayland ou com GPU física, nem teste de um provedor de IA ou sessão de produção. Não use os números para justificar uma reescrita completa. O próximo teste decisivo é repetir na máquina real, com GPU física e o Team atual como terceira referência.

[Resultados por rodada](RESULTS.csv) · [Como reproduzir](README.md)
