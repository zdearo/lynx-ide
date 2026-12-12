# Gatilhos dos bots

Com o [GitHub App oficial do Lynx](../services/github-broker/README.md), a concessão normal do repositório já permite que um trigger ativo de PR publique um comentário sob as instruções configuradas, sem chave no executor ou opção extra de escrita. A configuração privada de publicadores descrita abaixo serve somente para instalações legadas.

Gatilhos não são fluxos de revisão de PR. A conexão recebe um evento e o bot decide como cumprir a instrução escrita pelo dono. Cada execução aparece em **Activity**, com a conversa que o bot abriu para tratar o evento. Um evento não vira automaticamente uma tarefa do Team.

## Configurar

1. Em **Connections**, crie a conexão: **Pull requests and failed workflows** (gatilhos de eventos do GitHub, com acesso ao repositório), **Failed workflow alerts** (só avisos de CI na Activity, sem conta) ou **Signed custom webhook** (JSON assinado de outro serviço). Todas são recebidas pelo receptor local do Lynx. Teste e habilite a conexão.
2. Em **Bot → Configuration → Triggers**, crie um gatilho. Escolha o tipo de conexão e, se houver mais de uma fonte daquele tipo, selecione a fonte. Escolha eventos e filtros e escreva as instruções. Digite `/` ou `skill://` no prompt para citar até quatro skills habilitadas no bot, sem conceder novas permissões. As regras antigas mantêm a skill, que aparece como link ao editar. Salve e habilite o gatilho separadamente. Habilitar não reprocessa eventos anteriores. Editar pausa a regra até nova habilitação.
3. Confira fila, andamento e conversa em **Activity**. Se a fila de uma regra estiver cheia, a entrega recebe `503` sem gravar recibo nem trabalhos parciais, para o remetente tentar de novo.

Exemplo: PR aberto ou atualizado para `main`, label `review`: “Leia os arquivos alterados. Se houver problema de comportamento, explique o impacto e proponha comentário por linha. Não invente resultado de testes.” Um segundo gatilho pode receber somente falhas de CI e pedir ao mesmo bot um resumo na Activity. O webhook não escolhe o comando nem envia instruções para o bot.

## Recebimento local

O executor recebe todos os webhooks — genéricos e do GitHub — em `POST /hooks/<id>` em `http://127.0.0.1:47180`. O listener só é ligado se houver uma conexão configurada (ou durante o teste inicial). O endereço é de loopback do **executor**, não do computador que está configurando o serviço externo. Se a porta estiver ocupada, defina `LYNX_BOT_WEBHOOK_PORT` no processo do Lynx antes de iniciá-lo. Não há relay remoto, polling externo nem túnel automático: expor a rota é sua responsabilidade.

Para receber de fora, publique **só a rota do webhook** no seu túnel ou proxy HTTPS e encaminhe para a URL local, sem mudar o corpo nem os cabeçalhos de assinatura e timestamp. Em **Public HTTPS origin** (preferência global opcional, editável na conexão sem recriar endpoints), você pode informar o domínio que configurou para que o Lynx monte a URL pública de copiar de todos os webhooks; ele só monta o texto, não publica nada nem cria túnel, proxy ou DNS. Conexões criadas antes com origem própria mantêm essa origem como alternativa quando a preferência global está vazia. Em um desktop ligado, o Lynx precisa estar rodando; para 24/7, rode o executor no host que fica ligado. Usar uma worktree SSH não move o bot nem a URL para aquele host.

Conexões criadas pelo antigo relay continuam listadas, marcadas como antigas, mas não recebem nem podem ser habilitadas: o Lynx não contata mais o relay. Remova a conexão, crie uma nova local e atualize o remetente (no GitHub, a URL e o segredo do webhook) antes de habilitar; gatilhos que apontavam para a conexão antiga ficam pausados até você escolher a nova fonte.

Envie um objeto JSON de até 256 KiB com `Content-Type: application/json`. Conexões genéricas novas usam **assinatura v2**:

- `X-Lynx-Timestamp`: segundos Unix em ASCII, com tolerância de cinco minutos para mais ou para menos.
- `X-Hub-Signature-256: sha256=<hex>`: HMAC-SHA256 dos bytes de `<timestamp>.<corpo JSON original>`, usando o segredo exibido como texto.
- `event_id` opcional no JSON assinado: string estável, de 1 a 128 caracteres, usando letras ASCII, números, ponto, sublinhado, hífen ou dois-pontos. Use um ID novo para cada evento lógico. Mantenha-o igual ao reenviar, mesmo que precise renovar o timestamp e a assinatura. Sem ID, a deduplicação vale para o mesmo timestamp e os mesmos bytes. Os recibos são limitados a 1.000 por origem e a um limite global no executor.

Conexões genéricas locais antigas preservam o formato original (HMAC apenas do corpo). Para migrar, prepare o emissor pra enviar o timestamp, então **gire o segredo**, atualize o emissor, teste e reabilite a conexão. Webhooks do GitHub usam a assinatura do próprio GitHub sobre o corpo bruto, sem esse header; um `ping` bem assinado é confirmado com `200` e não gera trabalho. O teste no app faz uma entrega local sintética; teste também com seu emissor antes de usar a regra em produção.

No receptor local, `202` confirma que o recibo e **todos** os trabalhos correspondentes foram salvos juntos, não que o bot terminou. Uma duplicata (mesmo `event_id`, mesmo timestamp e corpo; no GitHub, o mesmo corpo assinado num PR ou a mesma identidade repo+run+attempt num workflow) recebe `200` sem nova execução — o cabeçalho `X-GitHub-Delivery`, não assinado, não participa da dedup. Eventos ignorados do GitHub — outro repositório, ação não aceita, workflow não falhado ou `ping` — também recebem `200`, sem recibo. `204` é usado para o teste interno ou conexão pausada. Se faltar espaço na fila de qualquer regra correspondente, o executor não grava o recibo nem os trabalhos parciais e devolve `503`; o remetente pode tentar novamente com atraso. O corpo e os cabeçalhos não são gravados. Só os campos de contexto selecionados entram no trabalho. Se o executor estiver desligado, a entrega não chega: garanta seu próprio encaminhamento e o executor rodando.

## Campos de webhook personalizado

Com uma conexão **Webhook**, abra **Webhook payload**. Em **Example**, cole um JSON de exemplo para selecionar os campos pelo nome. **Continue without example** permite digitar caminhos JSON Pointer, como `/deploy/status`, em vez de escolher da lista. O exemplo não é salvo nem enviado.

Em **Filters**, todas as condições precisam combinar: Equals e Does not equal comparam valores tipados sem converter texto em número ou booleano; campo ausente não combina com nenhum deles. Exists inclui campos presentes mesmo se forem `null`, objetos ou arrays. Em **Context**, selecione apenas os campos escalares que o bot deve receber. Usar um campo no filtro não o inclui no contexto. Ao trocar o exemplo, os campos que já foram selecionados ficam visíveis, mesmo quando o novo JSON não os contém.

Em **Preview**, veja separadamente se o gatilho rodaria e o que o bot receberia. No modo manual, você pode colar um exemplo aqui só para testar, sem mudar o modo de edição. O bot recebe os escalares como dados do evento, separados da instrução do dono; eles não concedem acesso a ferramentas nem a projetos. O executor avalia os campos localmente, na recepção, sem guardar o corpo cru. Editar ou pausar um gatilho com campos para imediatamente, na mesma transação local; nada é enviado para fora e nada fica pendente de limpeza remota.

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
