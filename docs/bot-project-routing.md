# Projetos e worktrees dos bots

Em **Bots → Configuration → Default project**, escolha um projeto ou **No default project**. O padrão é contexto para pedidos sem projeto explícito; não dá acesso, não muda a pasta do bot e não cria worktrees. As permissões continuam em **Project access**.

No mesmo chat, é possível pedir trabalhos em mais de um projeto. O bot consulta os projetos com `bot_list_workspaces` e, com `projectId`, encontra os IDs exatos de worktrees e hosts daquele projeto autorizado. A tarefa indica esse destino em `lynx_member_add`. O Lynx confere o registro e a autorização antes de montar o Team e não troca de checkout nem de máquina se o destino estiver indisponível.

Trabalho novo e separado pode usar uma worktree nova. Para continuar trabalho, o bot usa o membro já existente; se a sessão fechou, pode usar `previous` para voltar ao checkout anterior sem abrir outro. Em **Activity**, o item mostra projeto, checkout e host, e **Open in Team** abre a equipe que originou aquela tarefa.
