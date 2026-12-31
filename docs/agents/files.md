# Arquivos

## Arquivos

`src-tauri/src/files/` lista uma pasta por vez para o explorador. O frontend nunca manda um caminho absoluto: manda o worktree e um caminho relativo.

- O worktree precisa ter sido reportado pelo Git (`WorkspaceService::resolve_worktree`), e o caminho relativo é resolvido por `resolve_inside`, que recusa `..`, caminho absoluto, barra invertida e symlinks que saem da raiz. Qualquer comando novo que leia disco por pedido do frontend deve passar por esses dois.
- A listagem mostra tudo, menos `.git`; o que o Git ignora vem marcado (`git check-ignore`, um processo por pasta) e aparece esmaecido. Pastas com mais de 5000 itens são cortadas e avisam.
- `file_content.rs` lê e grava texto (`read_file`, `write_file`): limite de 2 MiB, recusa binário e não-UTF-8, e a gravação é atômica (arquivo temporário + `rename`). Cada leitura devolve o hash sha256; a gravação manda o hash lido (`expected_hash`) e falha com `FileChanged` se o disco mudou. Sem hash = sobrescrever de propósito.

## Vigia de arquivos

`src-tauri/src/watching/` observa o worktree que está na tela, para o explorador e o Changes se atualizarem quando um agente escreve. O frontend pede por `watch_worktree` (`use-worktree-watch.ts`, em `App.tsx`), só um worktree por vez, e o comando responde se está vigiando: um worktree com mais de 4000 pastas, ou um sistema que recusa o vigia (limite de inotify), não é vigiado, e as abas voltam à releitura de 4 s.

- `worktree_watcher.rs`: `notify` (inotify, FSEvents, ReadDirectoryChangesW) com uma observação por pasta, sem recursão. `watched_directories.rs` percorre o worktree com o crate `ignore`, então pastas ignoradas pelo Git (`node_modules`, `target`) e `.git` não gastam observação; consequência: mudança dentro de uma pasta ignorada não é avisada. Pastas criadas depois do início ganham observação quando aparecem. O vigia também olha o diretório Git do worktree (`.git`, ou o que o arquivo `.git` de um worktree vinculado aponta) só para `index` e `HEAD`.
- Eventos em rajada viram um só: o relatório sai depois de 250 ms de silêncio, e no máximo 1 s depois do primeiro. `change_summary.rs` (pura) reduz a rajada a `WorktreeChanged { worktreePath, directories, everything, git }`: as pastas cujo conteúdo mudou, relativas ao worktree (`""` é a raiz); `everything` quando passam de 200; `git` quando `index` ou `HEAD` mudaram.
- Todo comando git do Lynx roda com `GIT_OPTIONAL_LOCKS=0` (`git_command.rs`): uma leitura nunca reescreve o índice, senão o vigia a veria e a tela leria de novo, em ciclo.
- Frontend: `apply-worktree-change.ts` recarrega as pastas do explorador que já foram listadas (`directoriesToReload`, pura) e relê o Changes, ou o `refreshWorktreeGit` inteiro quando `git`. O `load` do explorador recarrega uma pasta pronta em silêncio e não troca o objeto se a listagem é igual, para um agente escrevendo sem parar não redesenhar a árvore. Arquivo aberto no editor não é recarregado: o aviso de conflito ao salvar continua sendo a proteção.

## Pastas vinculadas

Um workspace ou grupo pode seguir um diretório do disco pelo campo “Link to a folder on disk”. A varredura descobre o primeiro repo de cada ramo; o Lynx não move, apaga nem renomeia diretórios físicos.

- A raiz vinculada e suas exclusões ficam no SQLite. `linked_folder_scan.rs` lê o disco sem chamar Git, e `linked_projection.rs` devolve o resultado com IDs determinísticos e caminhos canônicos. `linked_folders.rs` reutiliza a última leitura por alguns segundos. A projeção não gera linhas comuns até desvincular ou mover explicitamente um projeto.
- O workspace mostra até um nível de grupos mesmo quando o diretório tem mais níveis. Os vínculos legados continuam gerenciáveis em “Manage current workspace”, inclusive se a raiz estiver sob um grupo antigo.
- Mover um projeto descoberto grava seu mesmo ID e caminho na nova posição e o exclui da origem vinculada na mesma transação. Uma varredura não o duplica nem o redescobre se a entrada explícita for removida. Um projeto já registrado nunca é movido por “Add project”.
- As pastas espelhadas não podem ser editadas enquanto refletirem o disco. “Rescan folder” força uma nova leitura; “Unlink from disk…” mantém os projetos presentes como entradas comuns. A comparação por caminho canônico evita duplicatas; caminhos excluídos não aparecem.
- `refreshAll` lê worktrees em lotes com no máximo seis consultas Git simultâneas, começando pelos repos visíveis. Revarrer só carrega os worktrees dos repos ainda não lidos.
