# ADR 0014 — Downloads em paralelo por HTTP/1.1, readahead adaptativo e falha rápida sem rede

**Data:** 2026-11-08 · **Status:** aceita

## Contexto
A M7 pede, além do empacotamento:
- leitura sequencial perto da banda da rede;
- listagem rápida de pastas grandes;
- erros rápidos sem rede, sem travar o Dolphin.

Na M2, um fluxo de leitura chegava a ~6,6 MB/s numa rede de ~100 MB/s. As medições abaixo usaram a conta real, só leitura, com `crates/zync-core/examples/download_bench.rs`.

## Medições (2026-11-08)
- **O Drive demora ~0,8–1,1 s para começar cada resposta**, qualquer que seja o tamanho. Pedidos de 4 MiB em sequência (o padrão da M2) dão 3–4 MB/s.
- **Um pedido grande** dá 8–20 MB/s. **Quatro pedidos em paralelo** dão 16–28 MB/s por HTTP/2 (multiplexados numa conexão) e 21–54 MB/s por HTTP/1.1 (uma conexão cada). Oito em paralelo não ajudam. O teto observado, com qualquer estratégia, ficou em ~55 MB/s.
- **Pelo cache do Zync** (leituras sequenciais de 128 KiB, como o kernel faz pelo FUSE), passou de 5,6–6,5 MB/s para 35–48 MB/s com as mudanças abaixo.
- **Listagem:** o Google gasta ~1,9 ms por item no servidor.
  - Pedindo `parents`, a página vem com 460 itens, mesmo com `pageSize=1000`; sem `parents`, com 1.000, mas o tempo por item é o mesmo.
  - Uma pasta de 5.000 itens leva ~9–10 s em páginas sequenciais.
  - O custo local do Zync para 5.000 itens é de 62 ms (`a_folder_of_5000_items_is_listed_in_pages_quickly`).

## Decisão
- **Conteúdo por HTTP/1.1.** Os downloads (`Kind::Media`: `alt=media` e exports) usam um cliente HTTP/1.1 com pool de 8 conexões. Os metadados continuam no HTTP/2.
- **Readahead adaptativo e paralelo.**
  - Depois de uma leitura sequencial, a janela começa em 2 chunks (8 MiB) e dobra a cada leitura sequencial, até 32 chunks (128 MiB). Uma leitura fora de ordem volta a janela ao início.
  - Os chunks que faltam na janela saem em pedidos de 4 chunks (16 MiB), cada um em paralelo, limitados pelos 8 downloads simultâneos do `Limiter`.
  - Um programa que lê só o cabeçalho de um arquivo não puxa megabytes; uma cópia ou um player mantém vários pedidos em andamento.
- **Falha rápida sem rede.**
  - A conexão espera no máximo 10 s (eram 15), e "conexão recusada", DNS e timeout de conexão fazem 2 tentativas (eram 3).
  - Depois que uma chamada desiste por falha de rede, o cliente fica até 2 min (era 30 s) em modo offline: cada chamada faz uma tentativa só, e o envio espera no máximo 4 s pela resposta (`DriveError::Unreachable`, tratado como erro de rede). Qualquer resposta do Drive encerra o modo offline.
  - Uma renovação de token que não alcança o Google é lembrada por 15 s: quem chega nesse intervalo recebe o mesmo erro na hora, em vez de esperar em fila outra tentativa de até 30 s.
  - No FUSE, a falha de rede e a de renovação de token viram `EIO` (antes, a de token virava `EACCES`).
- **Atalhos de pasta em ciclo.** Um atalho para a própria pasta ou para uma pasta acima dela aparece como arquivo vazio, como um atalho quebrado. A checagem vale tanto na listagem quanto nas mudanças, para que `find`, indexadores e cópias não entrem numa árvore sem fim.

## Consequências
- A meta de leitura sequencial (≥ 80% da banda) depende do que o Drive entrega por conta: o resultado é ~65–85% do teto observado de ~55 MB/s, não da banda nominal da rede.
- A meta de listar 5.000 itens em menos de 3 s não se cumpre com paginação sequencial. Propostas:
  - listagem progressiva: o `readdir` entrega a primeira página em ~1 s e as outras conforme chegam;
  - consultas em paralelo, particionadas por `createdTime`.

  Fica para depois da v1, com decisão do usuário.
- Uma janela de 128 MiB à frente consome banda num player de vídeo, por exemplo. O cache absorve, mas numa rede limitada pesa; o switch "Pausar em conexões limitadas" (fora da v1) seria o lugar de reduzir isso.
