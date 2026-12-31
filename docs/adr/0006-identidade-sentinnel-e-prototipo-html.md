# ADR 0006 — Identidade visual do Sentinnel v5 e protótipo HTML antes do Rust

**Data:** 2026-11-07 · **Status:** aceita

## Contexto
A Sincro8 já tem um design system aprovado e validado em contraste (Sentinnel v5: paleta Noite/Neve/Lince, Inter + JetBrains Mono, regras de componente). O autor quer aprovar a interface antes de investir em Slint.

## Decisão
- O Zync adota os tokens e as regras de componente do Sentinnel v5 (cópia de `tokens.css` em `docs/design/v1/`), sem o mascote lince e sem o logo do Sentinnel; marca própria (placeholder até o logo definitivo).
- A Fase 0 é um protótipo navegável em HTML + Tailwind v4 (CDN, sem build) com todas as telas e estados; só depois da aprovação começa o código Rust.
- A janela Slint (M6) implementa o protótipo aprovado, tela a tela.

## Consequências
- Consistência entre produtos Sincro8 e menos decisões de design do zero.
- Iteração visual barata (HTML) antes do custo de Slint.
- Qualquer mudança no design system do Sentinnel precisa ser propagada manualmente (`tokens.css` é cópia).
