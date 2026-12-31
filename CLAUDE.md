@AGENTS.md

# Notas específicas para o Claude Code

- Responda sempre em português do Brasil.
- Antes de qualquer implementação, consulte `docs/05-roadmap.md` e confira em qual fase o projeto está (tabela "Estado atual" no `AGENTS.md`). Atualize a tabela quando concluir uma fase.
- Para verificar o protótipo use as ferramentas de navegador (claude-in-chrome) e salve as capturas em `docs/design/v1/screenshots/`.
- Para a parte FUSE, teste com um mount real em `/tmp`-like dentro do `$HOME` e desmonte ao final (`fusermount3 -u`).
