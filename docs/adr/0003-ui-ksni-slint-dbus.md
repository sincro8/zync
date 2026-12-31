# ADR 0003 — Tray `ksni`, janela Slint, IPC por D-Bus

**Data:** 2026-11-07 · **Status:** aceita

## Contexto
Alvo inicial é KDE Plasma em Wayland. Opções de UI em Rust: egui, Slint, Tauri (webview), GTK4 (gtk-rs), Qt (cxx-qt). Para IPC entre daemon e UI: socket Unix com JSON ou D-Bus.

## Decisão
- Ícone na bandeja com `ksni` (StatusNotifierItem, o protocolo nativo do Plasma), que já usa `zbus` e `tokio`.
- Janela de configurações em **Slint** (Rust puro, declarativo, bom em Wayland, sem dependências de sistema), implementando o protótipo HTML aprovado.
- IPC por **D-Bus na sessão** (`zbus`), interface `org.zync.Daemon1`.

## Consequências
- Uma única stack async (tokio + zbus) para daemon, tray e CLI.
- D-Bus abre caminho para integração futura com Dolphin (emblemas) e notificações.
- Slint exige recriar os componentes do design system em `.slint`; o protótipo HTML serve de especificação visual.
- Tauri foi descartado para não puxar webkit2gtk e stack JS; GTK4 por exigir headers e destoar do KDE; egui por visual mais rústico.
