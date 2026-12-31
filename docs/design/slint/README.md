# Janela Slint (M6) — capturas

As telas do `zync-tray` com os dados fictícios do protótipo, nos mesmos temas, idiomas e nomes de arquivo das capturas aprovadas em `docs/design/v1/screenshots/`, para comparar lado a lado (ADR 0012).

```bash
cargo run -p zync-tray -- --snapshot docs/design/slint/screenshots
cargo run -p zync-tray -- --snapshot docs/design/slint/screenshots --only offline   # só as que contêm "offline"
```

A janela abre na área de trabalho enquanto as capturas são feitas (cerca de 15 s). `settings-about-dark.png` não tem par no protótipo: mostra o fim de Preferências, com a atribuição do Slint mantida por cortesia (ADR 0015). `ZYNC_SNAPSHOT_HEIGHT=<px>` captura com a janela mais alta. As imagens têm o tamanho da janela (960×640 em escala 1); as do protótipo mostram a página inteira, com a janela no centro.

Diferenças conhecidas em relação ao protótipo:
- a barra de título não tem o botão de fechar (o gerenciador de janelas desenha o seu);
- o switch "Pausar em conexões limitadas" ficou de fora (fora do plano da v1);
- o login não mostra "Copiar o link de login" antes de começar: o link só existe depois de "Entrar com o Google";
- parágrafos um pouco mais justos (o Slint não tem altura de linha configurável).
- o login lembra de marcar a caixa do Google Drive na tela do Google, e a conta com acesso expirado tem o link "Expira toda semana?" (não existiam no protótipo).
