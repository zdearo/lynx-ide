# Atualizações e releases

## Atualizações

**Lançar uma versão** (um push na `main` com versão maior que a do canal estável publica na hora, para todos):

1. Versão em `package.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` (pacote `lynx-ide`) e `src-tauri/tauri.conf.json`. Minor para função nova, patch para ajuste.
2. Entrada no `CHANGELOG.md` com `### pt` e `### en`, um título e seções `#### Novidades|Melhorias|Correções` (em inglês `Added|Improved|Fixed`; outro nome quebra o parser).
3. Valide: `bun run check`, `bun run rust:check`, `bun run rust:test` e `bun scripts/distribution/docs.mjs`.
4. Commit `chore(release): Lynx X.Y.Z`, PR para a `main` e `gh pr merge --rebase`. O dono não espera o CI do PR quando pede para ir à `main`.
5. Acompanhe o workflow `Build` da `main` até `Publish the update` e confira a versão em `https://lynx.zdearo.dev/downloads/channels/stable.json`.

Lynx se atualiza pelo `tauri-plugin-updater`, com a checagem no Rust (`src-tauri/src/updates/`). `update_state.rs` é puro: as fases que a tela mostra e a regra de quem pode se atualizar sozinho (no Linux, só o AppImage; `.deb` e `.rpm` são da gerência de pacotes). `update_service.rs` checa ao abrir o app e a cada 6 horas, enquanto `updates.checkAutomatically` estiver ligado; guarda o `Update` encontrado, baixa e instala quando o usuário pede, e emite `update-status-changed`. Checar à mão funciona sempre.

O endpoint e a chave pública ficam no `tauri.conf.json`. O endpoint é `https://lynx.zdearo.dev/api/update/{{target}}/{{arch}}/{{current_version}}?channel=stable`, servido pelo Worker do lynx-ide-web. Os instaladores e o `channels/stable.json` ficam no bucket `lynx-releases-prod`, em `lynx.zdearo.dev/downloads`, que é público: nada além de artefato de release entra lá.

Na tela (`settings/UpdatesSettings.tsx`, aba Updates), uma nova versão aparece como aviso no app, uma vez por versão (`updates/notify-update.ts`). Com a janela fora de frente e `notifications.onUpdate` ligado, sai também uma notificação do sistema. Reiniciar fecha terminais e agentes, por isso pede confirmação.

Publicação: o job `publish` de `.github/workflows/build.yml` e `scripts/release-manifest.mjs`. O script monta o manifesto e o valida com uma cópia do contrato `validateManifest` do Worker antes de qualquer upload. Os instaladores não passam por artefato do GitHub (a cota de armazenamento já travou releases): os jobs de build os sobem para o bucket privado `lynx-releases-staging`, em `<run_id>/`, junto de um `files-<OS>.txt` com os nomes; o job `publish` os baixa de lá e os apaga no fim. Regra de 7 dias no bucket para o que sobrar. Secrets: `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` e `CLOUDFLARE_API_TOKEN`; variável: `CLOUDFLARE_ACCOUNT_ID`. Com `createUpdaterArtifacts` ligado, `tauri build` precisa de `TAURI_SIGNING_PRIVATE_KEY` no ambiente.
