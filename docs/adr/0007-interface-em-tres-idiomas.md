# ADR 0007 — Interface em português, inglês e espanhol

**Data:** 2026-11-07 · **Status:** aceita

## Contexto
O autor precisa do Zync em português (Brasil), inglês e espanhol já na v1. A documentação original previa só pt-BR, com os textos centralizados "para facilitar i18n futura".

## Decisão
- A v1 sai com três idiomas de interface: **pt-BR** (idioma-fonte), **en** (inglês americano) e **es** (espanhol neutro da América Latina, tratamento "tú").
- O idioma segue o sistema por padrão (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`, nessa ordem): `pt*` → pt-BR, `es*` → es, `en*` → en; qualquer outro → en. O usuário pode fixar o idioma em Preferências › Sistema e na tela de login (`language = "system" | "pt-BR" | "en" | "es"` no `config.toml`).
- Números, tamanhos e horários seguem o idioma escolhido (`38,2 GB` / `38.2 GB`; `14:31` / `2:31 PM`).
- Todo texto visível vem de catálogo; nenhuma string de UI fica fixa no código. O daemon não gera texto de interface: sinais e erros D-Bus levam códigos estáveis e parâmetros, e quem exibe (janela, bandeja, CLI) traduz.
- Não se traduz: nomes de pastas dentro do mount (`My Drive`, `Shared drives`, `Shared with me`), para os caminhos não mudarem com o idioma; logs; nomes D-Bus; dados do usuário.
- Mecanismo: catálogos gettext com o texto pt-BR como `msgid` (`i18n/en.po`, `i18n/es.po`); `@tr()` na janela Slint com traduções embutidas no binário; os mesmos catálogos no Rust (menu da bandeja, notificações, CLI). APIs exatas confirmadas na M6. No protótipo, os catálogos ficam em `docs/design/v1/i18n.js`.

## Consequências
- O protótipo da Fase 0 ganha seletor de idioma e capturas em en/es antes da aprovação.
- Layouts não podem depender do comprimento do texto em pt-BR: o espanhol costuma ser 15–30% mais longo.
- String nova ou alterada entra nos três idiomas no mesmo commit; o protótipo avisa no console quando falta chave.
- Idiomas além desses três entram depois da v1, só como novos catálogos.
