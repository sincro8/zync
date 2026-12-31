# 01 — Visão e escopo

## O problema

Não existe cliente oficial do Google Drive para Linux. As alternativas são:
- **Insync**: pago, fechado, bom, mas sem controle do usuário.
- **rclone mount**: genérico, sem integração desktop, sem tray, sem fluxo de login amigável, cache por configuração manual.
- **GNOME Online Accounts / KIO gdrive**: lentos, sem cache sério, sem escrita confiável.

## O que o Zync é

Um cliente nativo para Linux (foco inicial: Fedora + KDE Plasma/Wayland), em Rust, que reproduz a experiência do "Google Drive for desktop" em modo **stream**:

- O Drive aparece em `~/Google Drive/<e-mail>/` com `My Drive/`, `Shared drives/` e `Shared with me/`.
- Nada é baixado até ser aberto. Ao abrir, só os trechos lidos são baixados (chunks de 4 MiB) e ficam em cache local com limite de tamanho.
- Escrever, criar, mover, renomear e apagar funcionam e vão para o Drive em segundo plano, com upload resumable.
- Pastas podem ser marcadas como **disponível offline**: baixam inteiras e nunca saem do cache.
- Google Docs/Sheets/Slides aparecem como atalhos `.gdoc/.gsheet/.gslides` que abrem no navegador; opcionalmente, exportados como `.docx/.xlsx/.pptx` somente leitura.
- Login como no Insync: um botão "Entrar com o Google", o navegador abre, o usuário loga, o app segue.
- Várias contas, cada uma com sua pasta, cache e estado.
- Ícone na bandeja (StatusNotifierItem) e janela de configurações com contas, atividade, pastas offline e preferências.
- Interface em português (Brasil), inglês e espanhol, seguindo o idioma do sistema.

## Público

- Primeiro: o próprio autor (Fedora 44, KDE, Wayland), usuário Insync migrando.
- Depois: usuários Linux desktop que querem o Drive como pasta sem baixar tudo.

## Escopo da v1

**Entra:**
- File Stream (FUSE) leitura/escrita, cache com eviction, pin offline.
- Várias contas Google; Shared drives; Shared with me (somente leitura na v1).
- Google Docs como atalho + export opcional.
- Daemon em segundo plano (systemd --user), CLI, tray KDE, janela de configurações (Slint).
- Lixeira por padrão ao apagar (configurável para exclusão permanente).
- Detecção de conflito com cópia `(conflicted copy AAAA-MM-DD)`.
- Interface em pt-BR, en e es (idioma do sistema ou escolhido em Preferências).

**Fica de fora (v2+):**
- Modo **mirror** (pasta real sincronizada em duas vias, estilo Insync "sync").
- Outros provedores (Dropbox, OneDrive).
- Windows/macOS.
- Edição de Google Docs via export/import (export é somente leitura na v1).
- Plugin de emblemas no Dolphin (desejável, mas depois do M6).
- Flatpak (FUSE e sandbox não combinam bem; distribuir como RPM/COPR e script).
- Idiomas além de pt-BR, en e es (entram como novos catálogos).

## Decisões tomadas (2026-11-07)

| # | Decisão | Alternativas consideradas | Motivo |
|---|---|---|---|
| 1 | Rust | Go, Python | pedido do autor; FUSE + performance + binário único |
| 2 | v1 só stream | stream + mirror | mirror exige engine de reconciliação própria; stream resolve o caso principal |
| 3 | `fuser` (Rust puro) | libfuse via FFI | sem dependência de `fuse3-devel`; monta via `fusermount3` |
| 4 | UI: tray `ksni` + janela Slint | egui, Tauri, GTK4, Qt | ksni é nativo KDE e usa zbus/tokio; Slint é Rust puro, declarativo, sem deps de sistema |
| 5 | IPC via D-Bus (`zbus`) | socket Unix + JSON | nativo no desktop, mesma stack do tray, permite integração futura com Dolphin |
| 6 | Login estilo Insync (botão único + navegador) | webview embutido | mais simples, mais seguro, igual ao Insync e ao cliente oficial |
| 7 | Docs como atalho + export opcional | só atalho; só export | atalho é o padrão do cliente oficial; export cobre quem quer abrir no LibreOffice |
| 8 | Identidade visual do Sentinnel v5 | identidade nova | consistência entre produtos Sincro8; tokens já validados em contraste |
| 9 | Protótipo HTML/Tailwind antes do Rust | ir direto para Slint | o autor quer aprovar a UI primeiro; mais barato iterar em HTML |
| 10 | Tokens no Secret Service com fallback arquivo | só arquivo | KWallet (Plasma 6) expõe `org.freedesktop.secrets`; fallback para ambientes sem cofre |
| 11 | Interface em pt-BR, en e es desde a v1 | só pt-BR na v1 | pedido do autor; ver ADR 0007 |

Os ADRs em `adr/` registram as decisões mais estruturais em detalhe.

## Métricas de sucesso da v1

- Abrir um PDF de 200 MB no Okular e ler as 3 primeiras páginas baixa menos de 12 MB.
- Mudança feita no site aparece no mount em até 30 s.
- Salvar um arquivo no Kate dentro do mount gera nova versão no Drive em até 10 s após o fechamento.
- Com a rede desligada, pastas pinadas continuam legíveis e o restante retorna erro claro (`EIO`/`ENETDOWN`), sem travar o Dolphin.
- Reiniciar a sessão: daemon sobe pelo systemd, tray aparece, mounts voltam, fila de upload pendente retoma.
