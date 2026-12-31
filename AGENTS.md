# AGENTS.md — instruções para agentes de IA no projeto Zync

Este arquivo é a porta de entrada para qualquer modelo/agente que trabalhe neste repositório. Leia-o inteiro antes de tocar em código. A documentação detalhada está em `docs/`.

## O que é o Zync

Cliente **Google Drive para Linux** escrito em **Rust**, no estilo do Insync, com **File Stream** como no "Drive for desktop" oficial: o Drive aparece como uma pasta virtual (FUSE), os arquivos são baixados sob demanda com cache local, é possível escrever de volta e marcar pastas como "disponível offline". Várias contas, Shared Drives, integração com KDE (ícone na bandeja + janela de configurações). Interface em português, inglês e espanhol.

Produto da Sincro8 (mesma casa do Sentinnel). Autor/dono: Thiago Braga Marins Araujo.

## Regras obrigatórias

1. **Idioma.** Converse com o usuário **sempre em português do Brasil**. Documentação e mensagens de commit em pt-BR. A interface é **trilíngue: pt-BR (idioma-fonte), inglês e espanhol** (ADR 0007): todo texto de UI vem do catálogo e entra nos três idiomas no mesmo commit. Código (identificadores, comentários técnicos, logs) em inglês.
2. **Ordem das fases.** A Fase 0 (protótipo HTML + Tailwind em `docs/design/v1/`) precisa ser **aprovada pelo usuário antes** de qualquer código Rust. Veja `docs/05-roadmap.md`. Não pule fases nem misture entregas.
3. **Identidade visual.** Siga `docs/03-design-system.md`. Use só papéis semânticos (`--surface-*`, `--text-*`, `--accent-*`), nunca primitivos (`--gray-*`, `--lince-*`) direto. **Não** use o mascote lince nem o logo do Sentinnel; o Zync tem marca própria (placeholder descrito no design system).
4. **Login.** É sempre um botão único "Entrar com o Google" que abre o navegador (OAuth 2.0 PKCE com redirect loopback). Nunca peça e-mail/senha dentro do app.
5. **Segredos e dados pessoais.** O repositório é público: nada de e-mails, nomes ou capturas com contas reais (a demo usa `ana.souza@example.com` e `b.lima@example.org`). `client_id`/`client_secret` do OAuth e tokens nunca entram no repositório. Config em `~/.config/zync/config.toml`; tokens no Secret Service (KWallet) com fallback em arquivo 0600.
6. **Git.** Faça commits pequenos, em pt-BR, no imperativo ("Adiciona tela de contas ao protótipo"). Só faça commit/push quando o usuário pedir. Branch principal: `main`.
7. **Não invente escopo.** O que está fora da v1 (modo mirror, Dropbox/OneDrive, Windows/macOS) fica fora. Se achar que algo deveria mudar, proponha em uma frase e siga o plano.
8. **Verifique de verdade.** Cada fase tem critérios de aceite no roadmap. Rode os testes, abra o protótipo no navegador, monte o FUSE de verdade. Reporte falhas com a saída, não "deve funcionar".

## Mapa do repositório

```
AGENTS.md                 # este arquivo
CLAUDE.md                 # importa AGENTS.md (Claude Code)
AUTHORS                   # autoria
PRIVACY.md, TERMS.md      # política de privacidade e termos (en + pt-BR); mude junto com o que o app acessa ou guarda
README.md                 # para o usuário final, em inglês: instalação, uso, problemas
README.pt-BR.md           # o mesmo em português; mude os dois juntos
CHANGELOG.md, LICENSE     # versões; GPL-3.0-or-later (ADR 0015)
docs/
  README.md               # índice da documentação
  01-visao-e-escopo.md    # problema, público, escopo v1/v2, decisões
  02-arquitetura.md       # desenho técnico Rust (crates, FUSE, cache, sync, auth, D-Bus)
  03-design-system.md     # identidade visual herdada do Sentinnel v5 + mapeamento Tailwind
  04-prototipo.md         # especificação da Fase 0 (telas, estados, textos, aceite)
  05-roadmap.md           # fases M0..M7 com tarefas e critérios de aceite
  06-google-oauth.md      # como criar o OAuth Client, fluxo, armazenamento de tokens
  07-drive-api.md         # endpoints, campos, limites, upload resumable, changes, export
  08-convencoes.md        # convenções de código, testes, commits, logs
  adr/                    # registros de decisão (curtos)
  design/v2/              # desenho atual da janela: mockup navegável e tokens novos (ADR 0016)
  design/v1/              # Fase 0: protótipo HTML/Tailwind (histórico)
    index.html, theme.css, app.js  # protótipo navegável
    i18n.js               # textos da interface em pt-BR, en e es
    tokens.css            # tokens do Sentinnel v5 (não editar à mão)
    assets/fonts/         # Inter + JetBrains Mono (woff2)
    assets/brand/         # assinatura Sincro8; marca Zync placeholder
    reference/            # arte de grade do login, extraída do Sentinnel
Cargo.toml                # workspace (edição 2024, rust-version 1.99)
crates/
  zync-core/              # config, paths, i18n, fmt, retry, auth/, drive/ (M1); store/, cache/, sync/, account (M2); docs, mounts, changes e pins (M3); write, store/local, cache/staging, drive/upload, sync/upload (M4); dbus, transfers (M5)
  zync-cli/               # binário `zync`: login, ls (M1); pin, unpin, cache clear (M3); logout, accounts, status, pause, resume, open, config (M5)
  zync-fuse/              # DriveFs (FUSE, leitura e escrita desde a M4) e mount/desmontagem
  zync-daemon/            # lib + binário `zyncd`: contas, mounts, sincronização e o serviço D-Bus org.zync.Daemon1 (M5)
  zync-tray/              # bin `zync-tray`: bandeja (ksni) + janela Slint (ui/), cliente D-Bus do daemon (M6)
scripts/check.sh          # CI local: tema, ícones, i18n, fmt, clippy, testes
scripts/i18n.py           # extrai textos e atualiza/checa os catálogos
scripts/install.sh, uninstall.sh, rpm.sh, licenses.py  # instalação, pacote e avisos de terceiros (M7)
scripts/gen-theme.py, scripts/extract-icons.py  # gerados da janela (tokens, ícones)
.github/workflows/        # CI e build do RPM a cada tag v* (só no repositório público)
packaging/                # zync.service (M5); zync-tray.desktop, zync-open.desktop, zync-mime.xml, icons/ (M6)
i18n/                     # zync.pot, en.po, es.po: catálogos da janela, bandeja e CLI (scripts/i18n.py)
```

## Estado atual (atualize esta seção ao avançar)

| Fase | Estado | Observação |
|---|---|---|
| Documentação / handoff | concluída em 2026-11-07 | este conjunto de arquivos |
| Fase 0 — protótipo HTML/Tailwind | concluída em 2026-11-07 | aprovada pelo usuário; telas, capturas e idiomas (pt-BR, en, es) em `docs/design/v1/` |
| M1 — scaffold, auth e API básica | concluída em 2026-11-07 | aceite com a conta real: `zync login` pelo navegador, tokens no `kdewallet`, `zync ls` lista My Drive; `scripts/check.sh` verde |
| M2 — mount somente leitura | concluída em 2026-11-07 | verificada com a conta real pelo shell e pelo usuário (Dolphin, Okular) |
| M3 — sincronização, cache e Docs | concluída em 2026-11-08 | verificada com a conta real (ADR 0009); o usuário editou e renomeou no site e viu no mount |
| M4 — escrita | concluída em 2026-11-08 | verificada com a conta real (ADR 0010); o usuário conferiu Kate e Dolphin no próprio daemon |
| M5 — daemon D-Bus, CLI, systemd | concluída em 2026-11-08 | verificada (ADR 0011); o usuário instalou a unit, entrou pelo daemon e viu a pasta montar sozinha no login da sessão |
| M6 — tray e janela Slint | concluída em 2026-11-08 | verificada (ADR 0012); o usuário instalou o daemon e a bandeja novos e conferiu bandeja, janela, login, `.gdoc` no Dolphin e os três idiomas |
| M7 — hardening e empacotamento | em andamento | licença, avisos, install/uninstall, RPM, README e CHANGELOG feitos (ADR 0013); código aberto sob GPL-3.0-or-later (ADR 0015); rede e desempenho medidos (ADR 0014); falta o aceite numa VM Fedora limpa |

## Como a Fase 0 foi conduzida (referência)

1. Ler `docs/03-design-system.md` e `docs/04-prototipo.md`.
2. Criar `docs/design/v1/index.html`, `theme.css`, `app.js`, `README.md` conforme a especificação.
3. Servir com `python3 -m http.server 3219 --bind 127.0.0.1 --directory docs/design/v1` e abrir `http://127.0.0.1:3219/#login`.
4. Capturar as telas em escuro e claro em `docs/design/v1/screenshots/` e apresentar ao usuário.
5. Depois da aprovação, atualizar a tabela acima e seguir para M1 (feito em 2026-11-07).

## Ambiente de desenvolvimento conhecido

- Fedora 44, KDE Plasma (Wayland), Rust 1.99 (`cargo` ok), Python 3.14, Node 22, `fusermount3` 3.18.
- Sem `libfuse3-devel`, sem GTK dev: por isso `fuser` em modo Rust puro e `rusqlite` com `bundled`.
- `cargo` do Fedora sem rustup: `clippy` e `rustfmt` são pacotes à parte (`sudo dnf install clippy rustfmt`); o `rust-toolchain.toml` só vale com rustup.
- Secret Service da sessão: `ksecretd` (coleção `kdewallet`).
- Projeto irmão para referência visual: `~/Documentos/Projetos/sentinnel/docs/design/v5/` (tokens, componentes, screenshots). Não copie componentes do Sentinnel que não façam sentido aqui (mapa de ataques, trilha de verificação, etc.).

## Comandos úteis

```bash
# Protótipo
python3 -m http.server 3219 --bind 127.0.0.1 --directory docs/design/v1

# Rust (a partir de M1)
cargo build --workspace
cargo test --workspace
scripts/check.sh                                   # fmt + clippy + testes
cargo test -p zync-core -- --ignored               # usa o Secret Service real da sessão
cargo test -p zync-fuse -- --ignored               # mount FUSE real sob o $HOME, contra wiremock
ZYNC_TEST_KIO=1 cargo test -p zync-fuse -- --ignored  # inclui a lixeira pelo KIO (kioclient)
cargo run -p zync-cli -- login                     # precisa do OAuth client (docs/06-google-oauth.md)
cargo run -p zync-cli -- ls <email> [caminho]
RUST_LOG=zync=debug cargo run -p zync-cli -- ls <email>
cargo run -p zync-daemon
RUST_LOG=zync=debug cargo run -p zync-daemon
cargo test -p zync-daemon -- --ignored             # serviço D-Bus de ponta a ponta (dbus-daemon privado + mount real)

# Daemon pelo systemd (M5)
cargo build --release
install -Dm755 target/release/zyncd ~/.local/bin/zyncd
install -Dm755 target/release/zync ~/.local/bin/zync
install -Dm644 packaging/zync.service ~/.config/systemd/user/zync.service
systemctl --user daemon-reload && systemctl --user enable --now zync
journalctl --user -u zync -f
busctl --user introspect org.zync.Daemon1 /org/zync/Daemon1
ZYNC_DBUS_ADDRESS=<endereço> zyncd                 # num barramento privado (não ocupa o nome na sessão)

# Janela e bandeja (M6)
cargo run -p zync-tray                              # bandeja + janela (precisa do zyncd na sessão)
cargo run -p zync-tray -- --demo                    # dados fictícios do protótipo, sem daemon
cargo run -p zync-tray -- --snapshot <pasta>        # capturas das telas como as do protótipo
python3 scripts/i18n.py update                      # depois de mudar textos de interface
install -Dm755 target/release/zync-tray ~/.local/bin/zync-tray
install -Dm644 packaging/zync-tray.desktop ~/.local/share/applications/zync-tray.desktop
install -Dm644 packaging/zync-open.desktop ~/.local/share/applications/zync-open.desktop
install -Dm644 packaging/zync-mime.xml ~/.local/share/mime/packages/zync-mime.xml
cp -r packaging/icons/hicolor ~/.local/share/icons/
update-mime-database ~/.local/share/mime && update-desktop-database ~/.local/share/applications
gtk-update-icon-cache -f -t ~/.local/share/icons/hicolor && kbuildsycoca6   # ícone no lançador

# Instalação e pacote (M7)
scripts/install.sh                                  # instala em ~/.local e (re)inicia zyncd e bandeja
scripts/uninstall.sh [--purge]                      # remove; --purge apaga config, dados e tokens
scripts/rpm.sh                                      # RPM offline em target/rpmbuild/RPMS/
python3 scripts/licenses.py [arquivo]               # THIRD-PARTY-LICENSES.txt
cargo run --release -p zync-core --example download_bench -- <email> 128 cache   # mede leitura

# Desmontar um mount travado
fusermount3 -u "$HOME/Google Drive/<email>"
```
