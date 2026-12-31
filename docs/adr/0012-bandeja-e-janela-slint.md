# ADR 0012 — Bandeja e janela: Slint sem bandeja própria, catálogo único e cliente por D-Bus

**Data:** 2026-11-08 · **Status:** aceita

## Contexto
Na M6 o `zync-tray` junta o ícone na bandeja (`ksni`) e a janela Slint que implementa o protótipo aprovado (ADR 0003, ADR 0006). Na hora de montar isso contra as versões fixadas, apareceram escolhas que o plano não cobria:
- o Slint traz uma bandeja própria (`ksni` sobre `async-io`) que briga com a nossa (`ksni` sobre tokio);
- o ambiente não tem `fontconfig-devel`, e as fontes do sistema dependem dele;
- o idioma precisa trocar ao vivo e ser o mesmo na janela, no menu da bandeja, nas notificações e na CLI;
- a janela tem que saber o estado do daemon sem tocar em banco nem cache;
- o que fazem "Sair do Zync", "Iniciar com a sessão" e os links de "Sobre";
- como comparar a janela com as capturas do protótipo.

## Decisão
- **Slint 1.18 sem as features padrão.** Só `std`, `backend-winit`, `renderer-femtovg`, `renderer-software` e `accessibility`, sem a `system-tray` do Slint; a bandeja é o nosso `ksni` com tokio. O `fontique` usa `fontconfig-dlopen`: a `libfontconfig` é carregada em tempo de execução, como o `fuser` sem `libfuse-devel`. Inter e JetBrains Mono vão embutidas no binário.
- **Tema e ícones gerados.** `scripts/gen-theme.py` escreve `ui/theme.slint` a partir do `tokens.css`. `scripts/extract-icons.py` escreve:
  - os ícones da janela (os do protótipo, traço Lucide);
  - os quatro ícones simbólicos da bandeja (`zync-{idle,syncing,error,paused}-symbolic`, recoloridos pelo Plasma);
  - o ícone do aplicativo.

  Os dois scripts têm `--check`, que roda no `scripts/check.sh`. O ícone de sincronização é estático: trocar quadros a cada 500 ms geraria tráfego D-Bus contínuo no painel.
- **Um catálogo só, sem contexto.** `i18n/{en,es}.po`, com o texto pt-BR como `msgid`:
  - a janela usa as traduções embutidas do Slint com `DefaultTranslationContext::None`;
  - o Rust (bandeja, notificações, toasts, CLI) usa `zync_core::catalog` (`tr`, `tr_plural`), que embute os mesmos arquivos;
  - o mesmo texto tem uma tradução só, onde quer que apareça;
  - `scripts/i18n.py` extrai `@tr(…)` e `tr(…)`/`tr_plural(…)` para `i18n/zync.pot` e atualiza os `.po`; o `check` falha com tradução faltando ou placeholders diferentes.

  As traduções da interface vieram do protótipo aprovado (`bootstrap`); as novas foram escritas à mão. A tabela provisória da CLI (`messages.rs`) passou a ler o catálogo.
- **Idioma e tema ao vivo.** Os dois vêm de `[defaults]` (`language`, `theme`). A janela grava com `SetConfig` (ou direto no `config.toml` sem o daemon) e aplica na hora: `select_bundled_translation` na janela e o catálogo no resto. `theme = "system"` segue o `color-scheme` do xdg-desktop-portal, inclusive quando muda.
- **A janela é cliente do daemon.** Ela consulta `org.zync.Daemon1` a cada 1 s com a janela aberta e a cada 4 s fechada (só a bandeja), e também na hora de um `StatusChanged`. Para isso, o daemon ganhou:
  - `AccountDetails`, `CacheUsage`, `QueueLength` e `ListFolders`;
  - `SetAccountOptions` (pasta de montagem e modo Docs por conta);
  - `RetryQueue` (o "Tentar novamente" da Atividade).

  Sem o daemon, a janela mostra as contas do `config.toml` com o aviso "zyncd parado".
- **Instância única** pelo nome `org.zync.Tray1`. Um segundo `zync-tray` chama `Show(rota)` no primeiro e sai; o menu de aplicativos abre a janela que já existe. Fechar a janela só a esconde: a bandeja continua.
- **Login e onboarding.** "Entrar com o Google" chama `AddAccount`, e a janela abre a URL no navegador. Ao receber `AccountAdded`, vai para a primeira configuração, que grava a pasta e o modo Docs com `SetAccountOptions` e cria ou remove o autostart. O seletor de pasta é o do xdg-desktop-portal, com `kdialog` como reserva.
- **Ações do desktop.**
  - "Sair do Zync" para o `zyncd` (`Quit`, que desmonta as pastas) e depois a bandeja, como no protótipo.
  - "Iniciar com a sessão" cria ou remove `~/.config/autostart/zync-tray.desktop`, com `--hidden`; o daemon continua com o systemd.
  - `--hidden` deixa só o ícone: nenhuma janela e nenhuma tarefa na barra. O backend winit do Slint cria a janela nativa de todo componente assim que o laço de eventos começa, mostrada ou não. No Wayland uma janela nunca fica oculta, só é destruída, e o `xdg_toplevel` vazio (`app_id` `zync-tray`, sem buffer) aparecia como tarefa no Plasma. Com `--hidden` no Wayland, `Controller::discard_hidden_native_window` mostra e esconde a janela de uma vez, o que a destrói sem desenhar nada; o próximo `show` a recria, como depois do botão de fechar. No X11 a janela nasce desmapeada e nada muda. Exige a feature `unstable-winit-030` do Slint, para alcançar a janela do winit (`WinitWindowAccessor`) e testar se ela é Wayland.
  - Notificações por `org.freedesktop.Notifications`, para conflito e erro, se `notifications = true` (chave nova em `[defaults]`).
  - "Ver logs" salva o journal do `zync.service` em `~/.cache/zync/reports/` e abre o arquivo.
  - "Reportar problema" faz o mesmo e acrescenta versões, sistema e estados das contas, sem e-mails.
  - "Licenças de terceiros" abre as licenças das fontes e dos ícones embutidos.
- **Identidade no desktop.** A janela declara o `app_id` `zync-tray` no Wayland, igual ao nome do `zync-tray.desktop` (`Icon=zync`), para o compositor achar o ícone e o nome na barra de tarefas. O ícone da janela do Slint só vale no X11. As notificações apontam para a mesma entrada (`desktop-entry`).
- **Atalhos do Google Docs.** O pacote MIME `zync-mime.xml` define `application/vnd.google-apps.{document,spreadsheet,presentation,drawing,form}` para `*.gdoc`, `*.gsheet`, `*.gslides`, `*.gdraw` e `*.gform`, como subclasses de JSON. O `zync-open.desktop` (`zync open %f`) é o aplicativo deles.
- **Capturas.**
  - `zync-tray --demo` roda com os dados fictícios do protótipo.
  - `zync-tray --snapshot <pasta>` fotografa cada tela, tema e idioma das capturas aprovadas, com os mesmos nomes, para comparar lado a lado.
  - `zync-tray --capture <pasta>` fotografa as telas com os dados do daemon. Essas capturas têm dados reais e não entram no repositório.

## Consequências
- O switch "Pausar em conexões limitadas" do protótipo ficou de fora: precisa do estado *metered* do NetworkManager e de uma chave nova, e não estava no plano da v1.
- O texto do Slint não tem altura de linha configurável; parágrafos ficam um pouco mais justos que no protótipo.
- A lista completa de licenças das dependências Rust (`cargo about` ou similar) entra na M7, junto com a licença do projeto. O Slint é GPL-3.0, royalty-free com atribuição, ou comercial; a escolha da licença do Zync precisa ser compatível.
- Quem instala os ícones em `~/.local/share/icons/hicolor` precisa atualizar o `icon-theme.cache`, se ele existir (`gtk-update-icon-cache -f -t`). Um cache antigo esconde o ícone novo do lançador. O instalador da M7 faz isso.
- A bandeja informa sempre o `IconThemePath` (a pasta `icons` onde os ícones estão instalados, ou `packaging/icons` na árvore de código). Sem ele, o painel procura pelo carregador global do `plasmashell`. Se esse carregador já tiver procurado o nome antes da instalação, guarda que o ícone não existe, e o ícone fica vazio na bandeja até um sinal `iconChanged`, que o instalador também envia.
- Toda string nova de interface entra em `@tr`/`tr` e depois em `scripts/i18n.py update`. O `check.sh` falha até as três línguas estarem completas.
