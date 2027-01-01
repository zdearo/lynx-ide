---
title: Hosts SSH
description: "Desenvolva em outra máquina Linux por SSH: adicione a máquina, copie contas, abra projetos, use terminais que sobrevivem à queda da conexão e faça preview de portas."
order: 1
icon: server
---

# Hosts SSH

Com um host SSH, o código, o Git e os agentes rodam na outra máquina, e o Lynx funciona como interface local. Terminais, arquivos, mudanças, commits e pull requests de um projeto remoto se comportam como os de um projeto local.

## Requisitos

- Host Linux x86-64 ou ARM64.
- Um alias no seu `~/.ssh/config` que já conecta **sem senha** (chave SSH). O Lynx usa o seu OpenSSH, sem pedir senhas, em modo não interativo e com verificação de chave do host.
- Git 2.25 ou mais novo no host (obrigatório). O GitHub CLI (`gh`) é opcional.
- Git, `gh` e as CLIs dos agentes usam o login do **host**, não o do seu computador.

## Adicionar uma máquina

Abra a view **Remote** na barra primária e use **Add machine**. Tudo é feito numa tela só:

1. **Host:** a tela lista as máquinas do seu `~/.ssh/config`, com usuário, endereço e porta (entradas de hospedagem de código, com usuário `git`, só aparecem se você buscar). Marque uma e use **Continue** para conferi-la, ou marque várias e use **Add N machines** para cadastrá-las de uma vez; as já cadastradas aparecem como **Added**. No mesmo campo dá para filtrar ou digitar `usuario@endereco`: o Lynx mostra o bloco que vai acrescentar ao config e só grava quando você clica em **Add and check**.
2. **Preparo:** cada linha aparece como **Ready** ou com o botão que resolve.
   - Primeiro acesso: o Lynx mostra a impressão digital do host; confira e use **Trust this host**. Se a chave de um host conhecido mudou, o Lynx não conecta.
   - Sem chave: **Copy my key** abre um terminal onde a senha é digitada uma vez e não é guardada. Se você não tiver chave, o Lynx cria `~/.ssh/id_ed25519` sem senha.
   - Git ou `gh` faltando: **Install** usa o gerenciador de pacotes do host (APT, DNF, YUM, Pacman, Zypper ou APK). Com sudo, a senha é digitada num terminal temporário e não é salva. No Arch o Lynx nunca faz atualização parcial ou completa do sistema.
   - Claude Code, Codex e OpenCode: **Install** roda o instalador oficial de cada um e **Sign in** abre o login num terminal visível.
3. **Contas (opcional):** no mesmo passo, abra **Use my accounts on this machine** e ligue o que copiar deste computador. Nada vem ligado. **Continue** só libera com SSH e Git prontos. Claude Code usa um token de `claude setup-token` que você cola; Codex e OpenCode copiam o arquivo de login; o GitHub CLI usa o token do `gh` local. Só vai por SSH, em arquivos `0600`, nunca em log, e é apagado ao remover a máquina (o login que o host já tinha é restaurado). Quem tem root no host pode usar essas contas. Chaves privadas SSH nunca são copiadas.
4. **Projeto:** em **Folder**, escolha um repositório do host (marcado com o ícone de branch; as outras pastas abrem ao clicar) e use **Add project**. Em **Clone repository**, informe a URL e use **Clone**; com um projeto local aberto, ela vem preenchida. Mudanças locais nunca são enviadas. **Skip project** só cadastra a máquina.

## A tela da máquina

A lista da view Remote mostra o estado de cada máquina e quantas conversas rodam ou esperam você. Ao selecionar uma, a aba **Machine** tem:

- **Running now:** conversas, workers, terminais (com memória e CPU) e portas abertas, com abrir e parar.
- **Health:** agentes instalados e logados, Git, `gh`, disco e memória.

No menu `⋯`: **Reconnect**, **Copy accounts**, **Update server** (mostra quantos terminais e conversas serão interrompidos antes de confirmar), **Copy diagnostics** (versão, host, estado e erro, sem segredos), ícone, **Edit server directory** e **Remove machine**.

## O servidor do Lynx no host

Na primeira conexão o Lynx instala o `lynx-server` no host, conferindo o SHA-256 e rodando `lynx-server --version`. Ele tenta, em ordem, `~/.lynx-server/<versão>/`, `$XDG_RUNTIME_DIR/lynx-server/<versão>/` e o caminho absoluto que você definir em **Server directory** (opcional; útil quando a home e o diretório de runtime não permitem executar). Use **Reconnect** para testar.

A fase da conexão aparece como **Connecting**, **Connected**, **Reconnecting**, **Offline** ou **Unsupported**.

## Abrir projetos do host

No painel Home, em **Add project** → **From a remote host**, escolha:

- **Existing checkout**: registra um checkout Git que já existe na outra máquina (informe o **Remote path**, como `/home/me/projects/web`).
- **Clone**: baixa um repositório pela **Git URL**, usando o acesso do próprio host.

Escolha o **SSH host** e confirme. Na Home, a linha do projeto traz um selo com a máquina e o estado dela: conectada, **Offline** ou **Reconnecting** (só depois de 2 segundos sem conexão). Criar um worktree prepara o repositório no host em segundo plano, a partir de uma base Git já publicada: o Lynx nunca envia mudanças locais.

Daí em diante Files, Changes, commits, pull requests, **Fix with AI** e a limpeza de worktree depois do merge funcionam como no local, mas executados no host. Duas diferenças: **Open containing folder** fica desabilitado no explorador remoto (a pasta não está neste computador) e a mensagem de commit e o texto do PR são gerados pela CLI de agente **do host**.

## Terminal no host

Na view Remote, escolha o host e abra a aba **Terminal**, depois **Connect**. É um shell de login comum no `$HOME` do host. Os terminais dos projetos remotos ficam nos próprios worktrees, como os locais.

Um bot deste computador também pode deixar um comando rodando no worktree de um projeto remoto já liberado a ele.

Os terminais remotos rodam num processo do host (`pty-daemon`), então:

- A sessão **sobrevive** a uma queda do SSH e ao fechamento do app.
- Ao reconectar, o terminal reanexa sozinho; se perdeu a conexão, use **Reconnect** na própria aba. Nada do que rodava é reiniciado.
- Fechar a aba encerra a sessão no host.
- Com dois computadores na mesma sessão, o terminal usa o tamanho de quem está digitando.
- Ao abrir o app, o Lynx só reconecta aos hosts com sessões abertas e nunca lança nada sem pedido.

Na [Equipe](../agents/team.md), um worker remoto sem conexão aparece como **SSH disconnected**.

## Preview de portas

Para ver um servidor de desenvolvimento do host (por exemplo, Vite na porta 5173) no seu computador:

- Quando um processo do worktree abre uma porta, o chat dele mostra **Open preview**.
- Na aba **Previews** do host, informe **Remote port** (1 a 65535) e use **Forward port**. Inicie antes o servidor no host.
- Ou, num worktree remoto, abra `⋯` do projeto → **Worktrees** → o worktree → **Preview…**: o Lynx lista as portas abertas pelos processos desse worktree, e **Open** abre a página num [browser que roda no host](../workspace/browser.md), sem túnel.

No encaminhamento, a porta chega só a este computador (loopback). Para cada preview há **Open in Lynx** (abre um browser do worktree com a página veja a aba **Browser** da área de trabalho e [Browser](../workspace/browser.md)), **Open in browser**, **Close tunnel**, **Retry tunnel** e **Reconnect**. Se o SSH cair, o preview fica **Disconnected**, reconecta sozinho e o endereço aberto não muda. Se aparecer "The preview page didn't load", confira se o servidor está rodando na porta remota.

## Sem conexão

Se a máquina cai, o chat avisa depois de dois segundos e oferece **Reconnect** e **Copy diagnostics**; o agente continua trabalhando no host. O que você enviar fica como **Pending**, pode ser editado ou apagado, e é entregue uma única vez quando a máquina voltar (mesmo que o app tenha sido fechado; imagens grandes podem se perder ao fechar).

Com dois computadores na mesma conversa, vale a primeira resposta a uma permissão ou pergunta; uma posterior não muda nada.

## Remover uma máquina

**Remove machine** lista o que está rodando e oferece **Stop and remove** ou **Remove, leave running**. O Lynx esquece a máquina e os projetos dela e apaga as contas que copiou; arquivos do host nunca são apagados. Se o host não responder, **Remove anyway** esquece a máquina mesmo assim (as cópias ficam lá).

## Problemas comuns

- **Could not check this host**: teste `ssh <alias>` num terminal comum; precisa entrar sem senha.
- **Unsupported**: o host não é Linux x86-64 ou ARM64.
- **Could not run** numa ferramenta: ela existe, mas falha ao rodar. Verifique no host.

## Veja também

- [Agentes](../agents/overview.md)
- [Configurações](../settings/overview.md)
