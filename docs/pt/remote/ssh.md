---
title: Hosts SSH
description: "Desenvolva em outra máquina Linux por SSH: cadastre o host, prepare-o, abra projetos, use terminais que sobrevivem à queda da conexão e faça preview de portas."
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

## Cadastrar um host

1. Abra a view **Remote** na barra primária e use **Add host**.
2. **Passo 1 de 2:** preencha **Display name** (por exemplo `Gaming PC`) e **SSH alias** (por exemplo `gaming-pc`) e clique em **Continue**.
3. **Passo 2 de 2, Prepare host:** o Lynx confere o SSH e as ferramentas. Cada requisito aparece como Ready, Missing, Update needed ou Could not run.
4. Se faltar algo, use **Install required tools**. O Lynx instala só o que falta com o gerenciador do host (APT, DNF, YUM, Pacman, Zypper ou APK). Se precisar de sudo, use **Install with sudo**: a senha é digitada num terminal SSH temporário e o Lynx **não a salva**. Aguarde o prompt do host antes de digitar; a senha não aparece na tela.
5. Sem instalação automática, o Lynx mostra o comando para rodar como administrador (**Copy command**). Depois use **Check again** até aparecer **Host ready**.

No Arch Linux o Lynx nunca faz atualização parcial ou completa do sistema: se o Pacman não baixar os pacotes, atualize o Arch manualmente antes.

## O servidor do Lynx no host

Na primeira conexão o Lynx instala o `lynx-server` no host, conferindo o SHA-256 e rodando `lynx-server --version`. Ele tenta, em ordem, `~/.lynx-server/<versão>/`, `$XDG_RUNTIME_DIR/lynx-server/<versão>/` e o caminho absoluto que você definir em **Server directory** (opcional; útil quando a home e o diretório de runtime não permitem executar). Use **Check connection** para testar.

A fase da conexão aparece como **Connecting**, **Connected**, **Reconnecting**, **Offline** ou **Unsupported**.

## Abrir projetos do host

No painel Home, em **Add project** → **From a remote host**, escolha:

- **Existing checkout**: registra um checkout Git que já existe na outra máquina (informe o **Remote path**, como `/home/me/projects/web`).
- **Clone**: baixa um repositório pela **Git URL**, usando o acesso do próprio host.

Escolha o **SSH host** e confirme. O projeto aparece com a marca `SSH · <host>`. Criar um worktree prepara o repositório no host em segundo plano, a partir de uma base Git já publicada: o Lynx nunca envia mudanças locais.

Daí em diante Files, Changes, commits, pull requests, **Fix with AI** e a limpeza de worktree depois do merge funcionam como no local, mas executados no host. Duas diferenças: **Open containing folder** fica desabilitado no explorador remoto (a pasta não está neste computador) e a mensagem de commit e o texto do PR são gerados pela CLI de agente **do host**.

## Terminal no host

Na view Remote, escolha o host e abra a aba **Terminal**, depois **Connect**. É um shell de login comum no `$HOME` do host. Os terminais dos projetos remotos ficam nos próprios worktrees, como os locais.

Os terminais remotos rodam num processo do host (`pty-daemon`), então:

- A sessão **sobrevive** a uma queda do SSH e ao fechamento do app.
- Ao reconectar, o terminal reanexa sozinho; se perdeu a conexão, use **Reconnect** na própria aba. Nada do que rodava é reiniciado.
- Fechar a aba encerra a sessão no host.
- Ao abrir o app, o Lynx só reconecta aos hosts com sessões abertas e nunca lança nada sem pedido.

Na [Equipe](../agents/team.md), um worker remoto sem conexão aparece como **SSH disconnected**.

## Preview de portas

Para ver um servidor de desenvolvimento do host (por exemplo, Vite na porta 5173) no seu computador:

- Na aba **Previews** do host, informe **Remote port** (1 a 65535) e use **Forward port**. Inicie antes o servidor no host.
- Ou, num worktree remoto, abra `⋯` do projeto → **Worktrees** → o worktree → **Preview…**: o Lynx lista as portas abertas pelos processos desse worktree, e **Open** abre a página num [browser que roda no host](../workspace/browser.md), sem túnel.

No encaminhamento, a porta chega só a este computador (loopback). Para cada preview há **Open in Lynx** (abre um browser do worktree com a página veja a aba **Browser** da área de trabalho e [Browser](../workspace/browser.md)), **Open in browser**, **Close tunnel**, **Retry tunnel** e **Reconnect**. Se o SSH cair, o preview fica **Disconnected**, reconecta sozinho e o endereço aberto não muda. Se aparecer "The preview page didn't load", confira se o servidor está rodando na porta remota.

## Esquecer um host

**Forget host** desconecta o shell e os túneis e remove o cadastro; arquivos e sessões do host não são apagados. Se ainda há projetos do host em Projects, remova primeiro esses atalhos, e feche os terminais abertos antes de remover um atalho.

## Problemas comuns

- **Could not check this host**: teste `ssh <alias>` num terminal comum; precisa entrar sem senha.
- **Unsupported**: o host não é Linux x86-64 ou ARM64.
- **Could not run** numa ferramenta: ela existe, mas falha ao rodar. Verifique no host.

## Veja também

- [Agentes](../agents/overview.md)
- [Configurações](../settings/overview.md)
