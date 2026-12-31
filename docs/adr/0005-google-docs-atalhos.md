# ADR 0005 — Google Docs como atalhos, com export opcional

**Data:** 2026-11-07 · **Status:** aceita

## Contexto
Docs, Sheets e Slides não têm bytes; só existem no navegador. O cliente oficial cria atalhos `.gdoc`; o Insync exporta para formatos Office editáveis e converte de volta (com perdas).

## Decisão
Padrão: atalhos `.gdoc/.gsheet/.gslides` (JSON com `url`), abertos por `zync open` → `xdg-open`, registrados como tipo MIME no desktop. Opção por conta: exportar como `.docx/.xlsx/.pptx` **somente leitura** (via `files.export`, limite de 10 MB).

## Consequências
- Comportamento igual ao cliente oficial por padrão; sem conversões destrutivas.
- Quem quer abrir no LibreOffice tem o modo export; edição continua no navegador.
- Tamanho do export só é conhecido após o primeiro export; a v1 reporta 0 até lá e atualiza o inode.
