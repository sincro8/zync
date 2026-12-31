# Zync — proposta visual v2

**Status: aprovada em 2026-12-31** e levada para a janela (ADR 0016). Dados fictícios, textos só em português.

Abra o `index.html` no navegador (não precisa de servidor nem de rede). Os botões abaixo da janela trocam o estado e o tema. Rotas: `#inicio`, `#atividade`, `#offline`, `#ajustes`, `#login`. Capturas em `screenshots/`.

## O que muda em relação à v1

- **Início** no lugar de Contas: o estado da sincronização vira o título, num campo de cor que muda com ele.
- **A grade é um gráfico:** as células acesas são a parte do Drive que está neste computador. Reaproveita a arte do login da v1.
- Listas sem caixas, um título por tela, sem caminhos em fonte de código, textos do dia a dia.
- Login mostra a caixa que precisa ser marcada na página do Google.

## Diferenças na janela

Veja a ADR 0016: o limite do cache não inclui as pastas offline, o limite é um campo e não um controle deslizante, e "Na fila" mostra só a quantidade.
