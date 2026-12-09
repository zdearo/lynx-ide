# Migração do Lynx para GPUI

Este port nativo é aditivo: não troca o app estável, que continua em Tauri e React. A meta do PR é testar GPUI em fluxos reais do Lynx e tornar verificável o que falta. Uma área só tem paridade depois que a entrada usada pela pessoa, os casos de erro e os limites de acesso forem exercitados.

## Arquitetura

- **GPUI decide como apresentar, não o que está autorizado.** Separe shell, foco, navegação e layout dos serviços de Git, worktrees, provedores e aprovações. Extraia serviços Rust existentes por interfaces tipadas. Não recrie no componente uma versão mais permissiva de uma regra do backend.
- **Entrada e saída de terminal não são trabalho de frame.** Mantenha o estado do PTY entre exibições. Agrupe mudanças por terminal, priorize o selecionado e imponha limites de fila, dirty state e histórico. Perder o prazo de um frame não pode descartar bytes do terminal. Meça ler, interpretar, agendar e desenhar separadamente.
- **Nada de migração automática ao abrir.** Leia um banco explicitamente selecionado sem alterá-lo. A importação recusa WAL ou journal pendente, em vez de aceitar um snapshot incompleto. Use um perfil separado para estado nativo. Worktree isola mudanças do Git, não é sandbox de segurança. Abrir o binário não instala hooks, copia autenticação, altera permissões, roda comandos armazenados nem modifica o perfil estável. [Semântica SQLite de `immutable`](https://www.sqlite.org/uri.html#recognized_query_parameters)
- **Identidade visual.** Canvas escuro, cartões compactos, controles flutuantes, âmbar para atenção, estados ociosos discretos, contexto à direita e foco visível. Teste a semântica do layout no mínimo de 900×560 e em mudanças de tamanho, sem esconder ações para fazer a tela caber.

A [documentação do GPUI no Zed](https://github.com/zed-industries/zed/blob/main/crates/gpui/README.md) descreve a separação entre elementos e entidades. Para reproduzir este port, use a versão e as dependências fixadas no Cargo deste PR, não a main do Zed.

## Gates de paridade antes de trocar o app estável

| Área | Evidência necessária |
| --- | --- |
| Workspaces e worktrees | Ler perfis existentes com grupos e pastas vinculadas; criar/mover/remover em repositórios Git descartáveis; preservar identidade dos caminhos; testar exclusão e reabertura de worktree ativa. |
| Team e terminais | PTYs reais, sequências de controle, resize, montagem/reabertura sem perda de entrada, pan/zoom com 100 PTYs; restaurar foco e rascunhos, recuperar sessões desconectadas. |
| Notas | Ler Markdown byte a byte, manter escopo de worktree, editar sem sobrescrever mudanças recentes, preservar pin e vínculo de contexto. |
| Files e editor | Editar arquivos reais, respeitar .gitignore e filtros, testar Unicode, arquivos grandes/binários, salvar com conflito detectado, busca e teclado. |
| Git e PR | Diffs separados de índice, árvore de trabalho e base; nenhuma ação implícita de stage/push; operações explícitas; status, revisão e checks de PR testados em repositórios isolados. |
| Bots e provedores | Reusar catálogo, sessões e consentimento; reproduzir threads, canais, fila, streaming, compositor estável e permissões separadas. Validar autenticação real com conta de teste antes de trocar a entrada. |
| Browser e hooks | Manter engine em processo separado, escopo, autoria e autorizações. Testar instalação e limpeza dos hooks e exigência de sessão registrada, independentemente da interface. |
| Release desktop | Teclado e acessibilidade em tela mínima; build, smoke de instalador em Linux e Windows; canal separado e volta ao perfil estável sem perda. |

O que os testes nativos, as imagens e as métricas ainda não demonstram permanece a cargo do app estável. Uma tela somente leitura não equivale a paridade de escrita. Um teste sem janela não equivale a QA de plataforma.

## Benchmark para decidir

Meça separadamente o **núcleo PTY** (throughput, bytes exatos, eco, profundidade de fila, memória residente) e o **desktop A/B** (primeiro frame, clique até saída visível, pausas no pan, resize e resposta do terminal focado). Velocidade do núcleo não significa FPS melhor no canvas.

No A/B, use builds release com histórico, dimensões de terminal, carga, zoom, escala de tela e hardware iguais. Compare abertura fria, reabertura e pan até cards que nunca apareceram, com 1/8/24/100 PTYs ativos. Se cards fora da vista forem adiados, compare só os mesmos alvos visíveis e meça, à parte, quantos foram adiados e quanto demoraram após o pan. Guarde amostras brutas, mediana, p95, maior pausa e pico de memória. Separe GPU física de renderização por software. Inclua timeouts e falhas.

O protótipo anterior de GPUI/Tauri não fez exatamente o mesmo trabalho de preparar/reprocessar histórico em todas as rodadas. Serve como referência de metodologia, não para declarar que o novo port ganhou do Lynx publicado.

## Entrega gradual

1. Manter GPUI experimental e o binário distribuído intacto.
2. Fechar os gates com testes de integração pequenos e perfis descartáveis. Testar Linux e Windows separadamente.
3. Abrir um preview opt-in com seleção explícita dos dados e configuração reversível. Verificar fluidez e custo em GPU física.
4. Só propor mudança de padrão ou escrita em perfis existentes em revisão própria, com plano de migração e rollback.
