---
title: Configurações
description: "Mapa das configurações do Lynx: seções, busca, o arquivo config.json e o que cada ajuste controla."
order: 1
icon: settings
---

# Configurações

As configurações abrem em tela cheia, sem desmontar o workspace. Valem para esta instalação do Lynx.

## Abrir e procurar

- Atalho: `Cmd+,` no macOS, `Ctrl+,` nos demais, ou **Settings** na barra primária.
- **Back to workspace** volta ao trabalho.
- A caixa **Search settings** encontra ajustes pelo nome ou por palavras relacionadas (por exemplo "font size", "shell" ou "worktrees folder") e leva direto ao campo. Cada resultado mostra o valor atual quando é seguro exibi-lo.
- **Reset to default** devolve um campo ao padrão.

## Seções

| Seção            | O que controla                                                                                                                                                                  |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Overview         | Atalhos comuns e o que precisa de atenção                                                                                                                                       |
| Terminal         | Aparência (fonte, tamanho, tema, cores do texto) e comportamento (shell, scrollback, copiar ao soltar, sino, fechamento, terminais em processo separado)                        |
| Projects         | **Worktrees**: pasta onde ficam os novos worktrees. **Git**: agente, estilo e instruções da mensagem de commit                                                                  |
| Agents & Team    | **Setup**: ligar agentes, modo de lançamento e argumentos. **Team**: orquestração. **Plan limits**: uso dos planos no rodapé                                                    |
| Bots & accounts  | Provedores dos bots, memória e roteamento de modelo                                                                                                                             |
| Connections      | Apps conectados uma vez; cada bot escolhe o que usa                                                                                                                             |
| Browser & access | **Permissions**: o que os agentes fazem no browser, em quais sites, e as permissões adicionais de scripts, upload e download. **Browser engine**: instalar ou atualizar o motor |
| System           | Notificações do sistema                                                                                                                                                         |
| Advanced         | Captura de desempenho e o caminho do arquivo de configuração                                                                                                                    |
| Updates          | Verificar e instalar novas versões                                                                                                                                              |

Detalhes: agentes em [Agentes](../agents/overview.md), orquestração em [Equipe](../agents/team.md), browser em [Browser](../workspace/browser.md).

## Ajustes que mais importam

- **Worktrees folder**: vale só para worktrees novos; vazio cria ao lado de cada repositório. Os existentes não se movem.
- **Shell** (Terminal): programa dos terminais novos; padrão é o shell de login.
- **Launch mode** (Agents): Manual ou YOLO. Veja [Agentes](../agents/overview.md).
- **Commit message agent**: Automatic usa o primeiro instalado entre Claude Code, Codex e OpenCode.
- **Browser permissions**: **Full control**, **Read only** ou **Nothing** e a lista de sites. As capacidades adicionais (**Run scripts in pages**, **Upload files into pages**, **Download files from pages**) começam desligadas, pedem confirmação e ainda exigem Full control. Veja [Browser](../workspace/browser.md).
- **Notifications**: avisos de agente concluído, agente precisa de você e nova versão, só com a janela fora de foco. O sistema precisa permitir notificações para o Lynx.
- **Updates**: verificação automática ao iniciar e a cada poucas horas. Atualizar troca só o app; projetos, worktrees e configurações ficam. No Linux, a atualização automática só funciona no AppImage.

## O arquivo config.json

As preferências ficam em `~/.lynx/config.json` (a variável `LYNX_HOME` troca a pasta). **Advanced > Config file** abre o arquivo ou copia o caminho. Pode editá-lo à mão:

- Um campo inválido é avisado e usa o padrão, sem derrubar o resto.
- Só as chaves diferentes do padrão são gravadas; chaves desconhecidas e a ordem são preservadas.
- Se o arquivo não for JSON válido, o Lynx **não o sobrescreve**: mostra um aviso e desabilita os campos até você corrigi-lo.
- Segredos (tokens de login) nunca ficam nesse arquivo.
- Mudanças feitas por fora valem sem reiniciar.

Exemplo, só para ilustrar as chaves:

```json
{
  "agents": {
    "launchMode": "manual",
    "launchArguments": { "claude": "--model opus" }
  },
  "browser": {
    "agentAccess": "readOnly",
    "allowedSites": ["example.com"],
    "agentEvaluate": false,
    "agentUpload": false,
    "agentDownload": false
  },
  "orchestration": { "enabled": true }
}
```

## Veja também

- [Hosts SSH](../remote/ssh.md)
