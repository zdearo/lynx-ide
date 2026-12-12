---
name: lynx-release
description: Prepara uma release do Lynx. Investiga commits e PRs reais desde o último bump publicado, escreve as notas em CHANGELOG.md e confere versões e fluxo de release. Use ao preparar ou revisar uma versão do Lynx.
---

# Lynx release

Não execute commit, push, tag, deploy nem publicação sem pedido explícito. Trabalhe só na branch indicada pelo usuário.

## 1. Achar o último bump publicado

Confira a versão publicada em https://lynx.zdearo.dev/downloads/channels/stable.json e encontre o commit que introduziu esse número. Se o canal estiver indisponível, explicite a incerteza.

`git log -G '"version"' -p -- src-tauri/tauri.conf.json`

Use esse commit como base mesmo quando não houver tag.

## 2. Investigar o que mudou

- `git log <base>..HEAD --format='%h %s'` e, para cada commit relevante, `git show --stat`.
- Quando o commit citar `(#N)`, leia o PR com `gh pr view N` (se `gh` estiver disponível).
- Descreva só o que o código realmente mudou; ignore commits internos sem efeito para o usuário.

## 3. Escrever CHANGELOG.md (raiz)

Formato obrigatório:

- Primeira linha: `# Changelog`.
- Por versão: `## X.Y.Z` (sem `v`, sem data), versões novas no topo.
- `### pt`, e na linha seguinte um título editorial em texto puro.
- Subseções `#### Novidades`, `#### Melhorias`, `#### Correções` (omita as vazias), só com itens `- texto` de uma linha, sem HTML.
- `### en`, título em inglês, e `#### Added`, `#### Improved`, `#### Fixed` com itens equivalentes aos de pt.
- Linhas em branco são permitidas. Para mídia opcional, inclua `![Descrição](docs/assets/exemplo.webp)` nos dois idiomas. O gerador aceita PNG, JPG, WebP, GIF, MP4 e WebM.

## 4. Conferir versões e fluxo atual

- A versão deve ser a mesma em `package.json`, `src-tauri/Cargo.toml` e `src-tauri/tauri.conf.json` (e lockfiles, se versionarem).
- Leia `.github/workflows/` (`build.yml`, `docs.yml`) e `scripts/distribution/` para ver o fluxo real de publicação antes de descrevê-lo.
- Valide as notas e a documentação com `bun scripts/distribution/docs.mjs`.

## 5. Entrega

Reporte versão proposta, itens do changelog e divergências encontradas. Aguarde pedido explícito antes de publicar.
