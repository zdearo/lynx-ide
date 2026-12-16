---
title: Emulador Android
description: Anexe um emulador Android ao worktree, veja a tela no Team e use as ferramentas emulator_* com escopo, compartilhamento e limites explícitos.
order: 5
icon: smartphone
---

# Emulador Android

O Lynx controla emuladores Android (AVDs) e dispositivos via ADB no Linux e no Windows. Cada sessão de emulador pertence a um worktree e aparece no mapa **Team** como um cartão interativo.

## Requisitos

- Android SDK com `platform-tools` (`adb`) e o pacote `emulator`. O Lynx procura `ANDROID_HOME`, `ANDROID_SDK_ROOT`, `~/Android/Sdk` e o `adb` do `PATH`.
- No Linux, a transmissão usa diretamente o `scrcpy-server` local em `/usr/share/scrcpy/scrcpy-server` (versão validada 5.0.1), que envia H.264 cru por um túnel ADB privado e é decodificado pelo `ffmpeg`. O streaming não abre janela, limita o lado maior a 1920 px e 30 fps, e envia o toque direto pelo túnel. Se o servidor ou o `ffmpeg` faltarem ou o primeiro quadro não chegar, a tela cai para capturas `screencap` via ADB. O streaming não usa FIFO.
- No Windows, a transmissão usa somente `screencap` via ADB, sem `scrcpy-server`, `ffmpeg` nem FIFO.

## Anexar e controlar

No mapa do Team, **Add emulator** lista os emuladores rodando e os AVDs. Escolher um AVD desligado inicia o emulador com `-no-window`, e escolher um emulador ou aparelho já rodando apenas anexa a sessão. É possível ter vários emuladores no mesmo worktree.

O cartão mostra a tela, aceita toque, arrasto, teclado e botões Android e pode ser redimensionado, minimizado ou focado como os outros cartões de mídia. **Disconnect** desconecta a sessão mantendo o emulador rodando. **Stop** encerra a sessão e só desliga o emulador quando ele foi iniciado pelo Lynx para aquele worktree. Aparelhos físicos e emuladores externos nunca são desligados pelo Lynx. Um dispositivo que aparece como `Unauthorized` no ADB aparece como indisponível e só pode ser anexado depois de autorizado.

## Ferramentas para agentes

Agentes iniciados em um terminal do Lynx recebem as ferramentas `emulator_*` pela CLI e pela skill `lynx` gerada:

- `emulator_list` mostra as sessões acessíveis e os AVDs livres.
- `emulator_open` reutiliza o emulador da própria sessão ou inicia um AVD livre. `emulator_close` fecha uma sessão criada pela própria sessão.
- `emulator_screenshot` devolve a imagem, que a CLI salva em arquivo e imprime o caminho, como `browser_screenshot`. `emulator_inspect` devolve a hierarquia UIAutomator em JSON.
- `emulator_tap`, `emulator_swipe`, `emulator_type` e `emulator_key` usam coordenadas normalizadas de 0 a 1 e chaves ou botões Android estruturados, sem argumentos de shell livres.
- `emulator_type` aceita texto ASCII imprimível dos EUA, além de quebra de linha, retorno de carro e tabulação, e recusa outros caracteres de controle ou fora desse conjunto.
- `emulator_key` aceita combinações de modificadores (Shift, Control, Alt e Meta) usando `adb input keycombination`, disponível no Android 12 ou mais novo. Teclas e botões sem modificadores funcionam nas versões anteriores.
- `emulator_install` só aceita um APK regular dentro do worktree, com caminho relativo. `..`, caminho absoluto e symlink para fora são recusados. `emulator_launch` inicia um pacote pelo nome, e `emulator_logs` lê um trecho limitado do logcat.

O dono vem sempre da sessão autenticada, nunca de um argumento. O acesso é revalidado e serializado a cada chamada. Sessões da pessoa não são acessíveis, e outra sessão ou worktree não enxerga a sessão alheia.

## Compartilhar e revogar

Um orquestrador da Equipe do mesmo worktree pode compartilhar uma sessão de emulador criada pela própria sessão com outro membro vivo usando `emulator_share` (`sessionId`, `memberId`) e retirá-la com `emulator_revoke`. O membro compartilhado pode listar, ler e agir na sessão, mas não fechar, compartilhar ou revogar. O compartilhamento fica ligado à sessão atual do membro. Revogar, encerrar a sessão ou mudar a sessão do membro remove o acesso na chamada seguinte, e nada restaura uma revogação.

## Privacidade e dispositivos

Não há ACL manual de dispositivos ainda. Por isso a CLI restringe os agentes ao **AVD próprio** (iniciado pelo Lynx para aquela sessão) ou a uma **sessão cedida explicitamente** por `emulator_share`. Aparelhos físicos, emuladores iniciados fora do Lynx e dispositivos anexados ao canvas apenas para uso manual são **negados** aos agentes mesmo que já estejam anexados. Eles não aparecem em `emulator_list` e não podem ser abertos por id. Um AVD já em uso por outro agente ou worktree também não é reaberto pelo nome. É preciso usar a sessão compartilhada ou escolher um AVD livre.

Bots e terminais SSH remotos não usam o emulador Android e recebem uma mensagem clara explicando o motivo.
