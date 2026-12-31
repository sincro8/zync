# Changelog

As mudanças de cada versão do Zync. Formato baseado no [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/); versões no [SemVer](https://semver.org/lang/pt-BR/).

## [0.1.0-alpha.3] — 2026-12-30

### Mudado
- Janela redesenhada: a tela **Início** diz como está a sincronização e mostra quanto do Drive ocupa este computador; Atividade, Offline, Preferências e login mais limpos e em linguagem comum.

### Corrigido
- `scripts/install.sh` não avisa mais que falta um cofre de senhas quando ele existe.

## [0.1.0-alpha.2] — 2026-12-30

### Adicionado
- O login lembra de marcar a permissão do Google Drive na tela do Google, na janela e na CLI.
- Conta com acesso expirado: link para as instruções de como evitar o login toda semana.

### Corrigido
- Remover uma conta agora também revoga o acesso do Zync no Google.

## [0.1.0-alpha.1] — 2026-12-30

Primeira versão pública, para testes.

### Adicionado
- Login com o Google pelo navegador (OAuth 2.0 com PKCE e redirect loopback), com os tokens no cofre do sistema (Secret Service) ou num arquivo 0600.
- O Drive como pasta (FUSE), uma por conta, em `~/Google Drive/<email>`: My Drive, Shared drives e Shared with me, com download sob demanda e cache local com limite.
- Mudanças do Drive aplicadas de forma incremental; pastas offline, mantidas inteiras no disco.
- Google Docs, Sheets, Slides, Desenhos e Formulários como atalhos (`.gdoc` e afins) ou exportados para Office.
- Escrita: criar, editar, renomear, mover e apagar pela pasta, com fila persistente de envio, upload retomável, cópia de conflito e lixeira do KDE.
- Daemon `zyncd` com interface D-Bus `org.zync.Daemon1` e unit do systemd para a sessão, iniciado também por ativação D-Bus quando a bandeja ou a CLI o chamam; várias contas; pausar e retomar.
- CLI `zync`: `login`, `logout`, `accounts`, `status`, `pause`, `resume`, `pin`, `unpin`, `open`, `config`, `cache clear`, `ls`.
- Bandeja com quatro estados e janela de preferências: contas, atividade, pastas offline e preferências, com primeira configuração depois do login.
- Notificações de conflito e erro.
- Abrir `.gdoc` e afins pelo gerenciador de arquivos (tipo MIME e `zync open`).
- Interface em português, inglês e espanhol, com troca ao vivo.
- Instalação pelo usuário (`scripts/install.sh`, `scripts/uninstall.sh`) e pacote RPM (`scripts/rpm.sh`).

### Licença
- Código aberto sob a GNU GPL, versão 3 ou posterior (`GPL-3.0-or-later`).

### Robustez
- A bandeja iniciada com a sessão (`--hidden`) não aparece mais na barra de tarefas no Wayland: sobra só o ícone, e a janela abre normalmente pelo ícone ou pelo menu.
- Sem rede, as operações que precisam do Drive falham em segundos: o cliente fica em modo offline, com uma tentativa curta por chamada, e a renovação do token não se repete em fila.
