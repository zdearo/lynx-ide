# GitHub App oficial do Lynx

Um único GitHub App cobre a leitura e a publicação de revisões **COMMENT**. O Lynx desktop não contém a chave do App, o Client Secret, tokens de instalação ou tokens OAuth do GitHub. O serviço separado **lynx-github-broker** guarda essas credenciais e aplica a política. Ele não recebe webhooks, inicia bots ou executa código.

## Registrar no GitHub

Crie um [GitHub App](https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/registering-a-github-app) com o nome público que deve assinar os comentários, por exemplo **Lynx IDE**, se disponível. O GitHub exibe a identidade do app como **<slug>[bot]**, não o nome do bot no Lynx.

- **Homepage URL:** página pública oficial do Lynx.
- **Callback URL:** **https://<origem-do-broker>/v1/oauth/callback**. Registre exatamente a mesma origem configurada no serviço. Não marque **Request user authorization (OAuth) during installation**: a autorização começa no Lynx. Mantenha **Expire user authorization tokens** ligado e **Device Flow** desligado.
- **Repository permissions:** Metadata (Read-only, automático), Actions (Read-only), Checks (Read-only), **Pull requests (Read and write)**. Não precisa de Contents, Issues, Administration ou permissões da organização. O clone de repositórios privados em worktrees usa a autenticação Git do executor, não esta conexão.
- **Webhook:** deixe **Active** desligado para o broker. Para iniciar bots por eventos, o [webhook de eventos por repositório](../../docs/bot-triggers.md) continua separado da autenticação da conta; não precisa de um segundo GitHub App.
- **Where can this GitHub App be installed?** escolha **Any account** para oferecer o app a outras contas/organizações, ou **Only on this account** para uso privado inicial. Em cada instalação, prefira **Only select repositories**. A conta usada no Lynx precisa ter acesso ao repositório na instalação e permissão de escrita no GitHub para publicar como o app.

Anote o **App ID** numérico e o **Client ID** público. Gere um **Client Secret** e uma **Private key** no GitHub e armazene ambos somente no host confiável, em arquivos distintos e privados. Nunca cole os segredos no desktop, em chats, em workflows de build ou no repositório.

## Hospedar na Cloudflare

A implementação em [`worker/`](worker/) usa Cloudflare Workers e um Durable Object com SQLite. O `cf deploy` provisiona o Worker e seu armazenamento a partir de [`cloudflare.config.ts`](worker/cloudflare.config.ts). O domínio configurado é **github-broker.zdearo.dev**. Para outra conta, altere o hostname na configuração e use a mesma origem HTTPS no GitHub e no instalador.

Cadastre **`https://github-broker.zdearo.dev/v1/oauth/callback`** no GitHub App. Guarde os valores abaixo em um arquivo JSON privado com modo `0600`, fora do checkout. A chave deve ser um PEM PKCS#8 (`BEGIN PRIVATE KEY`). Para converter o PEM emitido pelo GitHub, use `openssl pkcs8 -topk8 -nocrypt -in github-app.pem` e grave a saída em um arquivo privado.

| Binding                | Valor                                     |
| ---------------------- | ----------------------------------------- |
| `GITHUB_APP_ID`        | App ID numérico, como string              |
| `GITHUB_CLIENT_ID`     | Client ID do GitHub App                   |
| `GITHUB_CLIENT_SECRET` | Client Secret do GitHub App               |
| `GITHUB_PRIVATE_KEY`   | PEM PKCS#8 completo, com quebras de linha |

```sh
cd services/github-broker/worker
bun install --frozen-lockfile
bun run typecheck
bun run test
cf deploy --dry-run
cf deploy --secrets-file /caminho/privado/github-broker-secrets.json
```

Para checar o início do OAuth, envie `POST /v1/login` com corpo `{}` e verifique o status HTTP. `200` indica que o Worker criou uma tentativa e devolveu o endereço de autorização. `503` é a resposta esperada enquanto houver bindings de configuração ausentes. Antes de distribuir o desktop com a URL, valide o OAuth e um comentário de revisão em um repositório de teste.

### Deploy pelo GitHub Actions

O workflow [GitHub broker](../../.github/workflows/github-broker.yml) valida PRs que alteram o Worker e publica depois de mudanças na `main`. Ele não publica uma nova versão do desktop. Para rodar o primeiro deploy após configurar o acesso, use **Actions → GitHub broker → Run workflow**, sempre a partir de `main`.

Configure o ambiente `github-broker-production` no GitHub, restrito à branch `main`. Use a variável pública `CLOUDFLARE_ACCOUNT_ID` e o secret `CLOUDFLARE_GITHUB_BROKER_TOKEN`, com um token Cloudflare **Individual Workers → Editor** restrito ao Worker existente `lynx-github-broker`. Não use a chave global da Cloudflare nem os segredos do GitHub App no Actions. A publicação preserva os bindings existentes, confirma que os quatro segredos foram herdados antes de promover a versão e não reaplica o domínio.

As contas OAuth, concessões e reservas de publicação ficam no SQLite do Durable Object. Perfis ligados a outro broker precisam conectar a conta e conceder o repositório novamente. Para desenvolvimento local, use `bun run test`, que cobre o protocolo com Miniflare e um GitHub simulado.

## Rodar o serviço em Linux

Compile no Linux com a mesma toolchain Rust do Lynx:

    cargo build --locked --release --manifest-path src-tauri/Cargo.toml -p lynx-github-broker

Configure as variáveis no serviço dedicado, sem privilégios administrativos:

| Configuração                   | Valor                                                                    |
| ------------------------------ | ------------------------------------------------------------------------ |
| LYNX_GITHUB_PUBLIC_ORIGIN      | Origem HTTPS pública sem caminho, como https://github-broker.example.com |
| LYNX_GITHUB_LISTEN             | Interface loopback e porta. Padrão 127.0.0.1:8971                        |
| LYNX_GITHUB_APP_ID             | App ID numérico                                                          |
| LYNX_GITHUB_CLIENT_ID          | Client ID do mesmo GitHub App                                            |
| LYNX_GITHUB_CLIENT_SECRET_FILE | Caminho absoluto para o Client Secret, modo 0600                         |
| LYNX_GITHUB_KEY_FILE           | Caminho absoluto para o PEM RSA, modo 0600                               |
| LYNX_GITHUB_STATE_DIR          | Diretório dedicado absoluto, modo 0700, ex. /var/lib/lynx-github-broker  |

Execute o binário sob systemd ou supervisor equivalente. Ele escuta HTTP **somente no loopback**. Configure um proxy reverso HTTPS que encaminhe **/v1/**, com corpo máximo de 100 KB, limitação de taxa, timeouts e sem cache. Não registre corpos, a query do callback OAuth nem o header Authorization. Exemplo, sem segredos no arquivo de serviço:

    [Service]
    User=lynx-github
    Group=lynx-github
    Environment=LYNX_GITHUB_PUBLIC_ORIGIN=https://github-broker.example.com
    Environment=LYNX_GITHUB_APP_ID=123456
    Environment=LYNX_GITHUB_CLIENT_ID=Iv1.substitua-pelo-id
    Environment=LYNX_GITHUB_CLIENT_SECRET_FILE=/etc/lynx-github/client-secret
    Environment=LYNX_GITHUB_KEY_FILE=/etc/lynx-github/github-app.pem
    Environment=LYNX_GITHUB_STATE_DIR=/var/lib/lynx-github-broker
    ExecStart=/usr/local/bin/lynx-github-broker
    Restart=on-failure
    NoNewPrivileges=true
    PrivateTmp=true

Use uma instância inicialmente. O SQLite privado guarda as credenciais OAuth do GitHub e hashes dos tokens de sessão do Lynx. Proteja o volume e qualquer backup com as mesmas restrições dos segredos. A conexão expira em até 90 dias; se a conta, instalação ou repo perder acesso antes, as operações correspondentes são recusadas. Para revogar o OAuth por completo, retire a autorização nas configurações da conta ou da instalação.

### Distribuição do Lynx

Configure a variável pública **LYNX_OFFICIAL_GITHUB_BROKER_URL** no ambiente de compilação (ou em **Settings → Secrets and variables → Actions → Variables** para o build de release). Só vai no instalador a origem HTTPS. Em desenvolvimento ou instalações próprias, a variável também pode ser definida no ambiente de inicialização do Lynx. Se a URL não estiver definida, a opção oficial não aparece e o login legado de leitura continua disponível. O serviço não é provisionado pelo build do desktop.

## Conectar e usar

1. Instale o app somente nos repositórios que você quer usar. Em **Bots → Connections → Add connection → GitHub**, escolha **Connect account**. Autorize a conta no navegador e cole no Lynx o código exibido na página do broker.
2. Escolha um repositório e selecione **Grant to this bot**. Essa concessão já inclui comentário de revisão quando sua conta pode escrever no GitHub. A conexão não habilita triggers nem publica nada por si só.
3. No chat direto, peça a revisão de um PR desse repositório e diga se quiser publicar. O cartão mostra o PR, o commit e o texto exato. **Post review** envia aquela revisão, não amplia o acesso do bot.
4. Em um trigger de **GitHub events** do mesmo repositório, diga nas instruções quando publicar e habilite o trigger. Não há um segundo interruptor de escrita para o app oficial. Pausar o trigger impede novos envios automáticos. Esse fluxo usa o executor desktop atual; o modo headless existente não publica no GitHub.

O broker usa a interseção conta/instalação/repositório e revalida a permissão da conta. Ao publicar, emite um token limitado ao repositório e a **Pull requests: write** que nunca volta ao desktop. Revalida o PR aberto, o commit base/head e as linhas dos comentários. Não expõe ações de aprovar, pedir mudanças, merge ou push. Um envio é reservado por instalação/repositório/PR/head durante 90 dias, mesmo se o bot reconectar. Se a resposta for incerta, confira o PR: a reserva é mantida para evitar duplicatas.

### Migração e revogação

Perfis existentes não mudam sozinhos. Para migrar, remova a conta antiga, conecte o app oficial e conceda o repositório aos bots novamente. **Use your own read-only GitHub App** continua disponível com Device Flow (permissões somente leitura e Client ID público). Não use o ID do app oficial com escrita nesse modo. Webhooks e triggers existentes não são apagados nem habilitados automaticamente. Revogar um bot remove sua concessão local e pede a revogação no broker; desconectar tenta invalidar a sessão e todas as concessões no broker. Sem confirmação do serviço, o perfil local perde acesso e o usuário pode revogar no GitHub.

### Testes locais

    cargo test --locked --manifest-path src-tauri/Cargo.toml -p lynx-github -p lynx-github-broker

Os testes usam credenciais e GitHub sintéticos em loopback. Não cadastram um app nem publicam em um repositório real.

Referências: [OAuth de GitHub Apps](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app), [instalações acessíveis à conta](https://docs.github.com/en/rest/apps/installations), [tokens limitados de instalação](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-an-installation-access-token-for-a-github-app), [revisões de PR](https://docs.github.com/en/rest/pulls/reviews#create-a-review-for-a-pull-request).
