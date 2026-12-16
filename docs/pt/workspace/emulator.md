---
title: Emulador Android
description: Anexe um emulador Android ao worktree, veja a tela no Team, autorize sessões manuais ou externas por link visual e use as ferramentas emulator_* com escopo e limites explícitos.
order: 5
icon: smartphone
---

# Emulador Android

O Lynx controla emuladores Android (AVDs) e dispositivos via ADB no Linux e no Windows. Cada sessão de emulador pertence a um worktree e aparece no mapa **Team** como um cartão interativo. Apenas Android é suportado; dispositivos Apple não fazem parte dos emuladores.

## Requisitos

- Android SDK com `platform-tools` (`adb`) e o pacote `emulator`. O Lynx procura `ANDROID_HOME`, `ANDROID_SDK_ROOT`, `~/Android/Sdk` e o `adb` do `PATH`.
- No Linux, a transmissão usa diretamente o `scrcpy-server` local em `/usr/share/scrcpy/scrcpy-server` (versão validada 5.0.1), que envia H.264 cru por um túnel ADB privado e é decodificado pelo `ffmpeg`. O streaming não abre janela, limita o lado maior a 1920 px e 30 fps, e envia o toque direto pelo túnel. Se o servidor ou o `ffmpeg` faltarem ou o primeiro quadro não chegar, a tela cai para capturas `screencap` via ADB. O streaming não usa FIFO.
- No Windows, a transmissão usa somente `screencap` via ADB, sem `scrcpy-server`, `ffmpeg` nem FIFO.

## Anexar e controlar

No mapa do Team, **Add emulator** lista os emuladores rodando e os AVDs. Escolher um AVD desligado inicia o emulador com `-no-window`, e escolher um emulador ou dispositivo já rodando apenas anexa a sessão. É possível ter vários emuladores no mesmo worktree.

O cartão mostra a tela, aceita toque, arrasto, teclado e botões Android e pode ser redimensionado, minimizado ou focado como os outros cartões de mídia. **Disconnect** desconecta a sessão mantendo o emulador rodando. **Stop** encerra a sessão e só desliga o emulador quando ele foi iniciado pelo Lynx para aquele worktree. Aparelhos físicos e emuladores externos nunca são desligados pelo Lynx. Um dispositivo que aparece como `Unauthorized` no ADB aparece como indisponível e só pode ser anexado depois de autorizado. Depois de **Disconnect** e **Reconnect** de uma sessão manual ou externa, é preciso criar um novo vínculo no canvas para voltar a autorizar o agente; o vínculo anterior não é restaurado.

## Ferramentas para agentes

Agentes iniciados em um terminal do Lynx recebem as ferramentas `emulator_*` pela CLI e pela skill `lynx` gerada. Todas aceitam `sessionId` opcional, que escolhe uma sessão de `emulator_list`; sem ele, a ferramenta usa o emulador da própria sessão no worktree.

- `emulator_list` mostra as sessões acessíveis, incluindo as autorizadas por link visual no canvas, e os AVDs livres.
- `emulator_open` reutiliza o emulador da própria sessão ou inicia um AVD livre. `emulator_close` fecha uma sessão criada pela própria sessão.
- `emulator_apps` lista os aplicativos instalados no aparelho. `emulator_current_app` mostra o aplicativo atual. `emulator_restart_app` reinicia um aplicativo pelo pacote.
- `emulator_screenshot` devolve a imagem, que a CLI salva em arquivo e imprime o caminho, como `browser_screenshot`. `emulator_inspect` devolve a hierarquia UIAutomator em JSON.
- `emulator_find`, `emulator_click`, `emulator_wait_for` e `emulator_assert` usam um seletor de UI exato, um objeto com pelo menos um de `text`, `resourceId`, `description` ou `className`; os campos presentes são combinados com AND e os valores são strings exatas. `emulator_find` lista todos os elementos que casam, `emulator_click` clica no único elemento e recusa ausência ou ambiguidade, `emulator_wait_for` espera o elemento aparecer com `timeoutMs` opcional até 30000 ms e `emulator_assert` verifica a existência (`exists` padrão `true`; `false` exige que nada case).
- `emulator_tap`, `emulator_swipe`, `emulator_type` e `emulator_key` usam coordenadas normalizadas de 0 a 1 e chaves ou botões Android estruturados, sem argumentos de shell livres.
- `emulator_type` aceita texto ASCII imprimível dos EUA, além de quebra de linha, retorno de carro e tabulação, e recusa outros caracteres de controle ou fora desse conjunto.
- `emulator_key` aceita combinações de modificadores (Shift, Control, Alt e Meta) usando `adb input keycombination`, disponível no Android 12 ou mais novo. Teclas e botões sem modificadores funcionam nas versões anteriores.
- `emulator_install` só aceita um APK regular dentro do worktree, com caminho relativo. `..`, caminho absoluto e symlink para fora são recusados. `emulator_launch` inicia um pacote pelo nome, e `emulator_logs` lê um trecho limitado do logcat.
- `emulator_report` recebe `title` e `steps` (`name`, `status` `passed`, `failed` ou `skipped`, e `detail` opcional) e gera um relatório Markdown legível. Com `screenshot` `true` (padrão `false`), a resposta inclui ainda um PNG da tela como evidência, que a CLI salva em arquivo e imprime o caminho. O relatório não é persistido no servidor.

O dono vem sempre da sessão autenticada, nunca de um argumento. O acesso é revalidado e serializado a cada chamada, e o escopo é por worktree: outra sessão ou worktree não enxerga a sessão alheia.

## Autorização: AVD próprio, compartilhamento e link no canvas

Um agente pode usar o **AVD próprio**, iniciado pelo Lynx para a sessão dele no worktree. Um orquestrador da Equipe do mesmo worktree pode compartilhar o **AVD próprio dele** com outro membro vivo usando `emulator_share` (`sessionId`, `memberId`) e retirá-lo com `emulator_revoke`; o compartilhamento é só para o próprio AVD do agente, não para sessões manuais ou externas. O membro compartilhado pode listar, ler e agir na sessão, mas não fechar, compartilhar ou revogar. O compartilhamento fica ligado à sessão atual do membro. Revogar, encerrar a sessão ou mudar a sessão do membro remove o acesso na chamada seguinte, e nada restaura uma revogação.

Para qualquer **sessão manual ou externa** (aparelho físico, emulador iniciado fora do Lynx ou dispositivo anexado ao canvas para uso manual), a única autorização é um **link visual no canvas entre o agente e a sessão**: o link concede controle total ao agente vinculado e removê-lo revoga o acesso na chamada seguinte. Não existem níveis de permissão, modal de aprovação nem pausa, e vários agentes podem ter links para a mesma sessão. O agente nunca autoriza a si próprio; quem cria e remove os links é a pessoa no canvas.

O controle total concedido pelo link vale para as **ferramentas `emulator_*` do Lynx**; não é um sandbox para o `adb` chamado diretamente pelo shell do agente.

## Privacidade e dispositivos

Sessões manuais ou externas só ficam acessíveis ao agente que tem um link visual no canvas para elas. Um AVD já em uso por outro agente ou worktree não é reaberto pelo nome; use o AVD compartilhado por `emulator_share` ou escolha um AVD livre. Sessões da pessoa sem link continuam inacessíveis.

Bots, terminais SSH remotos e outros worktrees não usam o emulador Android e recebem uma mensagem clara explicando o motivo.
