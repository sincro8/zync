# Janela Slint — capturas

As telas do `zync-tray` com dados fictícios, por situação, tema e idioma, para comparar com o desenho aprovado em `docs/design/v2/` (ADR 0016).

```bash
cargo run -p zync-tray -- --snapshot docs/design/slint/screenshots
cargo run -p zync-tray -- --snapshot docs/design/slint/screenshots --only offline   # só as que contêm "offline"
```

A janela abre na área de trabalho enquanto as capturas são feitas (cerca de 15 s). `settings-about-dark.png` mostra o fim de Preferências, com a atribuição do Slint mantida por cortesia (ADR 0015). `ZYNC_SNAPSHOT_HEIGHT=<px>` captura com a janela mais alta. As imagens têm o tamanho da janela (1000×680 em escala 1).
