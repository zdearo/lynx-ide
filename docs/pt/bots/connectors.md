---
title: Conectores
description: Conecte GitHub, Linear, Sentry e webhooks assinados e decida o que cada bot pode usar.
order: 1
icon: plug
---

# Conectores

Conectar uma conta e dar acesso a um bot são duas etapas separadas. Conectar o login não concede nada a nenhum bot.

## Conectar e conceder

1. Em **Settings → Connections**, conecte GitHub, Linear ou Sentry uma vez por perfil do Lynx.
2. Em **Bot → Connections → Add connection**, escolha o que aquele bot pode usar. Se a conta ainda não existe, dá para conectá-la por esse caminho; ainda assim o bot não recebe acesso automaticamente.
3. Conceda (**Grant to this bot**) e, no GitHub, escolha o repositório.

Cada bot precisa da própria concessão. **Revoke from this bot** remove só a concessão daquele bot.

| Conector              | O que o bot consulta                                              | Como conectar                                                                                    |
| --------------------- | ----------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| GitHub                | PRs abertos, execuções de CI e checks dos repositórios concedidos | App oficial do Lynx: autorize no navegador, copie o código exibido e cole em **Connection code** |
| Linear                | Busca e leitura de issues da conta no workspace autorizado        | Login pelo MCP oficial; escopo `read`. Não há filtro por projeto ou equipe                       |
| Sentry                | Organizações e issues acessíveis à conta                          | Login pelo MCP oficial; só leitura. Não há filtro por projeto                                    |
| Signed custom webhook | Avisos assinados na Activity do bot                               | Crie em **Connections**, copie a URL local e o segredo, teste, habilite e encaminhe a rota       |

Conectores não dão acesso a workers, projetos nem canais.

## GitHub

- Adicione cada repositório separadamente. O padrão é **Read only**; **Allow PR review comments** é opcional e por repositório.
- No chat direto, as ferramentas usam o identificador exato mostrado por `bot_connector_list` quando há mais de um repositório. Um [gatilho](./triggers.md) usa o repositório do próprio evento.
- Com comentários liberados, o bot publica revisão do tipo comentário depois que você confirma o comentário específico, ou por um gatilho ativo. Nunca aprova, faz merge nem push.
- Novas conexões exigem o app oficial (serviço separado; a distribuição traz só `LYNX_OFFICIAL_GITHUB_BROKER_URL`). Contas legadas continuam somente leitura: para migrar, remova a conta e conecte pelo app oficial.
- Nunca cole tokens, Client Secrets ou chaves no Lynx.

## Remover uma conta

**Remove account from Lynx** apaga o login e todas as concessões que o usam, para todos os bots do perfil. Os [gatilhos](./triggers.md) que dependiam delas param.

- GitHub: o Lynx tenta encerrar a sessão no serviço oficial. Para revogar o OAuth, abra https://github.com/settings/applications, vá em **Authorized GitHub Apps** e use **Revoke**.
- Linear e Sentry: o Lynx tenta revogar os tokens no provedor e informa se foi aceito. Sem confirmação, a conta continua removida do Lynx e você revoga nas configurações do provedor.

## Webhooks que entram na Activity

| Tipo                                   | Para quê                                                                          |
| -------------------------------------- | --------------------------------------------------------------------------------- |
| **Pull requests and failed workflows** | Eventos do GitHub que disparam gatilhos; exige um repositório já concedido ao bot |
| **Failed workflow alerts**             | Só avisos de CI na Activity, sem conta                                            |
| **Signed custom webhook**              | JSON assinado de outro serviço                                                    |

Todos são recebidos pelo receptor local, em `127.0.0.1`. Os dois últimos só registram avisos: não iniciam resposta do bot, não enviam dados ao modelo e não executam comandos. Para receber de fora, publique a rota no seu túnel ou proxy HTTPS (veja [Gatilhos](./triggers.md#recebimento-local)).

**Reaproveitar um receptor.** Em **Pull requests and failed workflows**, se outro bot do mesmo perfil já tem um receptor para o repositório, você pode reutilizar a URL e manter gatilhos e filtros separados, sem cadastrar outro webhook no GitHub. Só vale no mesmo host; não cria túnel, domínio nem relay.

- Rotação, teste, pausa e remoção do receptor ficam na conexão original. Remover o vínculo de um bot não remove o receptor.
- Remover o acesso original do bot, ou desconectar a conta, desativa os vínculos que dependem dele. Ao conceder de novo, configure o vínculo outra vez: gatilhos antigos não voltam sozinhos.
- Conexões do antigo relay aparecem como inertes. Remova, crie a versão local e atualize o webhook no remetente com a nova URL e o novo segredo.

## Veja também

- [Gatilhos](./triggers.md)
- [Permissões](./permissions.md)
