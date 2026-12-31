# 05 — Roadmap por fases

Estado em **2026-11-08**: documentação, Fase 0 (protótipo aprovado) e M1 a M6 concluídas; M7 em andamento. Atualize este arquivo e a tabela do `AGENTS.md` ao concluir cada fase.

Legenda: `[ ]` a fazer · `[x]` feito · `[~]` em andamento.

---

## Fase 0 — Protótipo HTML/Tailwind  `[x]`

Espec: `04-prototipo.md`. Design: `03-design-system.md`.

- [x] `index.html`, `theme.css` (Tailwind `@theme` + classes de componente + arte), `app.js`, `assets/brand/zync-mark.svg`
- [x] Telas: login (4 estados), onboarding, contas (+ diálogo remover, vazio), atividade (+ callout, vazio), offline (+ diálogo adicionar, vazio), preferências, bandeja (4 estados), toasts
- [x] Toggle de tema persistente; `prefers-reduced-motion`; foco e teclado
- [x] Interface em pt-BR, en e es (`i18n.js`, seletor no login e em Preferências, formatação por idioma, capturas en/es)
- [x] Capturas em `screenshots/`; `README.md` do protótipo
- **Aceite:** checklist do `04-prototipo.md` completo e aprovação explícita do usuário (aprovado em 2026-11-07).

---

## M1 — Scaffold, auth e API básica  `[x]`

- [x] `Cargo.toml` workspace, crates vazios (`zync-core`, `zync-fuse`, `zync-daemon`, `zync-cli`, `zync-tray`), `rust-toolchain.toml`, `rustfmt.toml`, `clippy` limpo, CI local (`scripts/check.sh`)
- [x] `zync-core::config` (leitura/escrita de `config.toml`, XDG, validação) + `paths`
- [x] `zync-core::auth`: fluxo PKCE loopback, `TokenStore` (keyring + arquivo), `AuthProvider` com refresh
- [x] `zync-core::drive`: `DriveClient` com `about`, `files.list`, `files.get`, retry/backoff, limitador; testes com `wiremock`
- [x] `zync login` (abre navegador, salva tokens, mostra e-mail/cota) e `zync ls <email> [path]`, com mensagens em pt-BR, en e es (tabela provisória até os catálogos da M6)
- **Aceite:** `zync login` conclui pelo navegador com a conta real; tokens aparecem no KWallet; `zync ls` lista `My Drive`; `cargo test` verde; 429 simulado no wiremock gera backoff. (Cumprido em 2026-11-07.)

## M2 — Mount somente leitura  `[x]`

- [x] `zync-core::store`: schema, migrações, CRUD de nós, regras de nome, nós sintéticos
- [x] `zync-core::sync::Lister` (lazy, paginado, reconciliação)
- [x] `zync-core::cache::ContentStore` (arquivo esparso, bitmap, download por Range com coalescência, readahead, in-flight dedup)
- [x] `zync-fuse::DriveFs`: `init/lookup/getattr/readdir/open/read/release/statfs`; `spawn_mount`; desmontagem limpa (sem `auto_unmount`, ADR 0008)
- [x] `zyncd` mínimo: monta todas as contas da config; `SIGTERM` desmonta; mount órfão é limpo ao subir
- [x] Teste de integração FUSE contra wiremock (`#[ignore]`)
- **Aceite:** Dolphin navega `My Drive`; abrir PDF grande no Okular baixa só os chunks lidos (medir com `du` no cache); `cat` parcial funciona; `ls -l` mostra tamanhos e datas corretos; desmonta sem processo preso.
- **Verificado em 2026-11-07 com a conta real, pelo shell:**
  - `ls -l` com os mesmos 35 nomes, tamanhos e datas da API;
  - 150 pastas listadas a frio em 7,9 s;
  - leitura de 1 MiB no meio de um arquivo de 211 MiB baixou só o chunk 25 (4,0 MB em disco);
  - `head -c` parcial;
  - md5 igual ao do Drive em 4 arquivos lidos inteiros;
  - `SIGTERM` desmonta em 2 s mesmo com um shell dentro do mount;
  - mount órfão de `kill -9` limpo ao subir de novo.

  O usuário conferiu o Dolphin e o Okular no mesmo dia. O aviso `getxattr` não implementado (ACLs consultadas pelo Dolphin) foi resolvido respondendo `ENOSYS` sem log, como em `listxattr`, `flush` e `lseek`.

## M3 — Sincronização de metadata, cache e Docs  `[x]`

- [x] `ChangesPoller` com cursor persistido, aplicação de mudanças, `Notifier::inval_*`
- [x] `Evictor` LRU por limite; `PinManager` (pin/unpin, download em background, novos arquivos em pasta pinada)
- [x] `Shared drives/` (via `drives.list`) e `Shared with me/` (somente leitura)
- [x] Atalhos do Drive resolvidos para o alvo (na M2 aparecem como arquivo vazio; ver "Pontos em aberto" no `02-arquitetura.md`)
- [x] Google Docs: modo atalho (`.gdoc` JSON) e modo export (`files.export` no open, tamanho atualizado)
- [x] `zync pin/unpin`, `zync cache clear`
- **Aceite:** editar no site reflete no mount em ≤30 s sem remount; renomear no site reflete; cache nunca passa do limite (exceto arquivo aberto); pasta pinada lê com rede desligada; `.gdoc` tem JSON válido com `url`.
- **Verificado em 2026-11-07** (ADR 0009):
  - Com a conta real, num `zyncd` de teste em HOME separado:
    - `Shared with me` com 57 itens;
    - `.gdoc` e `.gsheet` com JSON válido e tamanho no `stat` igual ao conteúdo;
    - `zync pin` de uma pasta com 10 arquivos, baixada pelo daemon em 19 s;
    - sem rede (proxy morto), a pasta offline lida inteira com md5 igual ao do Drive, montagem em 0,11 s e leitura de arquivo não baixado falhando em 1,2 s;
    - `zync cache clear` preservando os offline;
    - poller rodando contra o Drive real sem erros.
  - Contra wiremock, incluindo um mount real: renomeação e edição aplicadas pelo poller e visíveis no mount na hora (invalidação do kernel), limite do cache entre duas contas com arquivo aberto e pinado.
  - Em 2026-11-08 o usuário editou e renomeou arquivos no site e viu o resultado no mount, sem remontar.

## M4 — Escrita  `[x]`

Desenho em ADR 0010.

- [x] `write/flush/fsync/release` com staging local (`~/.local/share/zync/<email>/staging/<inode>`) e debounce de 2 s depois do último `release`; `create`, `mkdir`, `unlink`, `rmdir`, `rename`, `setattr` (truncate, mtime); `O_TRUNC` sem baixar (`FUSE_ATOMIC_O_TRUNC`)
- [x] `upload_queue` persistente (schema v3); `UploadWorker` com resumable upload (8 MiB), retomada por `session_uri`, ordem de dependência (pasta antes de filhos)
- [x] Conflitos (md5 de onde a edição partiu), cópia `(conflicted copy AAAA-MM-DD)`, evento `SyncEvent::Conflict` (o sinal D-Bus `ConflictDetected` vem na M5)
- [x] Lixeira vs. permanente (`delete_mode`); `EDQUOT` em cota cheia
- [x] Salvamento atômico (Kate, LibreOffice): arquivo novo renomeado por cima de um do Drive vira versão nova do mesmo arquivo
- [x] Rascunhos de editores (`*.kate-swp`, `.~lock.*#`, `~$*`, swap do vim, `.goutputstream-*`) ficam só locais
- [x] Lixeira do KDE: `.Trash-$UID` virtual e só local na raiz do mount. "Mover para a lixeira" no Dolphin vira `trash` no Drive, e nenhuma pasta `.Trash-*` é criada no Drive. Restaurar tira da lixeira do Drive; esvaziar só esquece localmente
- [x] Testes:
  - wiremock: resumable (308, retomada depois de reinício), nova versão, conflito, salvamento atômico, move, lixeira (`tests/write.rs`);
  - mount real: escrita pelo filesystem (`write_through_a_real_mount`) e a lixeira pelo KIO de verdade (`dolphin_trash_through_kio`, com `ZYNC_TEST_KIO=1`).
- **Aceite:**
  - `cp` de 100 MB para o mount aparece no site com md5 igual;
  - salvar no Kate gera nova versão;
  - `mv` entre pastas move no Drive;
  - `rm` manda para a lixeira;
  - Del no Dolphin manda para a lixeira do Drive sem criar `.Trash-1000` no Drive;
  - matar o daemon no meio de um upload e subir de novo retoma do ponto;
  - editar o mesmo arquivo no site e local gera cópia de conflito sem perder nada.
- **Verificado em 2026-11-08:**
  - Contra wiremock e mount real: os 10 testes de escrita do núcleo e os 3 de mount real passam, incluindo a lixeira pelo `kioclient move … trash:/`.
  - Com a conta real, em dois `zyncd` isolados (outro `HOME`, numa pasta de teste mandada depois para a lixeira):
    - `cp` de 100 MB: a fila esvaziou em 13 s (~9,5 MB/s, contando os 2 s de espera); o md5 do Drive é igual ao local, e também ao de uma segunda instância que baixou o arquivo com o cache vazio.
    - `kill -9` no meio de um upload de 300 MB: ao subir, o daemon limpou o mount órfão, perguntou ao Drive (103 MiB já estavam lá) e terminou em 20 s, com md5 igual.
    - `mv` entre pastas e `rm` conferidos pela API; o `rm` foi para a lixeira.
    - Lixeira pelo KIO real: o arquivo foi para a `.Trash-1000` da raiz do mount e para a lixeira do Drive, sem pasta nova no Drive. A `.Trash-1000/` que já existe no My Drive é de outro cliente, de 2025-10-16.
    - Conflito com duas instâncias, uma sem rede: `conflito (conflicted copy 2026-11-08).txt` ficou com a edição local e o original com a versão remota.
    - Salvamento atômico (temporário e `mv -f` por cima): mesmo id no Drive, versão de 6 para 7.
  - O usuário salvou no Kate (versão nova no site) e usou o Del no Dolphin (lixeira do Drive) no próprio daemon, no mesmo dia.

## M5 — Daemon D-Bus, CLI completa, systemd  `[x]`

Desenho em ADR 0011.

- [x] Interface `org.zync.Daemon1` completa (métodos e sinais do `02-arquitetura.md`) com `zbus`; contrato e proxy em `zync-core::dbus`
- [x] `AddAccount` via daemon (OAuth iniciado no daemon, URL devolvida ao cliente; a conta nova monta sem reiniciar)
- [x] CLI inteira sobre D-Bus (`accounts`, `status [--json]`, `pause/resume`, `open`, `config get/set`, `logout`; `login`, `pin`, `unpin` e `cache clear` pelo daemon quando ele roda)
- [x] Erros e sinais D-Bus com códigos estáveis (sem texto de UI no daemon); mensagens da CLI nos três idiomas
- [x] `packaging/zync.service` (`systemd --user`, `Type=dbus`, sessão gráfica), lock de instância única, logs no journal
- [x] Reconexão: a CLI lida com daemon ausente (mensagem clara + sugestão `systemctl --user start zync`); a bandeja, na M6
- **Aceite:**
  - `systemctl --user enable --now zync` monta tudo no login;
  - `zync status` mostra estados;
  - `busctl --user introspect org.zync.Daemon1 /org/zync/Daemon1` lista a interface;
  - `zync login` via daemon adiciona conta sem reiniciar.
- **Verificado em 2026-11-08:**
  - Teste de ponta a ponta (`crates/zync-daemon/tests/service.rs`), com `dbus-daemon` privado, Drive simulado e mount real:
    - segundo daemon recusado no mesmo barramento;
    - introspecção com métodos e sinais, e `StatusChanged` recebido;
    - `ListAccounts`, `Pin`/`Unpin`/`ListPins` com erros tipados, `SetPaused` gravado na config;
    - escrita pelo mount aparecendo em `RecentActivity`, e conta voltando a `idle`;
    - `GetConfig`/`SetConfig` (gravado; chave desconhecida recusada), `ClearCache`;
    - `AddAccount` devolvendo a URL do Google, segundo login recusado e cancelamento;
    - `RemoveAccount` desmontando e apagando DB, cache, tokens e entrada na config;
    - `Quit`.
  - Com a conta real, num `zyncd` isolado em barramento privado (sem `logout`, que apagaria as credenciais do cofre):
    - `zync accounts`, `status`, `status --json`, `pause`, `resume`, `config get/set` (inclusive valores inválidos), `pin` de caminho inexistente e `cache clear`, em pt-BR, en e es;
    - `busctl introspect` com as assinaturas da tabela;
    - segunda instância recusada pela trava;
    - CLI sem daemon explicando como iniciá-lo;
    - `Quit` desmontando.
  - Sob o systemd (`systemd-run --user`): log no journal sem horário e sem cores; com zero contas o daemon fica no ar.
  - `systemd-analyze --user verify` aceita a unit.
  - Aceite do usuário no mesmo dia, com a unit instalada:
    - `systemctl --user enable --now zync` ativo, ligado ao `graphical-session.target`;
    - `zync status` com o estado, e `busctl --user introspect` com 15 métodos e 5 sinais;
    - `zync login` pelo daemon atualizando as credenciais sem desmontar;
    - pasta montada sozinha ao entrar de novo na sessão do Plasma.

## M6 — Tray e janela Slint  `[x]`

- [x] `ksni` com 4 estados, tooltip, menu; abre a janela; "Abrir pasta" chama `xdg-open` (registro no StatusNotifierWatcher do Plasma conferido; ícone e dica pelo D-Bus)
- [x] Geração de `ui/theme.slint` a partir de `tokens.css`; componentes compartilhados (`scripts/gen-theme.py`, `scripts/extract-icons.py`, ambos com `--check`)
- [x] Telas Slint = rotas do protótipo aprovado (login, onboarding, contas, atividade, offline, preferências); `--snapshot` gera as capturas com os nomes do protótipo para comparar lado a lado
- [x] Autostart `.desktop`; `zync-open.desktop` + `zync-mime.xml` para `.gdoc/.gsheet/.gslides` (e `.gdraw`, `.gform`); validados com `desktop-file-validate` e detectados pelo GIO e pelo KDE num `XDG_DATA_HOME` isolado
- [x] Notificações (D-Bus `org.freedesktop.Notifications`) para conflito e erro, se ligadas (`notifications` em `[defaults]`)
- [x] i18n: `i18n/{en,es}.po` extraídos de `.slint` e Rust (`scripts/i18n.py`), `@tr()` com traduções embutidas, menu da bandeja, toasts, notificações e CLI pelo mesmo catálogo, `language` na config, troca ao vivo
- [x] Daemon: `AccountDetails`, `CacheUsage`, `QueueLength`, `RetryQueue`, `ListFolders`, `SetAccountOptions` para a janela (ADR 0012)
- **Aceite:** tray aparece no Plasma com ícone correto por estado; janela abre em cada tela com dados reais do daemon; "Entrar com o Google" na janela abre o navegador e, ao concluir, mostra o onboarding; duplo clique em `.gdoc` no Dolphin abre o documento no navegador; com `LANG=es_MX.UTF-8` e `LANG=en_US.UTF-8` tudo aparece no idioma, e trocar em Preferências aplica sem reiniciar; capturas comparadas lado a lado com o protótipo.
- **Verificado em 2026-11-08:**
  - `scripts/check.sh` com tema, ícones e catálogos conferidos; teste de ponta a ponta do serviço D-Bus com os métodos novos (`AccountDetails`, `CacheUsage`, `QueueLength`, `RetryQueue`, `ListFolders`, `SetAccountOptions`).
  - Capturas `--snapshot` de todas as telas do protótipo, nos temas e idiomas das aprovadas, em `docs/design/slint/screenshots/`, comparadas lado a lado.
  - Com a conta real e o daemon novo instalado:
    - bandeja registrada no StatusNotifierWatcher com ícone e dica certos;
    - janela com nome, cota, pasta e modo Docs reais;
    - o KWin associa a janela ao `zync-tray.desktop` (ícone na barra de tarefas);
    - uma notificação de teste chegou à sessão.
  - O usuário conferiu os ícones por estado, o login com primeira configuração, o duplo clique em `.gdoc` no Dolphin e os três idiomas, com troca ao vivo.

## M7 — Hardening e empacotamento  `[ ]`

- [x] Cobertura:
  - store, cache, drive e OAuth com wiremock (`crates/zync-core/tests/`);
  - sync, com mudanças removidas, pins, atalhos em ciclo e listagem de 5.000 itens;
  - escrita, com conflitos e fila;
  - FUSE com mount real (`zync-fuse -- --ignored`);
  - daemon de ponta a ponta (`zync-daemon -- --ignored`).
- [x] Revisão de backoff, limites, timeouts e comportamento offline: modo offline com uma tentativa e envio limitado a 4 s; renovação de token sem fila; `EIO` em vez de `EACCES` quando o token não renova por falta de rede; atalhos de pasta em ciclo (ADR 0014)
- [~] Desempenho (ADR 0014):
  - leitura sequencial pelo cache de ~6 para 35–48 MB/s, ~65–85% do teto observado do Drive (~55 MB/s), com HTTP/1.1 e readahead adaptativo em paralelo;
  - listagem de 5.000 itens: 62 ms locais, mas ~9–10 s no Google com paginação sequencial; a meta de < 3 s pede `readdir` progressivo ou consultas paralelas, a decidir com o usuário.
- [x] `scripts/install.sh` (binários em `~/.local/bin`, unit, desktop, mime, ícones, licenças) e `scripts/uninstall.sh` (`--purge` apaga dados e tokens); testados num `HOME` isolado
- [x] Spec RPM (Fedora), construída localmente e offline por `scripts/rpm.sh`; COPR possível desde a abertura do código, ainda não configurado (ADR 0015); AppImage opcional, adiado
- [x] `README.md` de usuário final; `CHANGELOG.md`; licença definida: `GPL-3.0-or-later`, com o Slint sob a GPL-3.0 (ADR 0015) e `THIRD-PARTY-LICENSES.txt` gerado por `scripts/licenses.py`
- **Aceite:** instalar do zero numa VM Fedora limpa e passar o roteiro manual do `01-visao-e-escopo.md` (métricas de sucesso).

---

## v2 (ideias, fora do escopo atual)

- Modo mirror (pasta real sincronizada) com engine de reconciliação e watcher (`notify`).
- Emblemas no Dolphin (plugin KIO/KOverlayIconPlugin via D-Bus).
- Edição de Google Docs por export/import.
- Seleção de pastas visíveis (ignorar pastas no mount).
- **Microsoft OneDrive**, o próximo provedor depois do Google Drive. Exige separar do `zync-core` o que é específico do Google (login, API, documentos online) atrás de uma interface comum; pede um ADR antes de começar.
- Outros provedores de nuvem, depois do OneDrive.
