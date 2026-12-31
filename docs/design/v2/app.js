// Zync v2 proposal: a navigable mockup with fictitious data. Hash = screen; footer = states.
{
const ic = (n) => `<svg class="i" viewBox="0 0 24 24" aria-hidden="true">${ICONS[n]}</svg>`;
const $ = (s) => document.querySelector(s);
const NAV = [['inicio', 'home', 'Início'], ['atividade', 'activity', 'Atividade'], ['offline', 'hard-drive-download', 'Offline'], ['ajustes', 'sliders', 'Preferências']];
const STATES = {
  sync: ['Sincronizando', 'Sincronizando 3 arquivos', 'Você pode continuar trabalhando. 12 aguardam na fila.', ['Pausar', 'pause']],
  ok: ['Em dia', 'Tudo em dia', 'Última verificação há poucos segundos.', ['Pausar', 'pause']],
  paused: ['Pausado', 'Sincronização pausada', 'Seus arquivos continuam acessíveis. As mudanças sobem quando você retomar.', ['Retomar', 'play']],
  offline: ['Sem internet', 'Você está sem internet', 'O que está neste computador continua abrindo. As mudanças sobem depois.', null],
  reauth: ['Login vencido', 'Entre de novo', 'O acesso de ana.souza venceu. Nada foi perdido.', ['Entrar com o Google', 'key']],
};
let route, state = 'sync', theme = 'dark', cache = 10;

const ft = (k, label) => `<span class="ft ${k}">${k === 'dir' ? ic('folder') : label}</span>`;
const ring = (p) => `<svg class="ring" viewBox="0 0 34 34" role="img" aria-label="${p}%"><circle cx="17" cy="17" r="14"/><circle class="v" cx="17" cy="17" r="14" pathLength="100" stroke-dasharray="${p} 100"/></svg>`;
const row = (lead, title, sub, side = '', cls = '') => `<li class="row">${lead}<div class="t"><strong>${title}</strong><small class="${cls}">${sub}</small></div><div class="side num">${side}</div></li>`;

// One cell is 1/160 of the Drive: 4.1 GB offline and 2.7 GB recent of 52.1 GB are 13 and 8.
function cells(total, pin, recent, coming) {
  return `<div class="cells" role="img" aria-label="6,8 GB de 52,1 GB estão neste computador">${Array.from({ length: total }, (_, i) =>
    `<i class="${i < pin ? 'p' : i < pin + recent ? 'r' : i < pin + recent + coming ? 'n' : ''}"></i>`).join('')}</div>`;
}

function home() {
  const [, title, sub, act] = STATES[state];
  const main = state === 'reauth';
  const now = state === 'sync' ? `<ul>
      ${row(ft('pdf', 'PDF'), 'Apresentacao-Q4.pdf', 'Baixando · faltam 5 s', ring(62))}
      ${row(ft('doc', 'DOC'), 'relatorio-final.docx', 'Enviando · faltam 2 s', ring(35))}
      ${row(ft('img', 'IMG'), 'IMG_2041.jpg', 'Baixando · faltam 3 s', ring(8))}</ul>`
    : state === 'ok' ? `<ul>
      ${row(ft('xls', 'XLS'), 'Orcamento 2027.xlsx', 'Enviado', '14:31')}
      ${row(ft('', 'MD'), 'notas.md', 'Movido', '14:28')}
      ${row(ft('pdf', 'PDF'), 'Contrato-v3.pdf', 'Baixado', '13:47')}</ul>`
    : `<ul>${row(ft('doc', 'DOC'), 'relatorio-final.docx', 'Aguardando para enviar', '2,3 MB')}
      ${row(ft('xls', 'XLS'), 'Orcamento 2027.xlsx', 'Aguardando para enviar', '840 KB')}</ul>`;
  return `<div class="hero">
      <div class="top"><div><h1>${title}</h1><p class="sub">${sub}</p></div>
      <div class="acts">${act ? `<button class="btn ${main ? 'pri' : ''}" data-act="${act[1]}">${ic(act[1])}${act[0]}</button>` : ''}
        <button class="btn ${main ? '' : 'pri'}">${ic('folder-open')}Abrir pasta</button></div></div>
      ${cells(160, 13, 8, state === 'sync' ? 3 : 0)}
      <div class="key num"><span style="--c:var(--cell-pin)"><b>4,1 GB</b> sempre offline</span><span style="--c:var(--cell-recent)"><b>2,7 GB</b> abertos há pouco</span><span style="--c:var(--cell-off)"><b>45,3 GB</b> só no Drive, sem ocupar seu disco</span></div>
    </div>
    <div class="cols">
      <section><div class="sec"><h2>${state === 'sync' ? 'Agora' : state === 'ok' ? 'Recentes' : 'Na fila'}</h2><button class="btn sm ghost" data-go="atividade">Ver tudo</button></div>${now}</section>
      <section><div class="sec"><h2>Contas</h2><button class="btn sm ghost" data-go="login">${ic('plus')}Adicionar</button></div><ul>
        ${row('<span class="av">AS</span>', 'ana.souza@example.com', state === 'reauth' ? 'Login vencido' : '61,8 GB livres de 100 GB', `<button class="icon" aria-label="Opções de ana.souza">${ic('more')}</button>`, state === 'reauth' ? 'bad' : '')}
        ${row('<span class="av b">BL</span>', 'b.lima@example.org', 'Quase cheia: 1,1 GB livre de 15 GB', `<button class="icon" aria-label="Opções de b.lima">${ic('more')}</button>`, 'warn')}</ul></section>
    </div>`;
}

const activity = () => `<div class="pad"><div class="head"><h1>Atividade</h1><select class="pick" id="acct" aria-label="Conta"><option>Todas as contas</option><option>ana.souza@example.com</option><option>b.lima@example.org</option></select></div>
  <div class="note">${ic('alert-triangle')}<p><b>Relatório.docx</b> mudou em dois lugares. Guardamos as duas versões.</p><button class="btn sm">Ver as duas</button></div>
  <p class="day">Agora</p><ul>
    ${row(ft('pdf', 'PDF'), 'Apresentacao-Q4.pdf', 'Baixando de Sincro8 › Comercial', '30 de 48 MB')}
    ${row(ft('doc', 'DOC'), 'relatorio-final.docx', 'Enviando para Projetos › Zync', '0,8 de 2,3 MB')}
    ${row(ft('img', 'IMG'), 'IMG_2041.jpg', 'Baixando de Marketing › Fotos', '0,5 de 6,8 MB')}</ul>
  <p class="day">Hoje</p><ul>
    ${row(ft('xls', 'XLS'), 'Orcamento 2027.xlsx', 'Você enviou para Sincro8 › Financeiro', '14:31')}
    ${row(ft('', 'MD'), 'notas.md', 'Movido para Projetos', '14:28')}
    ${row(ft('', 'ZIP'), 'old-backup.zip', 'Foi para a lixeira do Drive', '14:02')}
    ${row(ft('pdf', 'PDF'), 'Contrato-v3.pdf', 'Baixado ao abrir', '13:47')}</ul></div>`;

const offline = () => `<div class="pad"><div class="head"><h1>Sempre neste computador</h1><button class="btn pri">${ic('plus')}Escolher pastas</button></div>
  <div class="disk"><p class="big num">6,8 GB <span>usados neste disco, de ${cache} GB permitidos</span></p>
    <div class="bar" role="img" aria-label="4,1 GB offline, 2,7 GB abertos há pouco, o resto livre"><i style="flex:4.1;background:var(--accent-text)"></i><i style="flex:2.7;background:var(--accent-border)"></i><i style="flex:${Math.max(.1, cache - 6.8)}"></i></div>
    <div class="key num"><span style="--c:var(--accent-text)"><b>4,1 GB</b> pastas offline</span><span style="--c:var(--accent-border)"><b>2,7 GB</b> abertos há pouco, saem sozinhos se faltar espaço</span></div></div>
  <ul>
    ${row(ft('dir'), 'Projetos', 'Meu Drive · pronta para usar sem internet', `2,4 GB <button class="icon" style="display:inline-grid;vertical-align:middle" aria-label="Opções de Projetos">${ic('more')}</button>`)}
    ${row(ft('dir'), 'Financeiro', 'Meu Drive › Sincro8 · pronta para usar sem internet', `1,1 GB <button class="icon" style="display:inline-grid;vertical-align:middle" aria-label="Opções de Financeiro">${ic('more')}</button>`)}
    ${row(ring(62), '2026', 'Drives compartilhados › Marketing · baixando, 62%', `0,6 GB <button class="icon" style="display:inline-grid;vertical-align:middle" aria-label="Opções de 2026">${ic('more')}</button>`)}</ul></div>`;

const sw = (id, on) => `<input type="checkbox" switch role="switch" id="${id}" ${on ? 'checked' : ''} aria-labelledby="${id}-l">`;
const seg = (n, opts, sel) => `<div class="seg" role="radiogroup">${opts.map((o, i) => `<label><input type="radio" name="${n}" value="${i}" ${i === sel ? 'checked' : ''}>${o}</label>`).join('')}</div>`;
const set = (t, d, c, id = '') => `<li class="set"><div class="t"><strong ${id ? `id="${id}-l"` : ''}>${t}</strong>${d ? `<small>${d}</small>` : ''}</div>${c}</li>`;
const settings = () => `<div class="pad"><div class="head"><h1>Preferências</h1></div>
  <section class="grp"><h2>Arquivos</h2><ul>
    ${set('Espaço no disco', 'Ao chegar no limite, os arquivos menos usados saem deste computador.', `<input type="range" id="cache" min="7" max="100" value="${cache}" aria-label="Espaço no disco em GB"><output class="num" id="cache-v">${cache} GB</output>`)}
    ${set('Google Docs, Planilhas e Apresentações', 'Abrir no navegador permite editar. Como Office, é só leitura.', seg('docs', ['No navegador', 'Como Office'], 0))}
    ${set('Ao apagar um arquivo', '', seg('del', ['Mover para a lixeira', 'Apagar de vez'], 0))}</ul></section>
  <section class="grp"><h2>Aplicativo</h2><ul>
    ${set('Abrir junto com o computador', '', sw('auto', true), 'auto')}
    ${set('Avisar sobre conflitos e erros', '', sw('notif', true), 'notif')}
    ${set('Idioma', '', '<select class="pick" id="lang" aria-label="Idioma"><option>Igual ao sistema</option><option>Português (Brasil)</option><option>English</option><option>Español</option></select>')}
    ${set('Aparência', '', seg('tema', ['Sistema', 'Escuro', 'Claro'], theme === 'dark' ? 1 : 2))}</ul></section>
  <section class="grp"><h2>Sobre</h2><ul>${set('Zync 0.1.0-alpha.2', 'Software livre, GPL-3.0 ou posterior. Criado por Thiago Braga Marins Araujo.', '<button class="btn sm">Reportar problema</button>')}</ul></section></div>`;

const login = () => `<div class="enter"><div class="art"><div class="brand"><img src="../v1/assets/brand/zync-mark.svg" alt="">zync</div>
    ${cells(70, 6, 3, 2)}<h1>Todo o seu Drive.<br>Quase nada no disco.</h1><p>Os arquivos aparecem como uma pasta comum e só baixam quando você abre.</p></div>
  <div class="form"><h2>Conecte sua conta</h2>
    <button class="btn g" data-go="inicio"><span><img src="../v1/assets/brand/google-g.svg" alt=""></span>Entrar com o Google</button>
    <div class="tip"><p>Na página do Google, marque esta caixa:</p><div class="fake"><i>${ic('check')}</i>Ver, editar, criar e excluir todos os seus arquivos do Google Drive</div></div>
    <p class="safe">${ic('lock')}O login acontece no navegador. O Zync nunca vê sua senha.</p></div></div>`;

const SCREENS = { inicio: home, atividade: activity, offline, ajustes: settings, login };

function render() {
  const r = location.hash.slice(1);
  route = SCREENS[r] ? r : 'inicio';
  document.documentElement.dataset.theme = theme;
  const w = $('#win');
  w.dataset.state = route === 'login' ? 'sync' : state;
  w.classList.toggle('login', route === 'login');
  w.innerHTML = route === 'login' ? login() : `<nav class="rail" aria-label="Zync"><div class="brand"><img src="../v1/assets/brand/zync-mark.svg" alt="">zync</div>
    ${NAV.map(([k, i, l]) => `<button class="nav" data-go="${k}" ${k === route ? 'aria-current="page"' : ''}>${ic(i)}${l}${k === 'atividade' && state === 'sync' ? '<b class="num">15</b>' : ''}</button>`).join('')}
    <p class="foot">0.1.0-alpha.2</p></nav><div class="page">${SCREENS[route]()}</div>`;
  $('#review').innerHTML = `<span>Proposta v2, dados fictícios.</span>${Object.entries(STATES).map(([k, s]) => `<button data-state-to="${k}" aria-pressed="${k === state}">${s[0]}</button>`).join('')}<hr><button data-go="login" aria-pressed="${route === 'login'}">Tela de entrada</button><button data-theme-to="1">Tema ${theme === 'dark' ? 'claro' : 'escuro'}</button>`;
}

document.addEventListener('click', (e) => {
  const b = e.target.closest('button');
  if (!b) return;
  if (b.dataset.go) { location.hash = b.dataset.go; return; }
  if (b.dataset.stateTo) { state = b.dataset.stateTo; if (route !== 'inicio') { location.hash = 'inicio'; return; } }
  else if (b.dataset.themeTo) theme = theme === 'dark' ? 'light' : 'dark';
  else if (b.dataset.act) state = { pause: 'paused', play: 'sync', key: 'ok' }[b.dataset.act];
  else return;
  render();
});
document.addEventListener('input', (e) => { if (e.target.id === 'cache') { cache = +e.target.value; $('#cache-v').textContent = `${cache} GB`; } });
document.addEventListener('change', (e) => { if (e.target.name === 'tema') { theme = e.target.value === '2' ? 'light' : 'dark'; render(); } });
addEventListener('hashchange', render);
render();
}
