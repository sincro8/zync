# 03 — Design system do Zync (herdado do Sentinnel v5)

O Zync usa a identidade visual do Sentinnel v5 (produto irmão da Sincro8): mesma paleta, tipografia, raios, espaçamentos e regras de componente. O que muda é a **marca** (o Zync não usa o lince) e o **vocabulário** (estados de sincronização em vez de sinais de servidor).

Fonte normativa: `~/Documentos/Projetos/sentinnel/docs/design/v5/` (tokens, componentes, screenshots). Cópias necessárias já estão em `docs/design/v1/`.

## Arquivos

| Arquivo | O que é |
|---|---|
| `docs/design/v1/tokens.css` | cópia fiel do `tokens.css` do Sentinnel v5. **Não editar à mão.** Define primitivos (`--gray-*`, `--lince-*`, …), papéis semânticos (`--surface-*`, `--text-*`, `--accent-*`, …), tipografia, espaços, raios, movimento e densidade, nos temas `[data-theme="dark"]` (padrão) e `[data-theme="light"]`. |
| `docs/design/v1/assets/fonts/` | Inter e JetBrains Mono (variáveis, latin, woff2) + licenças |
| `docs/design/v1/assets/brand/sincro8-{dark,light}.svg` | assinatura Sincro8 para o rodapé do login |
| `docs/design/v1/reference/login-art.md` | arte de grade do login (CSS + JS) |

## Cores: papéis e quando usar

Use **somente papéis**. Nunca `--gray-7` ou `#14A8A2` direto no protótipo ou no Slint.

| Papel | Escuro | Claro | Uso |
|---|---|---|---|
| `--bg-canvas` | `#071221` | Neve `#F4F1E8` | fundo atrás da janela |
| `--bg-subtle` | Noite `#0B1A2E` | `#FCFBF7` | trilho de navegação, painel da marca no login |
| `--surface-default` | Noite `#0B1A2E` | branco | cards, janela |
| `--surface-raised` | `#122135` | `#EDEAE0` | cabeçalho de tabela, trilho do medidor, segmentado |
| `--surface-overlay` | `#18283C` | branco | diálogo, toast, popover do tray, segmento ativo |
| `--surface-inset` | `#071221` | `#FCFBF7` | campos de texto |
| `--surface-hover` | `#18283C` | `#EDEAE0` | hover de linha/botão discreto |
| `--border-subtle` / `-default` / `-strong` | `#202F42` / `#354357` / `#69778A` | `#D9D3C7` / `#CDC7B9` / `#768190` | card / botão secundário / campo |
| `--text-primary` / `-secondary` / `-tertiary` / `-disabled` | Neve / `#B6BEC9` / `#8F9BAB` / `#7A8799` | Noite / `#424F62` / `#596677` / `#667282` | |
| `--accent-solid` / `--accent-on-solid` | Lince `#14A8A2` / Noite | Profundo `#0A6E78` / branco | botão primário, medidor, switch ligado |
| `--accent-text` | `#61D4CA` | `#006670` | links, ícone do item ativo, texto de acento |
| `--accent-subtle` | `#022F37` | `#D7F5F2` | item de navegação ativo, linha selecionada |
| `--accent-border` | `#0A6E78` | `#14A8A2` | bordas de acento |
| `--focus-ring` | `#61D4CA` | `#0A6E78` | anel de foco (2px, offset 2px) |
| `--success-*` | verde | | "Sincronizado", "Enviado", "Disponível offline" |
| `--info-*` | azul | | "Sincronizando", "Baixando" |
| `--warning-*` | âmbar (Alerta `#FFC233`) | | "Offline", "Conflito", "Cota quase cheia" |
| `--danger-*` | vermelho | | "Erro", "Reautenticar", ações destrutivas |
| `--neutral-*` | cinza | | "Pausado", "Somente leitura" |

Regra do tema claro: Lince sobre branco dá 2,9:1, por isso ação e texto usam Profundo; Lince fica em bordas e na arte.

### Topo do Início (janela v2)

Papéis `--hero-*` em `docs/design/v2/tokens.css`: fundo, texto suave e as duas cores das células para cada situação (normal, pausado, sem internet, erro), mais botões e linhas sobre o campo de cor. Só o topo do Início e o login usam esses papéis (ADR 0016).

## Tipografia

Inter para UI, JetBrains Mono para caminhos, IDs, tamanhos, horários e velocidades. Escala (`--type-*`): display 32/40·600, headline 24/32·600, title 20/28·600, title-sm 16/24·600, body-lg 16/24, body 14/20, body-sm 13/20, caption 12/16·500, mono 13/20, mono-sm 12/18. Números tabulares em medidores e tabelas.

## Espaço, raio, movimento

- Espaços: 2, 4, 6, 8, 12, 16, 20, 24, 32, 40, 48, 64.
- Raios: xs 4 (badge), sm 6 (campo, botão pequeno), md 10 (botão, card), lg 14 (diálogo, janela), full.
- Densidade confortável: controle 36px, linha 44px, padding de painel 20px, gap 16px.
- Movimento: 100 ms hover, 160 ms abas/switch/diálogo, 240 ms entrada de tela (com defasagem de 24 ms até três passos). Curvas `--ease-standard`, `--ease-emphasized`, `--ease-exit`. Com `prefers-reduced-motion: reduce`, tudo desliga.

## Componentes (regras resumidas)

| Componente | Regra |
|---|---|
| Botão | primário `accent-solid` (um por área); secundário `surface-default` + `border-default`; discreto sem borda; destrutivo `danger-solid`. Alturas sm 28, md 36, lg 44. Active desce 1px. Carregando mantém o rótulo + spinner e `aria-busy`. |
| Botão de ícone | 36×36, ícone 18px, `aria-label` + `title`. |
| Campo / select | fundo `surface-inset`, borda `border-strong`, raio sm, altura 36; foco com anel; erro com ícone, `aria-invalid`, borda `danger-text`. Rótulo sempre visível. |
| Checkbox / switch | nativos com `accent-color`; switch 36×20 com `role="switch"`. |
| Segmentado | rádios nativos sobre `surface-raised`, segmento ativo `surface-overlay` + peso 600, altura 36. |
| Abas | sublinhado 2px `accent-solid`, texto ativo `text-primary`, altura 40. |
| Badge | altura 22, raio 4, ponto 6px, sempre com texto; cores `success/info/warning/danger/neutral`. |
| Card (`panel`) | `surface-default`, borda `border-subtle`, raio md; cabeçalho com título title-sm + descrição body-sm secundária; rodapé opcional com borda superior. |
| Tabela | cabeçalho `surface-raised` caption 500, linha 44px, hover `surface-hover`, selecionada `accent-subtle`. |
| Medidor | trilho 6px `surface-raised`, preenchimento `accent-solid` (ou `warning`/`success`), rótulo e valor em body-sm; `role="meter"`; sem dado mostra "—" e trilho tracejado. |
| Callout | fundo `*-subtle`, borda `*-border`, ícone 18px, texto; pode ter botão. |
| Vazio | ícone em círculo `surface-raised`, título title-sm, texto body-sm secundário, botão. |
| Diálogo | `<dialog>` 480px, raio lg, `surface-overlay`, borda `border-default`, sombra `--shadow-overlay`; foco inicial na ação menos destrutiva; Escape fecha. |
| Toast | canto inferior direito, `surface-overlay`, ícone colorido, some em 6 s, `role="status"`. |
| Avatar | 28px (32 em cards), círculo, iniciais em caption, fundo `accent-subtle`, texto `accent-text`. |
| Ícones | traço 1,75, 20px na navegação, 16px em botões, 18px em botões de ícone e callouts. No protótipo: SVG inline estilo Lucide. |

## Textos em três idiomas

A interface sai em pt-BR, en e es (ADR 0007). O espanhol costuma ser 15–30% mais longo que o português; o inglês, mais curto.

- Nada de largura fixa calculada para o texto em pt-BR: botões, badges e segmentados crescem com o conteúdo; descrições quebram linha; caminhos e e-mails truncam com reticências e `title`. Ações nunca são cortadas.
- Toda tela é revisada também em espanhol (o pior caso de comprimento).
- Nomes de idioma sempre no próprio idioma ("Português (Brasil)", "English", "Español"), sem bandeiras.

## Marca do Zync (placeholder até o logo definitivo)

- **Isotipo:** tile 32×32, raio 8, fundo Noite `#0B1A2E` (fixo nos dois temas, como o tile do Sentinnel), com um "Z" geométrico em Lince `#14A8A2` cortado por uma linha diagonal Neve sugerindo fluxo. Arquivo: `docs/design/v1/assets/brand/zync-mark.svg` (criar na Fase 0).
- **Wordmark:** "zync" em Inter 600, minúsculas, tracking −0,02em, `text-primary`. Ao lado do tile, com 10px de espaço.
- **Ícones do tray** (22px, monocromáticos, seguem a cor do painel do Plasma): nuvem com marca de check (idle), nuvem com duas setas (sincronizando), nuvem com "!" (erro), nuvem com barra de pausa (pausado). Arquivos em `packaging/icons/` na fase M6; no protótipo, inline.
- A assinatura Sincro8 aparece no rodapé do login (`sincro8-dark.svg` no escuro, `sincro8-light.svg` no claro), altura 24px.

## Mapeamento para Tailwind (protótipo)

Tailwind v4 pelo CDN do navegador. O `theme.css` do protótipo declara:

```css
@import "tailwindcss";
@theme {
  --color-canvas: var(--bg-canvas);
  --color-subtle: var(--bg-subtle);
  --color-surface: var(--surface-default);
  --color-raised: var(--surface-raised);
  --color-overlay: var(--surface-overlay);
  --color-inset: var(--surface-inset);
  --color-hover: var(--surface-hover);
  --color-border-subtle: var(--border-subtle);
  --color-border: var(--border-default);
  --color-border-strong: var(--border-strong);
  --color-primary: var(--text-primary);
  --color-secondary: var(--text-secondary);
  --color-tertiary: var(--text-tertiary);
  --color-disabled: var(--text-disabled);
  --color-accent: var(--accent-solid);
  --color-accent-hover: var(--accent-solid-hover);
  --color-on-accent: var(--accent-on-solid);
  --color-accent-text: var(--accent-text);
  --color-accent-subtle: var(--accent-subtle);
  --color-accent-border: var(--accent-border);
  --color-success: var(--success-solid);   --color-success-text: var(--success-text);   --color-success-subtle: var(--success-subtle);   --color-success-border: var(--success-border);
  --color-info: var(--info-solid);         --color-info-text: var(--info-text);         --color-info-subtle: var(--info-subtle);         --color-info-border: var(--info-border);
  --color-warning: var(--warning-solid);   --color-warning-text: var(--warning-text);   --color-warning-subtle: var(--warning-subtle);   --color-warning-border: var(--warning-border);
  --color-danger: var(--danger-solid);     --color-danger-text: var(--danger-text);     --color-danger-subtle: var(--danger-subtle);     --color-danger-border: var(--danger-border);
  --color-neutral-text: var(--neutral-text); --color-neutral-subtle: var(--neutral-subtle);
  --color-focus: var(--focus-ring);
  --font-sans: var(--font-sans);
  --font-mono: var(--font-mono);
  --radius-xs: 4px; --radius-sm: 6px; --radius-md: 10px; --radius-lg: 14px;
  --shadow-overlay: var(--shadow-overlay);
}
```

Com isso as classes ficam semânticas: `bg-surface border border-border-subtle rounded-md`, `text-secondary`, `bg-accent text-on-accent hover:bg-accent-hover`, `focus-visible:outline-2 focus-visible:outline-focus focus-visible:outline-offset-2`. Para tipografia use `font:` via classes utilitárias (`text-[14px] leading-5`) ou classes de componente em `theme.css` (`.type-title`, `.type-body-sm`) que apontam para `--type-*`. Prefira as classes de componente para a escala tipográfica, assim ela fica igual ao Sentinnel.

Troca de tema: `document.documentElement.dataset.theme = 'light' | 'dark'`; o `tokens.css` já cuida do resto. Persistir em `localStorage` e aplicar antes da pintura.

## Mapeamento para Slint (M6)

- Gerar `ui/theme.slint` com um `global Theme { in-out property <color> surface; ... }` para cada papel, nas duas variantes, a partir de `tokens.css` (script em `build.rs` ou `scripts/gen-theme.mjs`).
- Fontes: Slint não lê woff2. Converter/obter os TTF de Inter e JetBrains Mono e registrá-los com `import "fonts/Inter.ttf";` no `.slint` (ou `slint::register_font_from_memory` no Rust).
- Componentes reutilizáveis em `ui/components/`: `Button`, `Field`, `Badge`, `Meter`, `Card`, `Segmented`, `Switch`, `Callout`, `Dialog`, `Toast`, `Avatar`, `NavItem`. Mesmos nomes e regras desta página.
- Ícones: SVGs em `ui/icons/`, usados com `@image-url`, colorizados com `colorize`.
