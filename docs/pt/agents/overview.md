---
title: Agentes
description: Ligue Claude Code, Codex, OpenCode e OMP no Lynx, acompanhe o status de cada sessão e escolha como eles iniciam.
order: 1
icon: bot
---

# Agentes

O Lynx roda agentes de código (CLIs) em terminais, cada um no seu worktree. Esta página mostra como ligar um agente, o que isso muda na sua máquina e como ler o status de cada sessão.

## Agentes suportados

Claude Code, Codex, OpenCode e OMP. Qualquer outro programa continua funcionando como shell ou comando personalizado, mas sem status, hooks nem ferramentas do browser.

## Ligar um agente

1. Abra **Settings** (`Cmd+,` no macOS, `Ctrl+,` nos demais) e vá em **Agents & Team > Setup**.
2. Em **On this computer** ficam os agentes encontrados no seu `PATH`. Ligue a alavanca do agente que quer usar. Os que aparecem em **Not found on this computer** precisam ser instalados fora do Lynx; depois use **Check again**.
3. Pronto: vale na hora, sem confirmação. Sessões já abertas continuam como estavam.

Ligar um agente faz três coisas:

- O Lynx passa a acompanhar as sessões dele (status na sidebar).
- Ele aparece no menu de **New terminal**.
- Ele recebe as ferramentas do [browser](../workspace/browser.md) e a skill `lynx` (usada também pela [Equipe](team.md)).

Para isso o Lynx grava **só entradas próprias** nas configurações do agente (hooks, plugin ou extensão, a skill e uma permissão para a CLI do Lynx). Desligar remove essas entradas. O resto da configuração do agente não é tocado.

Estados da integração: **Active** (pronto), **Detected** (achado, ainda desligado), **Partial setup** (alguma entrada faltando: use **Repair Lynx integration**) e **Settings cannot be read** (corrija o arquivo de configuração do agente e use **Check again**).

## Iniciar uma sessão

Use **New terminal** (`Ctrl+Shift+T` fora do macOS, `Cmd+T` no macOS) e escolha o agente. Você também pode rodar o comando do agente num shell comum: o Lynx o reconhece pelo processo em primeiro plano ou pelos hooks.

### Modo de lançamento

Em **Setup > New agent sessions > Launch mode**:

- **Manual** (padrão): cada agente mantém seus próprios pedidos de permissão.
- **YOLO**: todo agente ligado inicia com a flag que pula as permissões (por exemplo `--dangerously-skip-permissions` no Claude Code). O Lynx pede confirmação antes de ligar. Só terminais novos são afetados.

### Argumentos de lançamento

Ative **Launch arguments** de um agente para digitar argumentos que vão depois do comando em todo terminal novo, por exemplo `--model opus`. O texto fica numa linha, com até 500 caracteres. Com YOLO ligado, a flag de YOLO vem antes dos seus argumentos.

## Ler o status

A sidebar mostra, sob cada worktree, um badge por agente (até 3, depois `+X`). O status vem **só dos hooks do próprio agente**, nunca da saída do terminal:

| Status           | Significado                                  |
| ---------------- | -------------------------------------------- |
| Working          | O agente está trabalhando                    |
| Needs you        | Espera uma resposta ou permissão             |
| Done             | Terminou; fica marcado até você ver a aba    |
| Waiting (ocioso) | Sem tarefa em andamento                      |
| Unknown          | Sem hook, o Lynx só sabe que o processo roda |

Shells comuns não têm badge. Uma interrupção manual não envia evento de parada: o cartão pode continuar em **Working** até o próximo hook.

Pastas e repos recolhidos mostram um resumo com os agentes rodando e os que precisam de você. Se outro workspace tem um agente esperando, o seletor de workspace avisa.

### Notificações

Com a janela do Lynx fora de foco, o sistema notifica quando um agente termina (**Agent finished**) ou precisa de você (**Agent needs you**). Ajuste em **Settings > System**. Veja [Configurações](../settings/overview.md).

## Retomar conversas

Quando o agente informa o id da conversa, a sessão encerrada aparece na lista de sessões retomáveis da sidebar. O botão de retomar reinicia a conversa com o mesmo modo de lançamento. Claude Code, Codex e OpenCode retomam; o OMP não informa id e não é retomável.

## Fix with AI

Se um commit é recusado por um hook ou há checks falhando, o botão **Fix with AI** manda ao agente um prompt com o erro e os arquivos envolvidos. Só Claude Code, Codex e OpenCode são oferecidos, e só se estiverem ligados.

## Limites de plano

Em **Agents & Team > Plan limits** o Lynx mostra no rodapé quanto dos planos do Claude Code e do Codex você usou, lendo os números das CLIs que você já usa. Dá para escolher entre usado ou restante, layout compacto ou detalhado e os limiares de alerta (**Getting close at**, **Almost used up at**). Desligar **Show in the footer** também para a leitura.

## Próximos passos

- Vários agentes cooperando: [Equipe](team.md).
- Agentes em outra máquina: [Hosts SSH](../remote/ssh.md).

Abaixo do Inbox dá para **fixar até três bots** (no **alfinete** de **Bots**). Clicar num deles abre o chat no centro, sem sair da Home; a seta leva à tela de bots.

## Inbox

O **Inbox**, no topo da **Home**, junta o que os agentes de todos os workspaces esperam de você: pedidos de permissão do chat (respondidos ali mesmo), agentes esperando resposta, trabalhos prontos para revisar e o que ainda está em andamento. Um agente de terminal só pode ser respondido no terminal dele. **Esc** volta para onde você estava e as setas trocam de item.
