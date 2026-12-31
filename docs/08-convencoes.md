# 08 — Convenções

## Idioma

- Conversa com o usuário, documentação, mensagens de commit: **português do Brasil**.
- Interface: **pt-BR (idioma-fonte), inglês e espanhol** (ADR 0007). Todo texto visível vem do catálogo (protótipo: `docs/design/v1/i18n.js`; Rust: `@tr()` no Slint e os catálogos `i18n/*.po`); nada de string de UI fixa no código. String nova ou alterada entra nos três idiomas no mesmo commit.
- Inglês americano; espanhol neutro da América Latina, com "tú". Termos do Drive seguem a interface oficial do Google em cada idioma (lixeira/trash/papelera).
- Código, identificadores, comentários técnicos, logs, nomes de métodos D-Bus: **inglês**.

## Rust

- Edição 2024, `rust-version` fixado no `Cargo.toml` do workspace.
- `cargo fmt` e `cargo clippy --workspace --all-targets -- -D warnings` limpos antes de considerar uma tarefa concluída.
- Erros: `thiserror` nas libs (`zync-core`, `zync-fuse`) com enums por domínio (`AuthError`, `DriveError`, `StoreError`, `CacheError`); `anyhow` só nos binários.
- Async: `tokio` multi-thread. Callbacks do `fuser`: o que sai da store ou do disco responde na hora; o que precisa de rede vira tarefa no runtime e responde de lá (ADR 0008). Nada de `block_on` nas threads do FUSE.
- Nada de `unwrap()` fora de testes. `expect()` só com invariantes documentadas.
- Logs com `tracing`; níveis: `error` (ação do usuário necessária), `warn` (degradação, retry), `info` (eventos de ciclo de vida: mount, login, conta), `debug` (chamadas de API), `trace` (ops FUSE). Nunca logar tokens, nem conteúdo de arquivos, nem e-mails em nível `info`+ (use `debug`).
- Dependências: fixar versão minor (`"0.18"`, `"1.54"`). Revisar licenças: precisam ser compatíveis com a GPL-3.0 (MIT, Apache-2.0, BSD, ISC, MPL-2.0 ok).
- Estrutura por domínio dentro de cada crate (`auth/`, `drive/`, `store/`, `cache/`, `sync/`), não por tipo de arquivo.

## Testes

- Unitários ao lado do código (`#[cfg(test)]`).
- `zync-core` testa a Drive API contra `wiremock` (nunca contra a API real em CI).
- Integração FUSE em `crates/zync-fuse/tests/`, marcada `#[ignore]`, roda com `cargo test -- --ignored` quando há `/dev/fuse`.
- Cada bug corrigido ganha um teste que o reproduz.

## Git

- Branch principal `main`. Trabalho direto em `main` enquanto for um só autor; branches por fase quando houver mais gente.
- Commits pequenos, no imperativo, em pt-BR: `Adiciona tela de contas ao protótipo`, `Implementa leitura por chunks no ContentStore`.
- Corpo do commit explica o porquê quando não for óbvio.
- Nunca commitar segredos, `target/`, capturas gigantes sem necessidade.

## Protótipo (HTML/Tailwind)

- Um `index.html`, um `theme.css`, um `i18n.js` (catálogos) e um `app.js`. Vanilla JS, sem framework, sem build.
- Tailwind v4 via CDN do navegador, com `@theme` mapeando para os papéis de `tokens.css`. Classes utilitárias só com nomes semânticos (`bg-surface`, `text-secondary`), nunca `bg-[#0B1A2E]`.
- Acessibilidade mínima: rótulos visíveis, `aria-*` nos controles customizados, foco visível, `prefers-reduced-motion`.

## Slint (M6)

- Um arquivo `.slint` por tela do protótipo, componentes compartilhados em `ui/components/`.
- Cores vêm de um `Theme` global gerado a partir de `tokens.css` (script em `crates/zync-tray/build.rs` ou arquivo gerado commitado). Mesmos nomes de papel.

## Documentação

- Ao concluir uma fase: atualizar a tabela "Estado atual" do `AGENTS.md` e marcar os itens no `docs/05-roadmap.md`.
- Decisões novas que mudem arquitetura ou escopo viram um ADR curto em `docs/adr/`.
