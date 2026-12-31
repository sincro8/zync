# Zync — protótipo v1 (Fase 0)

**Status: aprovado em 2026-11-07.** Todas as telas da especificação (`../../04-prototipo.md`) estão navegáveis, nos temas escuro e claro, em português, inglês e espanhol, com dados fictícios. Capturas em `screenshots/`.

## Abrir

```bash
python3 -m http.server 3219 --bind 127.0.0.1 --directory docs/design/v1
# http://127.0.0.1:3219/#login
```

Precisa ser servido por HTTP (o `app.js` busca o `theme.css` e o entrega ao Tailwind do navegador); abrir o `index.html` direto do disco não funciona. O Tailwind vem do CDN (`@tailwindcss/browser@4.1.13`), então o primeiro carregamento precisa de rede.

## Arquivos

| Arquivo | Origem / estado |
|---|---|
| `index.html` | shell: aplica o tema salvo antes da pintura, carrega `tokens.css`, Tailwind e `app.js` |
| `theme.css` | `@theme` do Tailwind (só papéis semânticos), `@font-face`, classes de componente, arte do login |
| `i18n.js` | catálogos de texto pt-BR (fonte), en e es, com as mesmas chaves; nomes de idioma em `LANGS` |
| `app.js` | rotas por hash, estado da demo, telas, login simulado, diálogos, menus, toasts; `t` = catálogo do idioma ativo |
| `tokens.css` | cópia fiel de `sentinnel/docs/design/v5/tokens.css` (2026-10-30). Não editar à mão. |
| `assets/fonts/` | Inter e JetBrains Mono (woff2, latin, peso variável) + licenças, copiados do Sentinnel |
| `assets/brand/sincro8-dark.svg`, `sincro8-light.svg` | assinatura Sincro8 do rodapé do login |
| `assets/brand/zync-mark.svg` | **placeholder** da marca: tile Noite, "Z" Lince, corte diagonal Neve |
| `assets/brand/google-g.svg` | "G" do Google do botão de login (cores fixas da marca Google, fora do `app.js`) |
| `reference/` | arte do login, só para consulta |
| `screenshots/` | 22 capturas do checklist (1280 px): 16 em pt-BR nos dois temas e 6 em en/es |

## Rotas

`#login` · `#onboarding` · `#accounts` · `#activity` · `#offline` · `#settings` · `#tray`

O rodapé da página (fora da janela) tem atalhos para cada rota e botões **Estados de revisão** para forçar estados: login (ocioso, aguardando, erro, concluído), contas (vazio, estados da 2ª conta, diálogo remover), atividade (vazio, toasts), offline (vazio, diálogo adicionar), preferências (exclusão permanente). "Restaurar dados" volta a demo ao início.

## Idiomas

pt-BR, en e es (`../../adr/0007-interface-em-tres-idiomas.md`). O padrão segue o idioma do navegador (pt* → pt-BR, es* → es, en* → en, outro → en); dá para fixar no seletor do login ou em Preferências › Sistema › Idioma. A escolha fica em `localStorage` (`zync.lang`). Tamanhos, percentuais e horários seguem o idioma (`38,2 GB` / `38.2 GB`, `62 %` em espanhol, `2:31 PM` em inglês). Se faltar alguma chave em en ou es, o console mostra `[zync] i18n: … is missing …`.

Para revisar em outro idioma sem mexer no navegador: escolha o idioma no seletor do login e navegue pelas rotas.

## Decisões tomadas na implementação

- A segunda linha do card de conta empilha caminho e modo Docs, para o caminho de montagem não ser cortado.
- No diálogo "Adicionar pasta offline", pastas que já estão na lista (Projetos, Financeiro, Marketing/2026) aparecem marcadas e desabilitadas ("já offline"); a seleção nova de exemplo é `Comercial` (1,3 GB), que dá o "Vai ocupar cerca de 1,3 GB" da especificação.
- O cache por conta soma o total da demo (5,6 GB + 1,2 GB = 6,8 GB); por isso o diálogo de remover mostra 5,6 GB para `ana.souza@example.com`.
- O menu ⋯ da conta ganhou "Google Docs: usar …", porque Preferências diz que o modo pode ser alterado por conta em Contas › ⋯.
- No erro do login, "Tentar novamente" fica dentro do callout e substitui o botão principal.

## Placeholders e pendências

- Logo do Zync é provisório; o definitivo virá do brand book da Sincro8.
- Ícones da bandeja são provisórios (desenho final em `packaging/icons/` na M6).
- Dados são fictícios (contas, transferências, tamanhos). Ações de sistema (abrir pasta, seletor de pastas, logs) só mostram um toast.
- O fluxo de login é simulado por temporizador (3 s até "conectado").
