# ADR 0010 — Escrita: staging local, fila persistente e lixeira do KDE

**Data:** 2026-11-08 · **Status:** aceita

## Contexto
Na M4 o mount passa a aceitar escrita. Três coisas precisavam de desenho:
- **O que acontece antes de o Drive saber.** O kernel espera resposta imediata; o upload leva segundos ou horas e pode cair no meio. Enquanto isso, o poller e as listagens continuam trazendo o estado do Drive, que não pode apagar o que foi feito aqui.
- **Como os editores salvam.** Kate (QSaveFile) e LibreOffice escrevem um arquivo temporário e fazem `rename` por cima do original. Traduzir isso ao pé da letra (apagar o original e subir um arquivo novo) perde o histórico de versões no Drive.
- **A lixeira do KDE.** Num filesystem fora do home, o Dolphin usa `$topdir/.Trash-$UID` (spec freedesktop). O `topdir` do Zync é a raiz sintética do mount, que não existe no Drive. Opções do `02-arquitetura.md`: (a) `.Trash-$UID` virtual e local; (b) recusar o `mkdir`. Na prática, a (b) faz o KIO usar a lixeira do home, o que copia (baixa) o arquivo inteiro para o disco local antes de apagá-lo.

## Decisão
- **Estado local por nó** (`nodes.local_state`):
  - `clean`: espelha o Drive.
  - `dirty`: tem operação na fila.
  - `pending_create`: criado aqui, ainda sem id no Drive.
  - `pending_delete`: apagado e escondido até o Drive confirmar.
  - `local`: só existe aqui, como a `.Trash-$UID` e o que ela guarda.
  - `trashed`: item do Drive na lixeira do desktop.

  Nós `dirty`, `pending_create` e `pending_delete` são do trabalho local: listagens e mudanças remotas não mexem neles nem criam outra aparição do mesmo item. Os nomes deles ficam reservados na renumeração. Uma pasta com arquivos ainda não enviados nunca é removida.
- **Staging.** O conteúdo novo ou editado fica em `~/.local/share/zync/<email>/staging/<inode>`, fora do `~/.cache`, que pode ser apagado. Abrir um arquivo do Drive para escrita baixa o que falta e copia do cache (no btrfs a cópia compartilha extents). Com `O_TRUNC` (`FUSE_ATOMIC_O_TRUNC`) nada é baixado. Abrir para escrita e fechar sem escrever não sobe nada. Depois do upload, o staging vira o arquivo do cache, e ler de novo não baixa.
- **Fila** (`upload_queue`, schema v3). Cada mudança local grava o nó e as operações na mesma transação. As operações são `upload`, `mkdir`, `patch` (nome, pasta, `modifiedTime`, restaurar), `trash` e `delete`. Um worker por conta roda uma de cada vez:
  - operações de um nó saem na ordem em que entraram;
  - um arquivo espera a pasta dele chegar ao Drive;
  - o upload espera o último escritor fechar o arquivo, e mais 2 s.

  Falhas ficam na operação, com backoff de 30 s dobrando até 2 min, para voltar logo quando a rede volta. Erros que retentar não resolve (permissão, cota) esperam 10 min. Quando a requisição volta, o worker confere o que mudou enquanto ela estava fora (mais escrita, rename, delete) e nada se perde.
- **Upload retomável.** Tudo sobe por sessão resumable em pedaços de 8 MiB, com a `session_uri` guardada na operação. Ao reiniciar, o worker pergunta ao Drive até onde chegou (`Content-Range: bytes */total`) e continua dali. Se o staging mudou desde então, abre uma sessão nova.
- **Conflito.** Antes de subir uma versão nova, o md5 atual do Drive é comparado com o md5 de onde a edição local partiu (o do nó, congelado enquanto ele é `dirty`). Se forem diferentes:
  - o arquivo local sobe como `nome (conflicted copy AAAA-MM-DD).ext` na mesma pasta;
  - o nó volta à versão do Drive;
  - sai um `SyncEvent::Conflict`, que o D-Bus da M5 encaminha.

  O sufixo não é traduzido, como as pastas do mount.
- **Salvamento atômico.** Um arquivo novo, ainda não enviado, que é renomeado por cima de um arquivo do Drive assume o id dele: o upload vira uma versão nova do mesmo arquivo. Renomear por cima algo que já está no Drive manda o substituído para a lixeira.
- **Lixeira do KDE: opção (a).**
  - Na raiz do mount só se cria `.Trash-$UID`, sempre com modo 0700. Ela e o que está dentro dela nunca vão para o Drive.
  - Mover um item para `.Trash-$UID/files/` o manda para a lixeira do Drive. Tirar de lá o restaura (e move, se o destino for outro).
  - Apagar dentro dela só esquece localmente: o item continua na lixeira do Drive, que se esvazia sozinha em 30 dias.
  - `rm` fora dela vai para a lixeira do Drive, ou apaga de vez com `delete_mode = "permanent"`.
  - Verificado com o KIO real (`kioclient move … trash:/`, teste `dolphin_trash_through_kio`).
- **Limites.**
  - Mover entre drives (My Drive e shared drives) devolve `EXDEV`, e `mv`/Dolphin copiam e apagam.
  - `Shared with me/` e a raiz de `Shared drives/` são somente leitura, e os `.gdoc` também.
  - As permissões seguem `capabilities` (`canEdit` para arquivos, `canAddChildren` para pastas).
  - Com a cota cheia, `create`, `open` para escrita e `write` dão `EDQUOT`.

## Consequências
- O worker é sequencial: um upload grande segura os seguintes. Paralelizar respeitando as dependências fica para a M7.
- Desligar o daemon interrompe o upload em andamento, que retoma de onde parou ao subir. Esperar até 30 s pelo upload ao sair fica com o ciclo de vida do systemd (M5).
- `files.create` de pasta não é idempotente. Se a resposta se perde, a nova tentativa procura uma pasta com o mesmo nome desconhecida localmente antes de criar outra.
- Rascunhos de editores ficam só locais, mesmo em pastas do Drive (aceito pelo usuário em 2026-11-08). A lista é fixa em `store::names::is_local_only`:
  - `*.kate-swp` (Kate);
  - `.~lock.*#` (LibreOffice);
  - `~$*` (Office);
  - `.*.swp`, `.*.swo`, `.*.swn`, `.*.swx` (vim);
  - `.goutputstream-*` (temporário do salvamento atômico do GTK).

  Um rascunho renomeado para um nome comum passa a subir, e por cima de um arquivo do Drive vira versão nova dele. Arquivos com esses nomes que já existem no Drive continuam aparecendo.
- Um item restaurado ou apagado de vez pelo site sai da lixeira do desktop. O `.trashinfo` dele fica até o KIO limpar.
