# ADR 0015 — Código aberto sob a GPL-3.0-or-later

**Data:** 2026-12-30 · **Status:** aceita · Substitui em parte a ADR 0013

## Contexto
O dono do projeto decidiu liberar o Zync como software livre. As opções avaliadas foram Apache-2.0, que permite versões fechadas feitas por terceiros, e GPL-3.0, que exige que quem distribui uma versão entregue também o código.

## Decisão
- **Licença:** `GPL-3.0-or-later`, com copyright da Sincro8. O texto oficial está em `LICENSE`, e os crates declaram `license` no workspace.
- **Marcas:** os nomes e logotipos Zync e Sincro8 ficam fora da licença; o README avisa.
- **Slint pela opção GPL-3.0**, e não mais pela Royalty-free License 2.0, para que o binário inteiro possa ser redistribuído sob a GPL. O selo `AboutSlint` deixa de ser obrigatório e saiu do Sobre na `alpha.3`; o crédito continua em Licenças de terceiros e no README.
- **Dados de demonstração fictícios:** a demo e as capturas não usam contas reais.
- **Repositório público separado:** o público nasce de uma cópia limpa, com commit inicial único. O repositório original, com o histórico completo, continua privado, porque o histórico tem dados pessoais.

## Consequências
- O Slint é `GPL-3.0-only`: os binários, como um todo, são distribuídos sob a GPL-3.0, embora o código do Zync aceite versões posteriores.
- Dependências novas precisam ser compatíveis com a GPL-3.0.
- Contribuições externas pertencem aos seus autores. Relicenciar o projeto, ou vender uma versão fechada, passa a depender da autorização deles.
- O COPR deixa de estar vetado pela licença; configurá-lo é um passo futuro.
- Cada pessoa ainda precisa do próprio cliente OAuth do Google (`docs/06-google-oauth.md`).
