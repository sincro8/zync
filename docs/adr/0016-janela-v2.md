# ADR 0016 — Janela v2: situação primeiro

**Data:** 2026-12-31 · **Status:** aceita · Substitui o visual da janela da ADR 0012 e do protótipo v1

## Contexto
O usuário achou a janela sem graça. Tudo tinha o mesmo peso (caixas iguais), a situação da sincronização ficava num selo no canto e nada mostrava o diferencial do Zync: o Drive inteiro ocupando pouco disco. A proposta em `docs/design/v2/` foi aprovada em 2026-12-31.

## Decisão
- **Início** no lugar de Contas (rota `home`; `--show accounts` continua valendo). O título diz a situação, e a cor do topo muda com ela: em dia, sincronizando, pausado, sem internet, login vencido, erro ou parado. Com mais de uma situação, vale a pior (`model::hero_state`).
- **A grade de 160 células é um gráfico:** pastas offline, arquivos abertos há pouco e o que está só no Drive (`model::Split`). O total é o `usageInDrive` do Google, pelo método D-Bus novo `DriveUsage`; com um daemon antigo, cai para a cota usada. Itens compartilhados ocupam disco sem contar na cota, então o total nunca é menor do que o que está no disco.
- **As pastas offline não contam no limite do cache.** O mockup somava as duas; a tela Offline mostra o limite só para os arquivos abertos.
- **Listas sem caixas e frases comuns** ("Baixando de Meu Drive › Projetos"). As pastas do topo aparecem traduzidas na janela, mas continuam `My Drive` e afins no disco.
- **Cores novas** (`--hero-*`) em `docs/design/v2/tokens.css`; o `gen-theme.py` junta com os tokens do Sentinnel, que não mudam.
- **Fora, por enquanto:** o controle deslizante do limite (o campo vai de 1 a 2.000 GB) e a lista de arquivos na fila (o daemon só informa a quantidade).

## Consequências
- O `docs/04-prototipo.md` e o `docs/design/v1/` ficam como histórico da primeira versão.
- As capturas em `docs/design/slint/screenshots/` são comparadas com `docs/design/v2/`.
