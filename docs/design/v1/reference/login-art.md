# Arte do login ("ping de sonar na grade") — referência do Sentinnel v5

O painel esquerdo do login tem uma grade 20×12 de quadrados. O ponto central pulsa, um anel de Lince sai dele e cada quadrado ao alcance acende em `accent-text` quando o anel passa. Ciclo de 3,2 s. Tudo é CSS; o JS só calcula, por célula, a fase (`--t`), a opacidade base (`--o`) e o pico (`--peak`).

Para o Zync, reaproveitar a mecânica mas trocar a leitura: o ponto central é o **computador** e os quadrados que acendem são **arquivos chegando sob demanda**. Pode-se colocar o centro mais à esquerda e usar células maiores (grade 16×10) para caber na janela de 960 px.

## JS (gera o SVG)

```js
const ART_REACH = 150;
const loginArt = (paused) => `<svg class="login-art${paused ? ' is-paused' : ''}" viewBox="0 0 480 300" aria-hidden="true">
  <circle class="art-halo" cx="346" cy="132" r="8" style="--grow:${ART_REACH / 8}"/>
  ${Array.from({length: 12}, (_, r) => Array.from({length: 20}, (_, c) => {
    const d = Math.hypot(c - 14, r - 5);           // distância ao centro (célula 14,5)
    const o = Math.max(.18, 1 - d / 12);           // opacidade base cai com a distância
    const reach = d * 24 - 4;                      // alcance em px
    const scan = d > 0 && reach <= ART_REACH
      ? ` style="--o:${o.toFixed(2)};--peak:${(o + (1 - o) * (1 - d / 7)).toFixed(2)};--t:${(0.75 * (reach - 8) / (ART_REACH - 8) - 1.06).toFixed(3)}"`
      : '';
    const cls = d === 0 ? 'hot core' : d < 2.2 ? 'hot' : d < 4.5 ? 'warm' : 'cold';
    return `<rect x="${c * 24 + 4}" y="${r * 24 + 6}" width="12" height="12" rx="3" class="${cls}${scan ? ' scan' : ''}" opacity="${o.toFixed(2)}"${scan}/>`;
  }).join('')).join('')}
</svg>`;
```

## CSS

```css
.login-art { --art-cycle: 3.2s; width: 100%; max-width: 560px; height: auto; align-self: center; }
.login-art rect { fill: var(--cell); }
.login-art .cold { --cell: var(--border-default); }
.login-art .warm { --cell: var(--accent-border); }
.login-art .hot  { --cell: var(--accent-solid); }
.login-art :is(.core, .art-halo) { transform-box: fill-box; transform-origin: center; }
.login-art .core { animation: art-core var(--art-cycle) var(--ease-standard) infinite; }
.login-art .art-halo { fill: none; stroke: var(--accent-solid); stroke-width: 1.5; vector-effect: non-scaling-stroke; opacity: 0; animation: art-halo var(--art-cycle) linear infinite; }
.login-art .scan { animation: art-read var(--art-cycle) var(--ease-standard) calc(var(--t) * var(--art-cycle)) infinite; }
.login-art.is-paused * { animation: none; }

@keyframes art-core { 0%, 40%, 100% { transform: scale(1); } 8% { transform: scale(1.3); } }
@keyframes art-halo { 0% { transform: scale(1); opacity: 0.5; } 75%, 100% { transform: scale(var(--grow)); opacity: 0; } }
@keyframes art-read { 0%, 32%, 100% { fill: var(--cell); opacity: var(--o); } 6% { fill: var(--accent-text); opacity: var(--peak); } }

@media (prefers-reduced-motion: reduce) {
  .login-art * { animation: none !important; }
  .art-toggle { display: none; }
}
```

## Acessibilidade

- O SVG é `aria-hidden="true"`.
- A animação é contínua, então o rodapé do painel tem um botão "Pausar animação"/"Retomar" (WCAG 2.2.2). Com `prefers-reduced-motion`, a arte fica estática e o botão some.
