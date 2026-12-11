# Gatilhos dos bots

Gatilhos não são fluxos de revisão de PR. A conexão recebe um evento e o bot decide como cumprir a instrução escrita pelo dono. Cada execução aparece em **Activity**, com a conversa que o bot abriu para tratar o evento. Um evento não vira automaticamente uma tarefa do Team.

## Configurar

1. Em **Connections**, crie um **Signed custom webhook** e deixe **Direct webhook** para receber diretamente no Lynx. Teste e habilite a conexão. **External relay** continua disponível, assim como **GitHub → Set up GitHub event webhook**, que ainda usa o [relay](../services/bot-relay/README.md). A opção antiga **Set up GitHub CI webhook** continua sendo só de avisos.
2. Em **Bot → Configuration → Triggers**, crie um gatilho. Escolha o tipo de conexão e, se houver mais de uma fonte daquele tipo, selecione a fonte. Escolha eventos e filtros e escreva as instruções. Digite `/` ou `skill://` no prompt para citar até quatro skills habilitadas no bot, sem conceder novas permissões. As regras antigas mantêm a skill, que aparece como link ao editar. Salve e habilite o gatilho separadamente. Habilitar não reprocessa eventos anteriores. Editar pausa a regra até nova habilitação.
3. Confira fila, andamento e conversa em **Activity**. Falha de retenção no relay pausa a regra e marca o motivo; a fila não presume que consumiu o intervalo perdido.

Exemplo: PR aberto ou atualizado para `main`, label `review`: “Leia os arquivos alterados. Se houver problema de comportamento, explique o impacto e proponha comentário por linha. Não invente resultado de testes.” Um segundo gatilho pode receber somente falhas de CI e pedir ao mesmo bot um resumo na Activity. O webhook não escolhe o comando nem envia instruções para o bot.

## Recebimento direto: local ou remoto

O executor recebe `POST /hooks/<id>` em `http://127.0.0.1:47180`. O listener só é ligado se houver uma conexão direta configurada (ou durante o teste inicial). O endereço é de loopback do **executor**, não do computador que está configurando o serviço externo. Se a porta estiver ocupada, defina `LYNX_BOT_WEBHOOK_PORT` no processo do Lynx antes de iniciá-lo. Não é necessário criar uma conta ou rodar o relay.

Para receber de fora, publique **só a rota do webhook** no seu túnel ou proxy HTTPS e encaminhe para a URL local, sem mudar corpo ou cabeçalho de assinatura. Em **Public HTTPS origin**, você pode informar o domínio que configurou para que o Lynx monte a URL de copiar. Ele não cria túnel, proxy nem DNS. Em um desktop ligado, o Lynx precisa estar rodando; para 24/7, rode o executor no host que fica ligado. Usar uma worktree SSH não move o bot nem a URL para aquele host.

Envie `Content-Type: application/json` e `X-Hub-Signature-256: sha256=<hex>`, calculado com HMAC-SHA256 sobre os bytes do corpo usando o segredo exibido como texto. O corpo deve ser um objeto JSON com até 256 KiB. `202` confirma o recibo durável e a gravação dos trabalhos correspondentes na fila; não significa que o bot terminou. Uma duplicata responde `200` sem criar trabalho; `204` continua para conexão pausada ou teste interno. `503` indica indisponibilidade temporária, inclusive se a fila estiver cheia; reenvie com atraso. O teste feito no app percorre o HTTP local e não dispara o bot.

A deduplicação usa o conteúdo assinado, nos últimos 1.000 recibos da origem, sujeita ao limite global de retenção. No relay, hooks genéricos exigem `X-Lynx-Timestamp` (segundos desde a época Unix) coberto pelo HMAC — a mensagem assinada é `<timestamp>.<corpo>` — com janela de ±5 minutos, e a deduplicação é por `(timestamp, corpo)`: a mesma entrega repetida responde `200 {"status":"duplicate"}`, enquanto o mesmo corpo com timestamp novo é uma entrega nova. Hooks do GitHub no relay mantêm a assinatura do GitHub sobre o corpo, porque o GitHub não envia timestamp próprio. No recebimento direto, a deduplicação ainda é pelo hash do corpo e a duplicata responde `200` sem corpo; exigir o timestamp no HMAC direto depende de atualização do receptor compartilhado. Para distinguir eventos legítimos iguais no recebimento direto, inclua um identificador único no JSON e mantenha-o igual nas tentativas daquela entrega. O corpo e os cabeçalhos não são gravados. Só os campos de contexto selecionados entram no trabalho. Se o executor estiver desligado, a entrega não chega: cabe ao emissor tentar de novo. O relay é uma opção separada para retenção fora do executor.

## Campos de webhook personalizado

Com uma conexão **Webhook**, abra **Webhook payload**. Em **Example**, cole um JSON de exemplo para selecionar os campos pelo nome. **Continue without example** permite digitar caminhos JSON Pointer, como `/deploy/status`, em vez de escolher da lista. O exemplo não é salvo nem enviado.

Em **Filters**, todas as condições precisam combinar: Equals e Does not equal comparam valores tipados sem converter texto em número ou booleano; campo ausente não combina com nenhum deles. Exists inclui campos presentes mesmo se forem `null`, objetos ou arrays. Em **Context**, selecione apenas os campos escalares que o bot deve receber. Usar um campo no filtro não o inclui no contexto. Ao trocar o exemplo, os campos que já foram selecionados ficam visíveis, mesmo quando o novo JSON não os contém.

Em **Preview**, veja separadamente se o gatilho rodaria e o que o bot receberia. No modo manual, você pode colar um exemplo aqui só para testar, sem mudar o modo de edição. O bot recebe os escalares como dados do evento, separados da instrução do dono; eles não concedem acesso a ferramentas nem a projetos. No modo direto, o executor avalia os campos. No modo relay, a avaliação ocorre no relay atualizado. Nenhum dos dois precisa guardar o corpo cru. Gatilhos sem campos configurados continuam funcionando com relay antigo.

No modo relay, se o relay estiver fora do ar ao pausar ou editar, o bot para de aceitar novos eventos daquela revisão imediatamente. O Lynx avisa que a limpeza remota está pendente, tenta de novo e não reprocessa entregas retidas após reabilitar.

## Escopo dos turnos

Um turno de gatilho tem ferramentas mais estreitas que um chat normal. Não herda acesso bruto a pastas, comandos de máquina, navegador, MCP customizado ou ferramentas de orquestração do Team. Pode usar conectores de leitura que o dono já concedeu. Para ler um PR, o GitHub deve estar conectado e concedido para o **mesmo repositório** do evento; o número do PR e o commit vêm do evento, não dos argumentos do modelo.

Publicar e testar são autorizações separadas e começam desligadas. Quando o gatilho permite publicação, o runner também precisa de uma GitHub App instalada nesse repositório com **Pull requests: write** e **Contents: read**. O Lynx só publica revisão do tipo **COMMENT**, vinculada ao commit e com comentários por linha válidos no diff. Se a tentativa não for confirmada, confira o PR antes de tentar de novo; o Lynx não reenvia automaticamente.

### Autoridade do executor desktop

O processo lê `bot-trigger-authority.json` ao lado da pasta `bots` no perfil do Lynx. É um arquivo privado do dono do executor, fora de todas as pastas dos bots. No Linux, o modo deve ser `0600`. Não coloque esse arquivo ou a chave privada num repositório ou numa skill. Exemplo sem credenciais:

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

O perfil de teste roda os argumentos fixos em uma cópia descartável dos arquivos rastreados do commit exato, no Linux com Bubblewrap. Não copia `.git`, arquivo não rastreado, configuração pessoal nem credencial. O executor recusa forks, SHA ausente, checkout de outro escopo e falta de isolamento. Esta versão exige que o objeto Git **já esteja no checkout registrado**; não faz o fetch automático de PRs. Também não substitui os limites de CPU, RAM e disco que o administrador pode aplicar ao executor. Teste com código e host sob seu controle.

## Serviço Linux sem desktop: modo inicial

O subcomando abaixo usa um perfil separado, previamente provisionado pelo administrador do host, e a conta Claude local ao perfil. Não abre Tauri e não importa sessões ou credenciais do dispositivo do usuário.

```sh
lynx-ide --bot-host serve --profile /caminho/absoluto/perfil-privado --claude /caminho/absoluto/claude
```

O diretório e os arquivos de configuração precisam pertencer a uma conta Linux sem privilégios. O perfil precisa ter os subdiretórios privados `bots` e `provider-home/.claude`, inscrição `headless-profile.json` com versão 1, ID da instância e mapa de bot → ID de encarnação, além da conexão assinada e regra correspondente. A conta Claude precisa estar configurada naquela máquina. O serviço usa a fila persistente do próprio perfil e um bloqueio de processo para evitar dois executores simultâneos.

**Limite atual:** o modo sem desktop executa **gatilhos genéricos de relatório com Claude**, sem chamadas de ferramentas. Não executa revisão GitHub, publicação, testes ou Team no host. Não há transferência automática de perfil ou seleção de host pela UI. Não use o mesmo perfil no desktop enquanto o serviço está em execução.

Para adicionar um webhook direto a um bot já inscrito nesse host, pare o serviço e, com a mesma conta do serviço, crie um arquivo privado (modo `0600`) como:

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

`publicOrigin` e `webhookPayload` são opcionais. Crie a origem e habilite o gatilho explicitamente com:

```sh
lynx-ide --bot-host webhook --profile /caminho/absoluto/perfil-privado \
  --claude /caminho/absoluto/claude --bot nome-do-bot --config /caminho/privado/webhook.json
```

O comando testa o loopback, grava a conexão e o gatilho e exibe o segredo uma vez. Execute num terminal privado, não no log do serviço. Inicie novamente `--bot-host serve` na mesma porta. A URL pública só funciona após configurar o encaminhamento. Para 24/7, rode `serve` num supervisor do host com reinício automático; o notebook pode ficar desligado.
