# 04 — Fase 0: protótipo HTML + Tailwind

Objetivo: aprovar a interface do Zync antes de escrever Rust. O protótipo é navegável, com dados fictícios e estados simulados, e segue `03-design-system.md`. Vive em `docs/design/v1/`.

## Arquivos

```
docs/design/v1/
  index.html      # shell: <html lang="pt-BR" data-theme="dark">, carrega tokens.css, theme.css, Tailwind CDN, i18n.js, app.js
  i18n.js         # catálogos de texto pt-BR, en e es (mesmas chaves; pt-BR é a fonte)
  tokens.css      # já existe (cópia do Sentinnel v5; não editar)
  theme.css       # @import "tailwindcss" + @theme (ver 03) + @font-face + classes de componente (.type-*, .btn, .badge, .meter…) + arte do login
  app.js          # rotas por hash, estado da demo, render das telas, toggle de tema, simulação do login, diálogos, toasts
  assets/fonts/   # já existe
  assets/brand/   # sincro8-*.svg já existem; criar zync-mark.svg
  reference/      # já existe (arte do login)
  screenshots/    # capturas geradas na verificação
  README.md       # como abrir, o que é placeholder, status
```

Tailwind v4: `<script src="https://cdn.jsdelivr.net/npm/@tailwindcss/browser@4"></script>` e o `theme.css` carregado como `<style type="text/tailwindcss">` (ou `<link>` com `type="text/tailwindcss"`). Sem npm. Vanilla JS, sem framework. Textos em `i18n.js` (`MESSAGES['pt-BR' | 'en' | 'es']`, mesmas chaves); o `app.js` usa `t` = catálogo do idioma ativo e avisa no console se faltar chave.

Abrir: `python3 -m http.server 3219 --bind 127.0.0.1 --directory docs/design/v1` → `http://127.0.0.1:3219/#login`.

## Moldura: a janela do app

A página mostra a **janela do Zync** centralizada sobre `bg-canvas`, para ler como aplicativo desktop:

- 960×640 px, raio 14, borda `border-subtle`, sombra `--shadow-overlay`, fundo `surface-default`.
- **Barra superior (48px):** marca (tile + "zync") à esquerda; título da tela ao centro-esquerda em title-sm; à direita: botão de ícone "Tema" (sol/lua) e botão de ícone "Fechar" (decorativo).
- **Trilho esquerdo (200px, `bg-subtle`, borda direita `border-subtle`):** itens de 40px com ícone 20px + rótulo: **Contas**, **Atividade**, **Offline**, **Preferências**. Item ativo com `accent-subtle`, texto `accent-text` e marca lateral de 3px. Rodapé do trilho: badge de estado global ("Sincronizado" / "Sincronizando" / "Pausado") e versão "v0.1".
- **Conteúdo:** rolagem própria, padding 24px, cabeçalho de página (title + descrição body secundária) e cards.
- **Rodapé da página (fora da janela):** `zync / Sincro8 · protótipo v0.1 · dados fictícios`, e links de atalho para cada rota (ajudam na revisão): Login · Onboarding · Contas · Atividade · Offline · Preferências · Bandeja.

As telas `#login` e `#onboarding` **não** mostram o trilho (são anteriores à primeira conta). `#tray` mostra a bandeja fora da janela.

## Dados fictícios (estado da demo em `app.js`)

```js
accounts: [
  { email: 'ana.souza@example.com', name: 'Ana Souza', initials: 'AS', state: 'synced',
    quotaUsed: 38.2e9, quotaTotal: 100e9, mount: '~/Google Drive/ana.souza@example.com', docsMode: 'shortcut' },
  { email: 'b.lima@example.org', name: 'Bruno L.', initials: 'BL', state: 'syncing',
    quotaUsed: 13.9e9, quotaTotal: 15e9, mount: '~/Google Drive/b.lima@example.org', docsMode: 'export' },
]
transfers: [
  { dir: 'down', name: 'Apresentacao-Q4.pdf', path: 'My Drive/Sincro8/Comercial', size: 48.2e6, done: 0.62, speed: 4.1e6 },
  { dir: 'up',   name: 'relatorio-final.docx', path: 'My Drive/Projetos/Zync', size: 2.3e6, done: 0.35, speed: 0.9e6 },
  { dir: 'down', name: 'IMG_2041.jpg', path: 'Shared drives/Marketing/Fotos', size: 6.8e6, done: 0.08, speed: 2.2e6 },
]
queueCount: 12
recent: [
  { time: '14:31', name: 'Orcamento 2027.xlsx', action: 'Enviado', state: 'ok' },
  { time: '14:28', name: 'notas.md', action: 'Movido', state: 'ok' },
  { time: '14:19', name: 'Relatório.docx', action: 'Conflito', state: 'warning' },
  { time: '14:02', name: 'old-backup.zip', action: 'Lixeira', state: 'ok' },
  { time: '13:47', name: 'Contrato-v3.pdf', action: 'Baixado', state: 'ok' },
]
pins: [
  { path: 'My Drive/Projetos', size: 2.4e9, state: 'ready' },
  { path: 'My Drive/Sincro8/Financeiro', size: 1.1e9, state: 'ready' },
  { path: 'Shared drives/Marketing/2026', size: 0.6e9, state: 'downloading', progress: 0.62 },
]
cache: { used: 6.8e9, limit: 10e9, pinned: 4.1e9 }
settings: { cacheLimitGib: 10, pollInterval: 30, docsMode: 'shortcut', deleteMode: 'trash', autostart: true, notifications: true, theme: 'system', pauseOnMetered: true }
```

Formatação no idioma ativo: `38,2 GB` (pt-BR, es) / `38.2 GB` (en), velocidades `4,1 MB/s`, percentuais `62%` / `62 %`, horários `14:31` / `2:31 PM`.

## Idiomas

pt-BR, en e es (ADR 0007). O padrão segue o navegador (`navigator.languages`: pt* → pt-BR, es* → es, en* → en, outro → en) e pode ser fixado:
- no login, num select compacto à esquerda do botão de tema (ícone de idiomas + nome do idioma);
- em Preferências › Sistema › Idioma: Igual ao sistema · Português (Brasil) · English · Español.

A escolha persiste em `localStorage` (`zync.lang`). Nomes de pasta do Drive (`My Drive`, `Shared drives`) e dados fictícios (nomes de arquivo, pessoas) não são traduzidos.

## Telas

### `#login` — Conectar o Google Drive
Layout dividido (como o login do Sentinnel), ocupando a janela inteira:

**Painel esquerdo (`bg-subtle`, 52%):** marca no topo; arte de grade no meio (ver `reference/login-art.md`, adaptada: centro mais à esquerda, grade 16×10); embaixo, título headline "Seu Drive, como uma pasta." e três linhas com ícone em `accent-text`:
- **Stream** — os arquivos aparecem na hora e baixam só quando você abre.
- **Offline** — marque pastas para tê-las sempre no disco.
- **Seguro** — o login é no navegador; as credenciais ficam no cofre do sistema.
Rodapé: assinatura Sincro8 (24px) + botão de ícone "Pausar animação" + texto "Protótipo · dados fictícios".

**Painel direito:** controles no topo à direita (idioma e tema). Centro (largura 380px):
- h1 title "Conectar o Google Drive"
- lead body secundária: "Entre com a conta Google que você quer montar como pasta."
- botão primário `lg block` **"Entrar com o Google"** com o ícone do G colorido em um tile branco 20px à esquerda do texto.
- `login-safety` com cadeado: "O login acontece no navegador. O Zync nunca vê sua senha e só pede acesso ao Drive."
- link discreto: "Problemas com o navegador? Copiar o link de login"

**Estados (simulados em `app.js`, com botões de revisão no rodapé da página para forçar cada um):**
1. `idle` — acima.
2. `waiting` — ao clicar: o botão vira `aria-busy` com spinner e texto "Aguardando o navegador…"; abaixo, callout `info`: "Conclua o login na aba que abrimos no seu navegador." com contador regressivo "4:59"; botões secundários "Abrir o navegador de novo" e "Copiar link"; botão discreto "Cancelar". Na demo, após 3 s vai para `done`.
3. `error` — callout `danger`: título "Login cancelado no navegador", texto "Nenhuma permissão foi concedida. Tente de novo quando quiser.", botão "Tentar novamente".
4. `done` — toast de sucesso "Conta conectada" e navegação para `#onboarding`.

### `#onboarding` — Primeira configuração
Sem trilho. Cabeçalho: title "Quase lá" + "Escolha onde o Drive aparece e como tratar os Google Docs. Dá para mudar depois em Preferências."

Card **Conta conectada:** avatar 40px com iniciais, nome em title-sm, e-mail em body-sm mono secundária, badge `success` "Conectada"; medidor "Espaço usado · 38,2 GB de 100 GB" (38%).

Card **Pasta de montagem:** campo (mono) `~/Google Drive/ana.souza@example.com` + botão secundário "Escolher…"; ajuda: "Os arquivos aparecem aqui sem ocupar espaço até serem abertos."

Card **Google Docs, Sheets e Slides:** segmentado **Atalhos** · **Exportar Office**; texto de ajuda muda com a opção: "Atalhos `.gdoc` abrem no navegador. É o comportamento do cliente oficial." / "Exporta `.docx/.xlsx/.pptx` somente leitura. Edite no navegador."

Card **Sistema:** switch "Iniciar o Zync com a sessão" (ligado).

Rodapé fixo do conteúdo: botão discreto "Voltar" e botão primário **"Concluir"** → `#accounts` com toast "Drive montado em ~/Google Drive/…".

### `#accounts` — Contas
Cabeçalho: "Contas" + "Cada conta vira uma pasta própria com cache e estado independentes." + botão primário à direita "Adicionar conta" (→ `#login`).

Lista de cards, um por conta:
- linha 1: avatar 32px, e-mail (title-sm) e nome (body-sm secundária); badge de estado à direita: `Sincronizado` (success), `Sincronizando` (info, com spinner pequeno), `Pausado` (neutral), `Offline` (warning), `Erro` (danger), `Reautenticar` (danger).
- linha 2: medidor "38,2 GB de 100 GB" (warning quando ≥ 90%: a segunda conta mostra 13,9 de 15 → âmbar + nota "Quase cheia").
- linha 3: caminho de montagem em mono-sm + "Docs: Atalhos".
- ações: secundários "Abrir pasta", "Pausar"/"Retomar"; botão de ícone ⋯ com menu: "Reautenticar", "Limpar cache", "Remover…".

Diálogo **Remover conta** (480px): título "Remover ana.souza@example.com?", texto "A pasta é desmontada e o cache local (6,8 GB) é apagado. Nada muda no seu Google Drive.", botões "Cancelar" (foco inicial) e destrutivo "Remover conta".

Estado vazio (quando não há contas, acessível pelo rodapé de revisão): ícone de nuvem, "Nenhuma conta conectada", "Conecte uma conta Google para montar o Drive como pasta.", botão primário "Entrar com o Google".

### `#activity` — Atividade
Cabeçalho: "Atividade" + "O que está sendo transferido agora e o que aconteceu recentemente." + segmentado de conta: Todas · ana.souza@… · b.lima@…

Card **Em andamento** (meta no cabeçalho: "3 transferências · fila: 12"): linhas de 56px: ícone de direção (↓ `info-text` / ↑ `accent-text`), nome (body 500) + caminho (mono-sm terciária), tamanho e velocidade à direita (mono-sm), medidor de 4px abaixo. Botão discreto "Pausar tudo" no rodapé.

Callout `danger` entre os cards (demonstração): "**b.lima@example.org** está sem espaço: `backup-2026.tar` (4,2 GB) não pôde ser enviado." + botão "Tentar novamente" + link "Gerenciar armazenamento".

Card **Recentes**: tabela Horário (mono) · Arquivo · Ação (badge: Enviado/Baixado/Movido success, Lixeira neutral, Conflito warning) · Conta. Linha "Conflito" com `is-pending` (barra âmbar à esquerda) e texto auxiliar "Salvamos `Relatório (conflicted copy 2026-11-07).docx`".

Estado vazio: ícone check em círculo, "Tudo sincronizado", "Nenhuma transferência pendente.".

### `#offline` — Pastas offline
Cabeçalho: "Pastas offline" + "Pastas marcadas aqui ficam inteiras no disco e nunca saem do cache." + botão primário "Adicionar pasta…".

Card **Uso do disco:** dois medidores: "Offline · 4,1 GB" (success) e "Cache · 6,8 GB de 10 GB" (accent); nota "O limite do cache está em Preferências."

Card **Pastas** (lista): ícone de pasta, caminho (mono), conta (body-sm terciária), tamanho, badge `Disponível` (success) ou `Baixando 62%` (info) com medidor pequeno, botão discreto "Remover".

Diálogo **Adicionar pasta offline** (480px, altura máxima 520 com rolagem): segmentado de conta; árvore de pastas com disclosure (▸) e checkbox por pasta: `My Drive` › `Projetos` (marcada, desabilitada: "já offline"), `Sincro8` › `Comercial`, `Financeiro` (marcada), `Pessoal`; `Shared drives` › `Marketing` › `2026` (marcada). Rodapé: tamanho estimado "Vai ocupar cerca de 1,3 GB", botões "Cancelar" e primário "Adicionar".

Estado vazio: "Nenhuma pasta offline", "Tudo é baixado sob demanda. Marque pastas para tê-las sempre no disco.", botão "Adicionar pasta…".

### `#settings` — Preferências
Cabeçalho: "Preferências" + "Valem para todas as contas, salvo onde indicado."

Cards, em uma coluna:
1. **Cache** — campo numérico "Limite do cache (GB)" = 10; medidor "6,8 GB usados"; botão secundário "Limpar cache" com ajuda "Pastas offline e arquivos com alterações pendentes não são apagados."
2. **Sincronização** — select "Verificar mudanças a cada": 15 s / 30 s / 1 min / 5 min; switch "Pausar em conexões limitadas" (ligado).
3. **Google Docs** — segmentado Atalhos · Exportar Office + ajuda; nota "Pode ser alterado por conta em Contas › ⋯".
4. **Exclusão** — grupo de rádios: "Enviar para a lixeira do Drive (recomendado)" / "Apagar permanentemente"; ao escolher a segunda, callout `warning` "Arquivos apagados no Zync somem do Drive sem passar pela lixeira."
5. **Sistema** — switch "Iniciar com a sessão"; switch "Notificações de conflito e erro"; segmentado Tema: Sistema · Escuro · Claro (muda o tema do protótipo de verdade); select Idioma: Igual ao sistema · Português (Brasil) · English · Español (muda o idioma na hora).
6. **Sobre** — "Zync 0.1.0 · protótipo", links discretos "Ver logs", "Licenças de terceiros", "Reportar problema".

### `#tray` — Bandeja do sistema
Fora da moldura da janela: uma faixa simulando o painel do Plasma (altura 36px, `surface-raised`) com o ícone do Zync; abaixo, quatro colunas, uma por estado, cada uma com o ícone 22px e o popover do menu (`surface-overlay`, raio md, sombra, largura 260px):

| Estado | Ícone | Cabeçalho do menu |
|---|---|---|
| idle | nuvem + check | "Sincronizado · há 2 min" |
| syncing | nuvem + setas | "Sincronizando · 3 transferências" + medidor fino |
| error | nuvem + "!" | "1 erro · b.lima@…" em `danger-text` |
| paused | nuvem + pausa | "Pausado" |

Itens do menu: "Abrir pasta ▸" (submenu com as contas), "Pausar sincronização" / "Retomar", separador, "Atividade", "Preferências", separador, "Sair do Zync".

### Toasts e diálogos
- Toast sucesso: "Conta conectada".
- Toast warning: "Conflito em Relatório.docx — salvamos uma cópia ao lado." com ação "Ver".
- Diálogos acima. Todos `<dialog>` modal, Escape fecha, foco devolvido.

## Interações mínimas

- Navegação por hash; `#` vazio → `#login`.
- Toggle de tema persiste em `localStorage` e aplica antes da pintura.
- Login simulado com temporizador; botões de revisão no rodapé da página forçam estados.
- Segmentados, switches e rádios mudam o estado da demo e re-renderizam.
- Diálogos abrem/fecham; "Remover conta" remove da lista da demo.
- Arte do login com pausa; `prefers-reduced-motion` desliga.

## Verificação e aceite da Fase 0

Checklist:
- [ ] Todas as rotas renderizam nos dois temas sem rolagem horizontal a 960px de janela.
- [ ] Nenhum primitivo (`--gray-*`, `--lince-*`, hex) usado em `theme.css`/`app.js`; só papéis. (`grep -nE '#[0-9A-Fa-f]{6}|--gray-|--lince-' docs/design/v1/theme.css docs/design/v1/app.js` só pode achar o tile da marca e a arte, se tanto.)
- [ ] Foco visível em todos os controles (Tab percorre a tela inteira).
- [ ] Segmentados e abas respondem a setas; diálogos a Escape.
- [ ] `prefers-reduced-motion` desliga a arte e as transições.
- [ ] Textos em pt-BR, en e es, sem "lorem ipsum"; nenhuma chave faltando (sem aviso `[zync] i18n` no console); nenhuma tela quebra em espanhol.
- [ ] Capturas em `docs/design/v1/screenshots/`: `login-{dark,light}.png`, `login-waiting-dark.png`, `onboarding-dark.png`, `accounts-{dark,light}.png`, `accounts-remove-dialog-dark.png`, `activity-{dark,light}.png`, `offline-{dark,light}.png`, `offline-add-dialog-dark.png`, `settings-{dark,light}.png`, `tray-{dark,light}.png`; por idioma: `login-{en,es}-dark.png`, `accounts-{en,es}-light.png`, `activity-{en,es}-dark.png`.
- [ ] `docs/design/v1/README.md` atualizado com status e pendências (logo definitivo).
- [ ] Apresentado ao usuário; ajustes aplicados; aprovação registrada na tabela do `AGENTS.md`.
