---
title: Gatilhos
description: Acorde um bot por eventos do GitHub ou por webhooks assinados, e entenda o receptor local e o escopo de cada turno.
order: 2
icon: zap
---

# Gatilhos

Um gatilho recebe um evento de uma [conexão](./connectors.md) e o bot decide como cumprir a instrução escrita por você. Não é um fluxo de revisão de PR. Cada execução aparece em **Work**, com a conversa que o bot abriu, e um evento não vira sozinho uma tarefa do Team.

Com o app oficial do GitHub, a concessão normal do repositório já permite que um gatilho ativo de PR publique um comentário seguindo suas instruções, sem chave no executor. A configuração de publicadores mais abaixo é só para instalações legadas.

## Configurar

1. Em **Connections**, crie a fonte: **Pull requests and failed workflows**, **Failed workflow alerts** ou **Signed custom webhook**. Teste e habilite.
2. Em **Bot → Configuration → Triggers → New trigger**, escolha o tipo de conexão e, havendo mais de uma fonte, qual. Marque ao menos um evento, defina filtros e escreva as instruções.
3. Salve e habilite o gatilho. Um gatilho novo começa pausado; **editar pausa de novo** até você habilitar. Habilitar não reprocessa eventos anteriores.
4. Acompanhe fila, andamento e conversa em **Work**.

Eventos do GitHub: PR aberto, reaberto, atualizado, pronto para revisão e workflow falho. Filtros: branch, label e ignorar rascunhos. Digite `/` ou `skill://` nas instruções para citar até quatro skills habilitadas no bot; isso não concede permissões novas.

Limites: 24 regras por bot. Se a fila de uma regra estiver cheia, a entrega recebe `503` sem gravar recibo nem trabalhos parciais, e o remetente deve tentar de novo.

Exemplo: PR para `main` com a label `review`: “Leia os arquivos alterados. Se houver problema de comportamento, explique o impacto e proponha comentário por linha. Não invente resultado de testes.” Um segundo gatilho pode receber só falhas de CI e pedir um resumo em Work.

## O que dispara sozinho

Um gatilho só começa sozinho quando quem causou o evento (o `sender` do payload assinado pelo GitHub) tem permissão de escrita no repositório, conferida pelo seu `gh`. Todo o resto espera no **Inbox** até você escolher **Run** ou **Dismiss**: remetente sem escrita ou que o `gh` não confirma, eventos de **fork** e webhooks genéricos, que não dizem quem os enviou. Rodar um evento de fork pelo Inbox não libera testes nem mudança de código.

Se não há nada novo, a execução não deixa conversa nem aviso.

## Mudança de código

Num evento do GitHub, o bot pode pedir **uma** mudança de código por execução. O Lynx cria um worktree e um branch novos no projeto cujo `origin` é o repositório do evento e abre ali uma conversa com o Claude Code, que aparece no projeto e nunca roda em YOLO, mesmo que seu modo de lançamento seja esse:

- editar arquivos do worktree é livre;
- todo comando, todo acesso à rede e a leitura de `.env` e outros segredos perguntam, e o pedido espera no Inbox;
- suas configurações, hooks, skills e servidores MCP do Claude, e os do repositório, não são carregados, então não liberam nada;
- a restrição vale enquanto a conversa existir, inclusive nas suas mensagens, e ela não troca de agente.

Essa conversa não usa as ferramentas do Lynx e o resultado não volta ao bot. A pergunta é do Claude Code: aprove só o que você leu.

## Recebimento local

O executor recebe todos os webhooks em `POST /hooks/<id>` em `http://127.0.0.1:47180`. O listener só liga com uma conexão configurada (ou durante o teste inicial). Se a porta estiver ocupada, defina `LYNX_BOT_WEBHOOK_PORT` antes de iniciar o Lynx. Não há relay, polling nem túnel automático.

Para receber de fora, publique **só a rota do webhook** no seu túnel ou proxy HTTPS, sem alterar corpo nem cabeçalhos de assinatura e timestamp. **Public HTTPS origin** (preferência global opcional) só monta a URL pública para copiar; não publica nada. O Lynx precisa estar rodando, ou rode o executor num host sempre ligado. Uma worktree SSH não move o bot nem a URL.

### Assinatura e entrega

Envie um objeto JSON de até 256 KiB com `Content-Type: application/json`. Conexões novas usam a assinatura v2:

- `X-Lynx-Timestamp`: segundos Unix, tolerância de cinco minutos.
- `X-Hub-Signature-256: sha256=<hex>`: HMAC-SHA256 de `<timestamp>.<corpo JSON original>`, com o segredo exibido como texto.
- `event_id` opcional no JSON: 1 a 128 caracteres (letras ASCII, números, `.`, `_`, `-`, `:`). Mantenha o mesmo ID ao reenviar o mesmo evento. Sem ele, a deduplicação vale para o mesmo timestamp e os mesmos bytes. Há 1.000 recibos por origem.

Conexões locais antigas assinam só o corpo. Para migrar: faça o emissor enviar o timestamp, **gire o segredo**, atualize o emissor, teste e reabilite. O GitHub usa a assinatura própria sobre o corpo bruto; um `ping` assinado recebe `200` sem gerar trabalho.

| Resposta | Significado                                                                                    |
| -------- | ---------------------------------------------------------------------------------------------- |
| `202`    | Recibo e todos os trabalhos foram salvos (o bot ainda não terminou)                            |
| `200`    | Duplicata, ou evento ignorado (outro repositório, ação não aceita, workflow não falho, `ping`) |
| `204`    | Teste interno ou conexão pausada                                                               |
| `503`    | Fila cheia; tente de novo depois                                                               |

O corpo e os cabeçalhos não são gravados; só os campos de contexto selecionados entram no trabalho. Com o executor desligado a entrega não chega.

Conexões do antigo relay ficam marcadas como antigas e não recebem: remova, crie a local e atualize o remetente. Gatilhos que apontavam para ela ficam pausados até você escolher a nova fonte.

## Campos de webhook personalizado

Em uma conexão **Webhook**, abra **Webhook payload**:

- **Example**: cole um JSON para escolher campos pelo nome (não é salvo nem enviado). **Continue without example** permite digitar JSON Pointer, como `/deploy/status`.
- **Filters**: todas as condições devem combinar. Equals e Does not equal comparam valores tipados, sem converter texto em número ou booleano; campo ausente não combina. Exists aceita campos presentes, mesmo `null`, objeto ou array.
- **Context**: só os campos escalares que o bot deve receber. Usar um campo no filtro não o inclui no contexto.
- **Preview**: mostra separadamente se o gatilho rodaria e o que o bot receberia.

O bot recebe os escalares como dados do evento, separados da sua instrução, e eles não concedem acesso a ferramentas nem projetos. Editar ou pausar um gatilho com campos descarta imediatamente o que estava pendente, localmente.

## Escopo dos turnos

O próprio turno do gatilho tem ferramentas mais estreitas que um chat normal: não herda pastas, comandos de máquina, navegador, MCP customizado nem orquestração do Team. Pode usar conectores de leitura já concedidos. Para ler um PR, o GitHub deve estar concedido para o **mesmo repositório** do evento; número do PR e commit vêm do evento.

Publicar e testar são autorizações separadas e começam desligadas. O Lynx só publica revisão do tipo **COMMENT**, ligada ao commit, com comentários por linha válidos no diff. Se a publicação não for confirmada, confira o PR antes de repetir: não há reenvio automático.

### Instalações legadas: autoridade do executor

O processo lê `bot-trigger-authority.json`, ao lado da pasta `bots` do perfil. É privado do dono do executor, fora das pastas dos bots; no Linux, modo `0600`. Não o coloque, nem a chave privada, num repositório ou skill.

```json
{
  "checks": [
    {
      "name": "backend",
      "bot": "lume",
      "sourceId": "<id do webhook ativo no Lynx>",
      "repositoryId": 123,
      "profile": {
        "projectId": "<id do projeto registrado no Lynx>",
        "worktree": "<caminho absoluto do checkout local registrado>",
        "argv": ["cargo", "test", "--workspace", "--offline"]
      }
    }
  ],
  "publishers": [
    {
      "bot": "lume",
      "sourceId": "<id do webhook ativo no Lynx>",
      "repositoryId": 123,
      "installationId": 456,
      "appId": 789,
      "privateKeyFile": "/caminho/privado/fora/dos/bots/github-app.pem"
    }
  ]
}
```

Publicar exige uma GitHub App instalada no repositório com **Pull requests: write** e **Contents: read**. O perfil de teste roda `argv` fixo numa cópia descartável dos arquivos rastreados do commit exato, no Linux com Bubblewrap, sem `.git`, arquivos não rastreados, configuração pessoal ou credenciais. O executor recusa forks, SHA ausente, checkout de outro escopo e falta de isolamento. O objeto Git precisa **já estar** no checkout registrado (não há fetch automático) e não há limites de CPU, RAM e disco: use código e host sob seu controle.

## Gatilhos de um bot no host

Um [bot num host SSH](overview.md) recebe e executa os gatilhos no próprio host, com o Lynx fechado. Nas configurações dele, **Webhooks on this host** cria o receptor (GitHub, informando `owner/repository`, ou genérico), e **Triggers** cria a regra, que pode citar skills do bot. O receptor escuta só em loopback no host: aponte o seu túnel para lá. Valem as mesmas regras de quem dispara sozinho; o resto espera no **Inbox** (atualizado a cada minuto, com o host conectado). Cada execução fica fora das conversas. Um bot Claude tem as mesmas ferramentas de uma execução neste computador: lê o evento e o PR (com o `gh` do host), roda o perfil de teste configurado no host (`~/.lynx-server/bots/bot-trigger-authority.json`, sobre um checkout registrado nele) e publica a revisão com um GitHub App configurado no mesmo arquivo, quando a regra autoriza. Bots de ChatGPT e OpenCode só relatam. **Mudar código** cria worktree e branch novos no projeto registrado daquele host cujo `origin` é o repositório do evento, e uma conversa do Claude Code que pede confirmação antes de comandos, rede e segredos; ela aparece neste computador entre as conversas do projeto, onde você responde. Se o computador estiver desligado, o agente trabalha até precisar de você e a conversa aparece quando ele voltar. As **contas conectadas** do bot continuam neste computador: a execução lê contas e o PR e publica comentários por elas, pelo Lynx aberto e conectado. Enquanto ele estiver fora, as execuções de um bot com contas esperam na fila. Depois de reiniciar o host, o serviço só volta quando um Lynx se conectar.

## Serviço Linux sem desktop

```sh
lynx-ide --bot-host serve --profile /caminho/absoluto/perfil-privado --claude /caminho/absoluto/claude
```

Usa um perfil separado, provisionado pelo administrador e pertencente a uma conta sem privilégios, com `bots`, `provider-home/.claude`, `headless-profile.json` (versão 1) e a conexão assinada com sua regra. A conta Claude precisa estar configurada naquela máquina. Não use o mesmo perfil no desktop enquanto o serviço roda.

**Limite atual:** o serviço não tem Inbox nem confere remetente; só executa gatilhos genéricos de relatório com Claude, sem chamadas de ferramentas: nada de revisão GitHub, publicação, testes ou Team.

Para adicionar um webhook a um bot já inscrito, pare o serviço e crie um arquivo privado (`0600`):

```json
{
  "name": "Relatar deploys",
  "instructions": "Resuma o status do deploy recebido.",
  "publicOrigin": "https://hooks.example.com",
  "webhookPayload": {
    "filters": [
      {
        "path": "/kind",
        "op": "equals",
        "value": { "kind": "string", "value": "deploy" }
      }
    ],
    "contextPaths": ["/status"]
  }
}
```

```sh
lynx-ide --bot-host webhook --profile /caminho/absoluto/perfil-privado \
  --claude /caminho/absoluto/claude --bot nome-do-bot --config /caminho/privado/webhook.json
```

O comando testa o loopback, grava conexão e gatilho e mostra o segredo uma vez: rode num terminal privado. Depois inicie `serve` de novo na mesma porta e configure o encaminhamento público. Para 24/7, rode `serve` sob um supervisor com reinício automático.

## Veja também

- [Conectores](./connectors.md)
- [Permissões](./permissions.md)
