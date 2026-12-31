# ADR 0009 — Árvore com aparições múltiplas, mudanças incrementais e cache global

**Data:** 2026-11-07 · **Status:** aceita

## Contexto
Na M3 entraram `Shared with me/`, `Shared drives/`, atalhos do Drive, o poller de mudanças, pastas offline e o limite de cache. Alguns pontos do desenho original não se sustentaram:
- Com `drive_id UNIQUE`, um mesmo item não pode aparecer em dois lugares. Isso acontece: uma pasta compartilhada é vista em `Shared with me/` e, por um atalho, em `My Drive/`; os filhos aparecem nos dois caminhos.
- A listagem com prazo de 10 min bloqueava o acesso a pastas já vistas quando o prazo vencia, e sem rede travava por até minutos.
- Sem rede, cada leitura de arquivo não baixado empilhava retentativas (cliente HTTP × cache × readahead do kernel): 69 s até o `EIO`.

## Decisão
- **Aparições múltiplas.** `drive_id` é único por pasta (`UNIQUE(parent_inode, drive_id)`); cada aparição é um nó com inode próprio. Atalhos guardam o alvo em `target_id`: pastas são listadas pelo id do alvo e arquivos baixados por ele; o nome vem do atalho. Alvo inacessível vira arquivo vazio. A migração v1→v2 reconstrói a árvore, que só tinha cópia de metadata, e mantém o cache de conteúdo.
- **Mudanças incrementais.** Cada item de `changes.list` é aplicado na store: a aparição numa pasta que deixou de ser pai é movida (mantendo o inode) ou removida; pastas listadas que passaram a contê-lo ganham o nó; atalhos para ele acompanham tamanho e md5. Os nomes da pasta afetada são recalculados (duplicados por `createdTime`). O kernel é avisado (`inval_entry`/`inval_inode`) e o conteúdo velho sai do cache, exceto se o arquivo estiver aberto. O cursor só é salvo depois da última página; reaplicar uma mudança não causa efeito nenhum.
- **Listagem.** Só uma pasta nunca listada espera a rede. Uma listagem antiga é servida na hora e refeita em segundo plano.
- **Cache.** Um limite único (`cache_limit_gib`) para todas as contas. Antes de cada download, os arquivos menos usados são removidos até caber; arquivos abertos ou em download nunca saem. Arquivos offline não contam no limite e não são removidos.
- **Pastas offline.** A tabela `pins` é o pedido; a cada ciclo do poller o daemon percorre as pastas marcadas, lista o que faltar, baixa o que falta e marca no cache exatamente os arquivos sob pins. A CLI (`zync pin`/`unpin`) só grava a tabela, o que funciona com ou sem o daemon rodando e continua valendo quando o D-Bus chegar (M5). `zync cache clear` age direto no cache da conta, preservando os offline.
- **Google Docs.** Modo atalho: o `.gdoc` serve o JSON do cliente oficial, com tamanho exato no `stat`. Modo export: exporta no `open` para `export/<id>` (com o tag da versão) e abre com `direct_io`, porque antes do primeiro export o tamanho conhecido é 0.
- **Sem rede.** "Conexão recusada" e falha de DNS param em 3 tentativas. Depois de desistir por rede, o cliente passa 30 s tentando uma vez só por requisição. O cache só retoma downloads quando o corpo da resposta quebra no meio. O daemon monta sem esperar o id de My Drive, que fica salvo no banco.

## Consequências
- Inodes mudam quando um item é movido por listagem (e não por mudança), o que é aceitável: o kernel recebe nomes novos.
- Um atalho de pasta que aponta para um ancestral cria uma árvore sem fim para quem percorre (`find`); fica como ponto em aberto.
- O laço de pins percorre a árvore marcada a cada ciclo; árvores muito grandes vão pedir um índice na M7.
- Sem rede, a primeira leitura de um arquivo não baixado falha em ~1 s e as seguintes na hora; o que já está no cache continua normal.
