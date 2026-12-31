# ADR 0008 — Mount sem `auto_unmount` e respostas do FUSE vindas do tokio

**Data:** 2026-11-07 · **Status:** aceita (substitui o trecho sobre `block_on` da ADR 0001 e do `02-arquitetura.md`)

## Contexto
A arquitetura previa `AutoUnmount` sem `AllowOther`, e callbacks do `fuser` usando `Handle::block_on` quando precisam de rede. Na implementação da M2, com `fuser` 0.18:
- `auto_unmount` exige `SessionACL` diferente de `Owner`, isto é, `allow_other`, que a arquitetura descarta e que o `/etc/fuse.conf` do Fedora não libera por padrão.
- Um `block_on` na thread do FUSE prende essa thread durante o download, e uma leitura lenta atrasaria o Dolphin listando outra pasta.

## Decisão
- **Desmontagem:** sem `auto_unmount`. O `zyncd` desmonta ao receber `SIGTERM`/`SIGINT` (`fusermount3 -u -z`, lazy) e espera as threads do FUSE por até 2 s; se alguém ainda usa o mount (um shell parado dentro), o daemon sai assim mesmo e o kernel aborta a conexão. Antes de montar, um mount órfão de um processo morto (`ENOTCONN`) é desfeito, e o Zync se recusa a montar por cima de um mount ativo.
- **Concorrência:** 4 threads do `fuser` leem `/dev/fuse`. O que se resolve com a store e o cache em disco é respondido ali mesmo; o que precisa de rede (pasta nunca listada ou velha, chunk ausente) vira uma tarefa no runtime tokio, que responde quando termina. As respostas do `fuser` 0.18 são `Send`, então isso não exige `unsafe` nem `block_on`.

## Consequências
- Se o processo for morto com `SIGKILL`, o mount fica órfão até a próxima partida do daemon (ou `fusermount3 -u` manual). Na M5, a unit do systemd ganha `ExecStopPost=fusermount3 -u -z` para cada mount.
- Downloads longos não bloqueiam navegação, `stat` nem leituras já em cache.
- Limites de concorrência ficam no `Limiter` (8 downloads, ~10 req/s de metadata), não no número de threads do FUSE.
