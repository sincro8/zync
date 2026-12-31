# Documentação do Zync

Leia nesta ordem na primeira vez:

1. [`01-visao-e-escopo.md`](01-visao-e-escopo.md) — o problema, o público, o que entra e o que fica de fora, decisões tomadas.
2. [`05-roadmap.md`](05-roadmap.md) — as fases (0 a M7), tarefas e critérios de aceite. Diz em que ponto estamos.
3. [`03-design-system.md`](03-design-system.md) — identidade visual (herdada do Sentinnel v5) e como mapear para Tailwind e para Slint.
4. [`04-prototipo.md`](04-prototipo.md) — especificação completa da Fase 0 (telas, estados, textos).
5. [`02-arquitetura.md`](02-arquitetura.md) — desenho técnico em Rust: crates, FUSE, cache, sincronização, auth, D-Bus.
6. [`06-google-oauth.md`](06-google-oauth.md) — criar o OAuth Client no Google Cloud e o fluxo de login.
7. [`07-drive-api.md`](07-drive-api.md) — a superfície da Drive API v3 que o Zync usa.
8. [`08-convencoes.md`](08-convencoes.md) — convenções de código, testes, commits e logs.
9. [`adr/`](adr/) — registros curtos de decisão.

Pastas:
- `design/v1/` — protótipo HTML/Tailwind (Fase 0) e assets de design.
- `design/v1/reference/` — arte de grade do login, extraída do Sentinnel v5.
