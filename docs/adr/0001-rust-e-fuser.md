# ADR 0001 — Rust com `fuser` em modo Rust puro

**Data:** 2026-11-07 · **Status:** aceita

## Contexto
O app precisa de um filesystem FUSE eficiente, concorrência de rede e um binário fácil de distribuir. O autor pediu Rust. A máquina de desenvolvimento não tem `fuse3-devel`.

## Decisão
Rust (1.99) com o crate `fuser` 0.18 **sem** a feature `libfuse`: ele fala o protocolo FUSE direto com `/dev/fuse` e usa o binário `fusermount3` para montar. SQLite via `rusqlite` com `bundled`, HTTP via `reqwest` com `rustls`.

## Consequências
- Sem dependências de sistema além de `fuse3` (runtime) e `fusermount3`.
- Callbacks do `fuser` são síncronos; a ponte para o `tokio` é feita com `Handle::block_on` só em cache miss.
- Se precisarmos de recursos só da libfuse (ex.: `FUSE_CAP_*` específicos), dá para ligar a feature `libfuse3` depois.
