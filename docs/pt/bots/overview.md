---
title: Conversar com um bot
description: Um assistente com identidade e memória próprias, que conversa com você e delega código a agentes.
order: 0
icon: bot
---

# Conversar com um bot

Um bot é um assistente que você mantém ao longo do tempo: tem nome, instruções, memória, skills, servidores MCP, conexões e gatilhos, e não pertence a um worktree. Para mudar código, ele delega a agentes (workers).

## Respostas visuais

Quando isso deixa a resposta melhor, o bot responde com um card na conversa, sobre qualquer assunto. Ele usa peças prontas do Lynx ou desenha o próprio card em HTML, que o Lynx mostra isolado: com imagens e links, e pode ser interativo, mas sem acesso ao app nem à rede além das imagens. Se um card travar o app, ele não roda sozinho na próxima abertura.

## O bot do Lynx

O primeiro bot da lista já vem com o app. Ele ajuda com o que você precisar e monta o Lynx para você: cria bots com instruções, skills e avatar, abre canais e explica onde fica cada coisa.

Criar ele faz direto. Para mudar ou apagar um bot que já existe, ou mudar um ajuste, ele mostra um cartão e espera sua aprovação. Permissões, contas e chaves ele não altera.

Você só escolhe o modelo dele (um modelo Claude). Para desligar, use **Turn off** no menu da linha ou Settings > Bots, onde ele também volta a ser ligado. Ele não tem gatilhos nem vai para um host SSH.

## Criar

Os bots e canais ficam na view **Bots**, na barra lateral, com busca, a última mensagem e o estado de cada um. O número no botão conta o que espera por você em bots e canais. Sem bot ou canal escolhido, o centro lista o que espera por você e o que os bots estão fazendo; clique para abrir a conversa.

Para ter um bot ou canal à mão na **Home**, use o **⋯** ou o clique direito na view Bots e escolha **Pin to Home**. Os fixados (até 6) aparecem como quadrados acima dos projetos, com o estado (trabalhando ou esperando você), e abrem a conversa sem sair da Home. O quadrado **+** fixa outro; o clique direito no quadrado desafixa. Sem nada fixado, a Home não mostra essa parte.

Use o **+** de **Bots**, escolha nome, aparência, motor (Claude Code, ChatGPT / Codex ou OpenCode, o que estiver instalado e logado neste computador), modelo e instruções.

## Aparência e estados

Cada bot tem uma forma, um humor, uma cor e olhos escuros ou claros. Escolha no passo **Appearance** da criação ou depois, em **Appearance** nas configurações do bot. A prévia grande acompanha o ponteiro, mostra qualquer estado (parado, pensando, trabalhando, esperando, precisa de você, pronto, falhou, dormindo) e como o bot fica na lista e fixado. Sem escolha, o Lynx deriva a forma do próprio bot e mantém a cor dele.

- **Shapes:** as clássicas (círculo, seixo, cápsula...), as do Lynx (lince, terminal, commit, inseto...) e as suas.
- **Moods:** neutro, feliz, sonolento, surpreso, desconfiado, curioso, orgulhoso, emburrado e os seus. O humor vale por baixo dos estados.
- **Colors:** as 12 cores e as que você salvar. Uma cor sem contraste com o fundo ganha um contorno.

O avatar mostra a situação na hora:

| Situação                  | Avatar                                    |
| ------------------------- | ----------------------------------------- |
| Precisa de você           | Olha de frente, se estica, pula e balança |
| Usando uma ferramenta     | Debruçado no trabalho                     |
| Pensando                  | Cabeça inclinada, olhos para cima         |
| Esperando um worker       | Inclinado, olhos apertados                |
| Falhou                    | Tombado, olhos meio fechados              |
| Resposta que você não viu | Comemora uma vez e fica de olhos felizes  |
| Pronto                    | Parado                                    |
| Quieto há 12 horas        | Olhos fechados                            |

Ele pisca ao receber uma mensagem e ao terminar. Só se mexe o avatar visível e com algo acontecendo; com a redução de movimento do sistema ligada, fica parado.

### Formas, humores e cores próprios

**Settings > Bot avatars** é o estúdio. **Create a custom shape**, na aparência do bot, abre essa página.

- **Forma:** descreva ("um foguete") e um agente instalado (Claude Code, Codex ou OpenCode) desenha, no plano dele; ou use **Duplicate** em qualquer forma. No editor, arraste os olhos (ou use as setas), ajuste posição, espaçamento e tamanho, mude a largura e a altura do corpo e espelhe. O que sairia dos limites não é aplicado.
- **Humor:** **New mood**, **Duplicate** ou uma descrição. Parta de um modelo e ajuste cada olho, o formato dos olhos, o olhar, a inclinação, o giro, a altura e o achatamento.
- **Cor:** **New color**, pelo seletor ou pelo código `#rrggbb`, salva com um nome.

**Save** grava e **Discard** descarta. As criações são deste computador e qualquer bot pode usá-las. O bot leva junto a definição do que usa, então ela vale em um bot de host e depois de movê-lo. Apagar uma criação devolve ao padrão os bots deste computador que a usavam.

Um agente de IA externo pode editar essas três bibliotecas por qualquer terminal, mesmo com o Lynx fechado:

```sh
lynx-ide config list
lynx-ide config avatar-shapes save forma.json   # ou - para ler da entrada padrão; --replace grava por cima do mesmo id
lynx-ide config avatar-moods list
lynx-ide config avatar-colors delete lime
```

`config list` descreve o formato de cada área e traz um exemplo. Cada item é um arquivo em `avatar-shapes/`, `avatar-moods/` ou `avatar-colors/` da pasta do Lynx (`~/.lynx`, ou `LYNX_HOME`); um arquivo inválido é ignorado.

O motor dos avatares e o prompt de desenho vêm do [Open Bot Avatar](https://github.com/DominikScholz/open-bot-avatar) (MIT).

## Conversar

Clicar no bot abre a **conversa principal** dele, no ponto em que parou. À direita, a área de trabalho tem **Work**, **Files**, **Connections** e **Browser**; instruções, memória e acessos ficam nas configurações do bot (a engrenagem no topo).

Com Claude, a conversa usa a mesma tela do [chat](../agents/chat.md): o que o bot faz aparece em frases, os workers em cartões e os pedidos de permissão na própria conversa. Enquanto ele responde, o que você enviar fica na fila.

- O estado aparece na lista da view Bots e nos fixados: trabalhando, esperando você, esperando um worker, pronto ou falhou. Conta também uma thread que você ainda não abriu.
- Outras conversas são opcionais e ficam dentro do bot, no botão **Conversations** do topo. A que já era a mais recente vira a principal. Uma conversa que espera você marca o bot e entra no **Inbox**.
- O bot delega sem perguntar qual agente ou modelo usar (vale o último usado no projeto, ou o que você pedir) e confere o relatório, pedindo correção no máximo duas vezes. O worker aparece no bloco da conversa e na sidebar do projeto, com o nome do bot; dá para abrir, falar com ele e parar. Ao terminar, sai da sidebar e abre pelo cartão.
- **Try again** repete a última mensagem quando ela ficou sem resposta; **Stop and send** interrompe e manda a nova.

Na primeira abertura, cada thread antiga é copiada para o novo histórico, e os arquivos originais ficam como estão. O que estava na fila continua nela e vai junto com o seu próximo envio; uma resposta que estava sendo escrita aparece como interrompida e não se repete sozinha.

Gatilhos de um bot com ChatGPT ou OpenCode só relatam o que chegou, sem ferramentas.

## Bot num host SSH

Com um [host SSH](../remote/ssh.md) cadastrado, o passo do nome tem **Where it lives**. Um bot criado no host fica nele: pasta, memória e conversa ficam lá, e ele responde com o motor escolhido (Claude Code, Codex ou OpenCode), instalado e logado no próprio host, na pasta dele. Um turno continua com o Lynx fechado ou sem conexão; ao voltar, a conversa segue de onde parou, sem repetir nada. Uma permissão ou pergunta espera você, sem expirar, e entra no **Inbox**. Os pedidos dele são respondidos também no detalhe do **Inbox**, e um arquivo de texto anexado é copiado para o host.

Se a máquina do bot não responde, o que você escreve fica na fila daquela conversa com **Waiting for its machine** e sai sozinho quando ela voltar, também depois de fechar o Lynx; o **×** desiste. A vez de um bot dessa máquina num canal daqui espera do mesmo jeito.

Um bot no host tem várias conversas (o botão **Conversations**, como no bot local), memória automática (segue a opção das configurações deste computador) e configurações editáveis: nome, descrição, instruções, modelo, equipe e memória. O motor e o modelo vêm do que o host tem instalado. A lista mostra a última mensagem de cada um.

Os bots criados por outro computador aparecem quando este se conecta ao mesmo host.

**Workers no host.** Peça uma mudança e o bot delega a um worker do Claude Code, Codex ou OpenCode na própria máquina, num worktree separado ou no checkout do projeto, e responde quando o relatório chega, mesmo com o Lynx fechado. Os projetos são os que você registrou naquele host (o app os informa a cada mensagem), e a opção **Settings, Orchestration** deste computador precisa estar ligada. Os workers aparecem na conversa como os de um bot deste computador, com os passos, o resultado e um botão para parar só aquele; uma pergunta ou permissão deles chega a você, no cartão e no Inbox. A aba **Work** do bot lista o que cada um faz e os relatórios. **Stop** interrompe os da conversa, e apagar a conversa ou o bot também. O worktree novo fica em `~/.lynx-server/bots/worktrees`.

**Skills e MCP no host.** As configurações do bot têm **Skills** e **MCP** como as de um bot local. A pasta de um skill é escolhida neste computador, revisada e copiada para o host. Os segredos de um servidor MCP vão só pelo SSH e ficam no host num arquivo que só a sua conta lê; o comando do servidor precisa existir no host, e o teste do servidor roda lá. Em **Permissions**, as regras de aprovação fazem o bot perguntar antes de chamar as ferramentas protegidas, e o pedido aparece no chat e no **Inbox**.

**Projetos no host.** Antes de delegar ou anexar arquivos de um projeto, o bot pede acesso a ele; o cartão aparece na conversa e, aprovado, o bot retoma sozinho. O acesso é retirado nas configurações do bot, em **Projects**. Com acesso, ele também anexa ao chat um PNG que já existe no projeto (até 4 MiB).

O bot Lynx deste computador vê os bots de todas as máquinas, cria bots e canais num host e propõe mudanças neles, com o cartão aqui.

**Configuração.** Como um bot local, ele lê as próprias configurações, ajusta as instruções e o perfil sem ampliar acessos e propõe skills, servidores MCP ou um bot novo no mesmo host. A proposta aparece num cartão na conversa e só vale depois da sua aprovação.

**Comandos em segundo plano.** O bot pode deixar um comando rodando no host, como um servidor de desenvolvimento, e pará-lo depois. O comando continua com o Lynx fechado e, quando termina, o bot recebe o fim da saída e responde na mesma conversa. Como no chat deste computador, não é preciso liberar padrões. Os comandos não recebem as chaves do bot.

**Browser.** As páginas de um bot do host rodam no host e aparecem no seu Lynx, que precisa estar conectado. O host precisa do motor do browser: instale-o pela aba Browser de um projeto daquele host.

**Files e Connections no host.** A aba **Files** mostra e edita instruções, memória e notas que estão no host. Em **Connections**, os webhooks são recebidos pelo host; as contas conectadas (GitHub, Linear, Sentry) são as deste computador, liberadas bot a bot como as de um bot local. O login não é copiado para o host: quando o bot consulta uma conta, o pedido vem até este computador, então o Lynx precisa estar aberto e conectado à máquina. Um review de PR proposto pelo bot aparece num cartão na conversa e só é publicado quando você clica, com a conta deste computador.

Por enquanto um bot no host não tem: aviso com o Lynx fechado. Gatilhos funcionam, inclusive mudar código (veja [Gatilhos](triggers.md)).

### Mover um bot

Nas configurações do bot, **Where it lives** move o bot de qualquer motor entre este computador e um host, ou entre hosts. O bot precisa estar parado e fora de canais com outros bots. Vão a pasta, a memória, as conversas, os servidores MCP (com os segredos, só pelo SSH) e as regras de aprovação deles, os canais em que ele está sozinho e os gatilhos. Os gatilhos chegam desligados e com endereço de webhook novo: aponte o remetente para ele antes de ligar; um gatilho de eventos do GitHub que vem para este computador precisa ser configurado de novo, e o Lynx avisa quais ficaram. A origem só é arquivada depois de o destino confirmar, e uma mudança interrompida pode ser repetida ou cancelada no computador que a começou. Não vão: chaves, acessos a projetos, comandos aprovados e conversas de gatilhos e de workers. O próximo turno começa com um resumo do que foi dito.

## Canais

Um canal é uma conversa entre você e alguns bots. Responde quem você citar com `@`; sem citação, o Lynx escolhe. Cada resposta aparece com o nome e o avatar do bot, e um bot pode passar a vez citando outro. **Stop** interrompe a fila inteira. O histórico antigo é copiado na primeira abertura, e os arquivos originais ficam como estão. Canais não aceitam imagens.

Um canal também pode juntar [bots de um host SSH](#bot-num-host-ssh). Se todos moram na mesma máquina, o canal e a conversa ficam nela e seguem com o Lynx fechado. Um canal que mistura máquinas, ou bots deste computador com bots de host, fica neste computador: os bots de host respondem de lá, e o canal só anda com o Lynx aberto e o host ao alcance. Com o **Jev** ligado, a chave dele vai ao host pelo SSH junto com a mensagem e fica num arquivo que só a sua conta lê; ao mandar a próxima mensagem com o Jev desligado, ela é apagada.

## Mensagens entre bots

Os bots deste computador podem chamar uns aos outros e conversar em privado, um par por vez, com qualquer motor. Quem enviou não espera: segue o que estava fazendo, e a resposta volta para a mesma conversa (ou canal) depois.

Na conversa de cada um aparece só um marcador, sem o texto: **X → Y** em quem enviou e **Y ← X** em quem recebeu. Clique nele para ler a conversa privada, ao vivo; a seta de voltar retorna. Você não escreve ali, mas responde aos pedidos de permissão e perguntas que surgirem nela, na própria tela ou no **Inbox**.

Depois de 10 mensagens entre os dois sem você, elas param e o par aparece no **Inbox**. Escreva para um dos dois para continuarem. Apagar um bot apaga as conversas privadas dele. Um bot não ganha acesso à memória, às conversas ou aos arquivos do outro. Bots de máquinas diferentes também conversam: o computador leva a mensagem de uma à outra, e a conversa fica nele. Com o Lynx fechado, o que um bot de host manda para outra máquina fica guardado no host e é entregue quando você abrir o Lynx. Se a máquina de quem recebe estiver fora do ar, a mensagem espera neste computador e é enviada quando ela voltar.

## Memória

O bot grava o que importa em `MEMORY.md` e em tópicos, na pasta dele, e usa isso em qualquer thread. A cada poucas respostas o Lynx também anota fatos novos (desligue em **Settings → Bots**).

## Não disponível nesta conversa

Editar e reenviar uma mensagem, ramificar a partir dela e buscar dentro da conversa.

## Veja também

- [Permissões](./permissions.md)
- [Projetos](./projects.md)

**Chaves.** Em **Keys**, nas configurações do bot, você dá a ele chaves de API (por exemplo `APIFY_TOKEN`). Elas ficam só na máquina do bot (este computador ou o host, para onde vão por SSH), o bot as recebe como variáveis de ambiente e a tela mostra só os nomes.
