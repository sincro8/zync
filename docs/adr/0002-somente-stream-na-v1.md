# ADR 0002 — v1 só com File Stream (sem modo mirror)

**Data:** 2026-11-07 · **Status:** aceita

## Contexto
O Insync oferece dois modos: stream (pasta virtual, download sob demanda) e mirror (pasta real sincronizada em duas vias). Mirror exige um engine de reconciliação (watcher, três estados, resolução de conflitos locais) independente do FUSE.

## Decisão
A v1 entrega só o modo stream, com escrita, cache com limite e pastas "disponível offline" (que cobrem o principal caso de uso do mirror: ter arquivos no disco).

## Consequências
- Menos código e um único caminho de escrita (via FUSE → fila de upload).
- Sem acesso aos arquivos quando o daemon não está rodando (pinados inclusive, pois ficam no cache, não numa pasta normal). Aceitável para a v1.
- Mirror fica listado na v2.
