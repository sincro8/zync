# ADR 0013 — Licença proprietária, avisos de terceiros e distribuição sem COPR

**Data:** 2026-11-08 · **Status:** substituída em parte pela ADR 0015 (licença do Zync, opção do Slint e COPR)

## Contexto
A M7 pede "licença definida" e empacotamento (spec RPM + COPR). O Zync usa o Slint, que é GPL-3.0, royalty-free com atribuição ou comercial, e cerca de 470 crates de terceiros. O usuário escolheu licença proprietária da Sincro8.

## Decisão
- **Licença do Zync:** proprietária, "todos os direitos reservados" (`LICENSE`, em português e inglês). Os crates usam `license-file` do workspace; nada é publicado no crates.io (`publish = false`).
- **Slint pela Royalty-free License 2.0.** A condição de atribuição é cumprida com o widget `AboutSlint` em Preferências › Sobre, aberta pelo menu da bandeja (cláusula 2a). A licença não permite sistemas embarcados nem expor as APIs do Slint, o que não é o caso do Zync.
- **Auditoria das dependências linkadas** (`cargo tree -e normal`, plataforma Linux): nenhuma GPL/LGPL. O resto é permissivo (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0, CC0, BSL). Uma exceção: `option-ext` (via `directories`) é MPL-2.0, usado sem modificação; o aviso diz onde está o código.
- **Avisos de terceiros:** `scripts/licenses.py` gera `THIRD-PARTY-LICENSES.txt` a partir dos pacotes (arquivos de licença de cada crate, iguais agrupados), mais as fontes Inter e JetBrains Mono (OFL 1.1) e os ícones Lucide (ISC). O arquivo vai em `/usr/share/licenses/zync/` (RPM) ou em `~/.local/share/zync/` (`scripts/install.sh`), e é o que "Licenças de terceiros" abre.
- **Sem COPR.** O COPR só aceita software livre. A distribuição é por um RPM binário construído localmente (`scripts/rpm.sh`, sem gerar o `.src.rpm`, que levaria o código): o código da árvore de trabalho e os crates vendorizados (`cargo vendor`) num tarball, e `rpmbuild` sem rede. A spec instala em `/usr` e:
  - aponta a unit do usuário para `/usr/bin/zyncd`;
  - liga a unit por padrão para todos os usuários (`80-zync.preset`). O preset só vale a partir do próximo login; na sessão já aberta, o `zyncd` sobe por ativação D-Bus (`/usr/share/dbus-1/services/org.zync.Daemon1.service`, `SystemdService=zync.service`) na primeira chamada da bandeja ou da CLI;
  - declara as bibliotecas que a janela carrega por `dlopen` (fontconfig, xkbcommon, Wayland, EGL), que o rpm não detecta.

  O AppImage, opcional no roadmap, fica para quando houver distribuição fora do Fedora.
- **Instalação sem root:** `scripts/install.sh` instala em `~/.local` (com a ativação D-Bus em `~/.local/share/dbus-1/services/`), atualiza os caches de MIME, menu e ícones, define o `zync-open.desktop` como padrão dos tipos `vnd.google-apps.*` e reinicia o `zyncd`, se ele já rodava. `scripts/uninstall.sh` desfaz; com `--purge`, que pergunta antes, apaga também configuração, dados, cache e tokens do cofre.

## Consequências
- O texto da `LICENSE` é um modelo; a Sincro8 deve revisá-lo juridicamente antes de distribuir.
- A spec e o changelog do RPM ficam sem URL e sem e-mail de contato até a Sincro8 definir os oficiais.
- Cada dependência nova precisa passar pela mesma checagem: `scripts/licenses.py` mostra a licença declarada de todas. Uma GPL/LGPL linkada exigiria trocar a dependência.
- Quem receber o RPM precisa do próprio cliente OAuth do Google (`docs/06-google-oauth.md`) enquanto o Zync não tiver um cliente publicado e verificado pelo Google.
