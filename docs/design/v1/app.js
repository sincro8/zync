/* Zync prototype v1 (Phase 0).
   Hash routes, demo state, screen rendering, theme toggle, simulated login, dialogs and toasts.
   Vanilla JS, no framework. UI text comes from MESSAGES (i18n.js, pt-BR/en/es); `t` points at the
   active language. Catalog strings are trusted markup (some carry <code>/<strong>); demo data is
   escaped with esc(). */
'use strict';

/* =================================================================== i18n */
/* MESSAGES and LANGS come from i18n.js (loaded first). */
const LANG_KEY = 'zync.lang';
const FORMAT_LOCALE = { 'pt-BR': 'pt-BR', en: 'en-US', es: 'es' };
let t = MESSAGES['pt-BR'];

/* =================================================================== icons */
/* Lucide-style 24px outline icons (stroke 1.75 set in CSS). */
const ICONS = {
  users: '<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M22 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/>',
  activity: '<path d="M22 12h-4l-3 9L9 3l-3 9H2"/>',
  hardDriveDownload: '<path d="M12 2v8"/><path d="m16 6-4 4-4-4"/><rect width="20" height="8" x="2" y="14" rx="2"/><path d="M6 18h.01"/><path d="M10 18h.01"/>',
  hardDrive: '<line x1="22" x2="2" y1="12" y2="12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/><line x1="6" x2="6.01" y1="16" y2="16"/><line x1="10" x2="10.01" y1="16" y2="16"/>',
  sliders: '<line x1="21" x2="14" y1="4" y2="4"/><line x1="10" x2="3" y1="4" y2="4"/><line x1="21" x2="12" y1="12" y2="12"/><line x1="8" x2="3" y1="12" y2="12"/><line x1="21" x2="16" y1="20" y2="20"/><line x1="12" x2="3" y1="20" y2="20"/><line x1="14" x2="14" y1="2" y2="6"/><line x1="8" x2="8" y1="10" y2="14"/><line x1="16" x2="16" y1="18" y2="22"/>',
  sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.93 4.93 1.41 1.41"/><path d="m17.66 17.66 1.41 1.41"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m6.34 17.66-1.41 1.41"/><path d="m19.07 4.93-1.41 1.41"/>',
  moon: '<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/>',
  x: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
  cloud: '<path d="M17.5 19H9a7 7 0 1 1 6.71-9h1.79a4.5 4.5 0 1 1 0 9Z"/>',
  pause: '<rect x="14" y="4" width="4" height="16" rx="1"/><rect x="6" y="4" width="4" height="16" rx="1"/>',
  play: '<polygon points="6 3 20 12 6 21 6 3"/>',
  folder: '<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>',
  folderOpen: '<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>',
  more: '<circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/><circle cx="5" cy="12" r="1"/>',
  arrowDown: '<path d="M12 5v14"/><path d="m19 12-7 7-7-7"/>',
  arrowUp: '<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>',
  check: '<path d="M20 6 9 17l-5-5"/>',
  checkCircle: '<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>',
  alertTriangle: '<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>',
  alertCircle: '<circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/>',
  info: '<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>',
  lock: '<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>',
  externalLink: '<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>',
  copy: '<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>',
  trash: '<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2"/>',
  chevronRight: '<path d="m9 18 6-6-6-6"/>',
  chevronDown: '<path d="m6 9 6 6 6-6"/>',
  chevronLeft: '<path d="m15 18-6-6 6-6"/>',
  plus: '<path d="M5 12h14"/><path d="M12 5v14"/>',
  zap: '<path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z"/>',
  shieldCheck: '<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/><path d="m9 12 2 2 4-4"/>',
  logOut: '<path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/><polyline points="16 17 21 12 16 7"/><line x1="21" x2="9" y1="12" y2="12"/>',
  file: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>',
  fileText: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/>',
  key: '<path d="m15.5 7.5 2.3 2.3a1 1 0 0 0 1.4 0l2.1-2.1a1 1 0 0 0 0-1.4L19 4"/><path d="m21 2-9.6 9.6"/><circle cx="7.5" cy="15.5" r="5.5"/>',
  eraser: '<path d="m7 21-4.3-4.3c-1-1-1-2.5 0-3.4l9.6-9.6c1-1 2.5-1 3.4 0l5.6 5.6c1 1 1 2.5 0 3.4L13 21"/><path d="M22 21H7"/><path d="m5 11 9 9"/>',
  userMinus: '<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><line x1="22" x2="16" y1="11" y2="11"/>',
  refresh: '<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>',
  grid: '<rect width="7" height="7" x="3" y="3" rx="1"/><rect width="7" height="7" x="14" y="3" rx="1"/><rect width="7" height="7" x="14" y="14" rx="1"/><rect width="7" height="7" x="3" y="14" rx="1"/>',
  wifi: '<path d="M12 20h.01"/><path d="M2 8.82a15 15 0 0 1 20 0"/><path d="M5 12.859a10 10 0 0 1 14 0"/><path d="M8.5 16.429a5 5 0 0 1 7 0"/>',
  volume: '<path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><path d="M16 9a5 5 0 0 1 0 6"/><path d="M19.364 18.364a9 9 0 0 0 0-12.728"/>',
  languages: '<path d="m5 8 6 6"/><path d="m4 14 6-6 2-3"/><path d="M2 5h12"/><path d="M7 2h1"/><path d="m22 22-5-10-5 10"/><path d="M14 18h6"/>',
  battery: '<rect width="16" height="10" x="2" y="7" rx="2" ry="2"/><line x1="22" x2="22" y1="11" y2="13"/><line x1="6" x2="6" y1="11" y2="13"/><line x1="10" x2="10" y1="11" y2="13"/>',
};
const icon = (name, cls = '') =>
  `<svg class="icon${cls ? ' ' + cls : ''}" viewBox="0 0 24 24" aria-hidden="true" focusable="false">${ICONS[name] ?? ''}</svg>`;

/* Tray icons: a cloud plus a glyph per state. Monochrome (currentColor), drawn for 22px. */
const CLOUD = '<path d="M17.5 19H9a7 7 0 1 1 6.71-9h1.79a4.5 4.5 0 1 1 0 9Z"/>';
const TRAY_GLYPHS = {
  idle: CLOUD + '<path d="m8.8 14.3 2.2 2.2 4.2-4.2"/>',
  syncing: CLOUD + '<path d="M9.4 16.8v-5.2"/><path d="m7.6 13.4 1.8-1.8 1.8 1.8"/><path d="M15 12v5"/><path d="m13.2 15.2 1.8 1.8 1.8-1.8"/>',
  error: CLOUD + '<path d="M12 10.8v3.2"/><path d="M12 16.9h.01"/>',
  paused: CLOUD + '<path d="M10.6 11.6v4.8"/><path d="M13.8 11.6v4.8"/>',
};
const trayGlyph = (s) => `<svg class="tray-glyph" viewBox="0 0 24 24" aria-hidden="true" focusable="false">${TRAY_GLYPHS[s]}</svg>`;

/* ============================================================= demo state */
const THEME_KEY = 'zync.theme';
const ROUTES = ['login', 'onboarding', 'accounts', 'activity', 'offline', 'settings', 'tray'];
const PRIMARY_EMAIL = 'ana.souza@example.com';

function demoData() {
  return {
    accounts: [
      { email: 'ana.souza@example.com', name: 'Ana Souza', initials: 'AS', state: 'synced',
        quotaUsed: 38.2e9, quotaTotal: 100e9, mount: '~/Google Drive/ana.souza@example.com', docsMode: 'shortcut', cacheUsed: 5.6e9 },
      { email: 'b.lima@example.org', name: 'Bruno L.', initials: 'BL', state: 'syncing',
        quotaUsed: 13.9e9, quotaTotal: 15e9, mount: '~/Google Drive/b.lima@example.org', docsMode: 'export', cacheUsed: 1.2e9 },
    ],
    transfers: [
      { dir: 'down', name: 'Apresentacao-Q4.pdf', path: 'My Drive/Sincro8/Comercial', size: 48.2e6, done: 0.62, speed: 4.1e6, account: 'ana.souza@example.com' },
      { dir: 'up', name: 'relatorio-final.docx', path: 'My Drive/Projetos/Zync', size: 2.3e6, done: 0.35, speed: 0.9e6, account: 'b.lima@example.org' },
      { dir: 'down', name: 'IMG_2041.jpg', path: 'Shared drives/Marketing/Fotos', size: 6.8e6, done: 0.08, speed: 2.2e6, account: 'ana.souza@example.com' },
    ],
    queueCount: 12,
    recent: [
      { time: '14:31', name: 'Orcamento 2027.xlsx', action: 'uploaded', state: 'ok', account: 'ana.souza@example.com' },
      { time: '14:28', name: 'notas.md', action: 'moved', state: 'ok', account: 'b.lima@example.org' },
      { time: '14:19', name: 'Relatório.docx', action: 'conflict', state: 'warning', account: 'ana.souza@example.com' },
      { time: '14:02', name: 'old-backup.zip', action: 'trash', state: 'ok', account: 'b.lima@example.org' },
      { time: '13:47', name: 'Contrato-v3.pdf', action: 'downloaded', state: 'ok', account: 'ana.souza@example.com' },
    ],
    pins: [
      { path: 'My Drive/Projetos', size: 2.4e9, state: 'ready', account: 'ana.souza@example.com' },
      { path: 'My Drive/Sincro8/Financeiro', size: 1.1e9, state: 'ready', account: 'ana.souza@example.com' },
      { path: 'Shared drives/Marketing/2026', size: 0.6e9, state: 'downloading', progress: 0.62, account: 'ana.souza@example.com' },
    ],
    cache: { used: 6.8e9, limit: 10e9, pinned: 4.1e9 },
  };
}

/* Folder trees shown in "Adicionar pasta offline" (roots are not selectable). */
const TREES = {
  'ana.souza@example.com': [
    { name: 'My Drive', path: 'My Drive', icon: 'hardDrive', children: [
      { name: 'Projetos', path: 'My Drive/Projetos', size: 2.4e9 },
      { name: 'Sincro8', path: 'My Drive/Sincro8', size: 2.9e9, children: [
        { name: 'Comercial', path: 'My Drive/Sincro8/Comercial', size: 1.3e9 },
        { name: 'Financeiro', path: 'My Drive/Sincro8/Financeiro', size: 1.1e9 },
      ] },
      { name: 'Pessoal', path: 'My Drive/Pessoal', size: 0.7e9 },
    ] },
    { name: 'Shared drives', path: 'Shared drives', icon: 'users', children: [
      { name: 'Marketing', path: 'Shared drives/Marketing', size: 4.2e9, children: [
        { name: '2026', path: 'Shared drives/Marketing/2026', size: 0.6e9 },
      ] },
    ] },
  ],
  'b.lima@example.org': [
    { name: 'My Drive', path: 'My Drive', icon: 'hardDrive', children: [
      { name: 'Documentos', path: 'My Drive/Documentos', size: 0.8e9 },
      { name: 'Fotos', path: 'My Drive/Fotos', size: 9.6e9 },
      { name: 'Projetos', path: 'My Drive/Projetos', size: 0.3e9, children: [
        { name: 'Zync', path: 'My Drive/Projetos/Zync', size: 0.1e9 },
      ] },
    ] },
  ],
};

function readThemePref() {
  try {
    const v = localStorage.getItem(THEME_KEY);
    return ['system', 'dark', 'light'].includes(v) ? v : 'system';
  } catch { return 'system'; }
}

const state = {
  route: 'login',
  login: 'idle',            // idle | waiting | error  (done = toast + #onboarding)
  loginDeadline: 0,
  artPaused: false,
  onboarding: { docsMode: 'shortcut', autostart: true, mount: '~/Google Drive/ana.souza@example.com' },
  activityFilter: 'all',
  syncPaused: false,
  empty: { accounts: false, activity: false, offline: false },
  openMenu: null,           // index of the account whose ⋯ menu is open
  dialog: null,             // { kind, opener, … }
  cacheLimitDraft: null,    // invalid text typed in the cache limit field
  settings: { cacheLimitGib: 10, pollInterval: 30, docsMode: 'shortcut', deleteMode: 'trash', autostart: true, notifications: true, theme: readThemePref(), lang: readLangPref(), pauseOnMetered: true },
  ...demoData(),
};

/* ================================================================ helpers */
const $ = (sel, root = document) => root.querySelector(sel);
const ESC = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ESC[c]);
const stripTags = (s) => String(s).replace(/<[^>]+>/g, '');
const slug = (s) => String(s).toLowerCase().normalize('NFD').replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');
let nf1, nfPct, dtTime; // rebuilt by applyLang()

/* Decimal units in the active locale: 38,2 GB (pt-BR, es) · 38.2 GB (en) · 4,1 MB/s */
function fmtBytes(n) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (Math.abs(n) >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return `${nf1.format(Math.round(n * 10) / 10)} ${units[i]}`;
}
const fmtSpeed = (n) => `${fmtBytes(n)}/s`;
const pct = (ratio) => Math.max(0, Math.min(100, Math.round(ratio * 100))); // CSS widths and aria values
const fmtPct = (ratio) => nfPct.format(Math.max(0, Math.min(1, ratio)));      // visible text: 62% · 62 %
function fmtTime(hhmm) {
  const [h, m] = hhmm.split(':').map(Number);
  const d = new Date();
  d.setHours(h, m, 0, 0);
  return dtTime.format(d); // 14:31 · 2:31 PM
}
const shortEmail = (email) => `${email.split('@')[0]}@…`;
const accountByEmail = (email) => state.accounts.find((a) => a.email === email);
const pinnedBytes = (email) => state.pins.filter((p) => !email || p.account === email).reduce((s, p) => s + p.size, 0);

function effectiveState(a) {
  return state.syncPaused && (a.state === 'synced' || a.state === 'syncing') ? 'paused' : a.state;
}
function globalState() {
  if (state.syncPaused || (state.accounts.length && state.accounts.every((a) => a.state === 'paused'))) return 'paused';
  const busy = state.accounts.some((a) => a.state === 'syncing') || (!state.empty.activity && state.transfers.length > 0);
  return busy ? 'syncing' : 'synced';
}
function transferPaused(tr) {
  const a = accountByEmail(tr.account);
  return state.syncPaused || (a && effectiveState(a) === 'paused');
}

/* ===================================================== component snippets */
function badge(tone, text, spinner = false) {
  const lead = spinner ? '<span class="spinner xs" aria-hidden="true"></span>' : '<span class="badge-dot" aria-hidden="true"></span>';
  return `<span class="badge${tone ? ' ' + tone : ''}">${lead}${esc(text)}</span>`;
}
const STATE_TONE = { synced: 'success', syncing: 'info', paused: '', offline: 'warning', error: 'danger', reauth: 'danger' };
const stateBadge = (s) => badge(STATE_TONE[s], t.accountState[s], s === 'syncing');
function globalBadge() {
  const g = globalState();
  if (g === 'syncing') return badge('info', t.global.syncing, true);
  if (g === 'paused') return badge('', t.global.paused);
  return badge('success', t.global.synced);
}

function meterTrack({ ratio, tone = '', thin = false, name, valuetext }) {
  const p = pct(ratio);
  return `<div class="meter-track${thin ? ' thin' : ''}" role="meter" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${p}"`
    + ` aria-valuetext="${esc(valuetext ?? fmtPct(ratio))}" aria-label="${esc(name)}"><span class="${tone}" style="width:${p}%"></span></div>`;
}
function meter({ label, value, ratio, tone = '', name }) {
  return `<div class="meter"><div class="meter-head"><span>${label}</span><strong>${esc(value)}</strong></div>`
    + `${meterTrack({ ratio, tone, name: name ?? stripTags(label), valuetext: value })}</div>`;
}

function segmented({ name, label, labelledby, options, value, change }) {
  const aria = labelledby ? `aria-labelledby="${labelledby}"` : `aria-label="${esc(label)}"`;
  return `<div class="segmented" role="radiogroup" ${aria}>${options.map(([v, text, title]) => `
    <label${title ? ` title="${esc(title)}"` : ''}><input type="radio" id="${name}-${slug(v)}" name="${name}" value="${esc(v)}" data-change="${change}"${String(v) === String(value) ? ' checked' : ''}><span>${esc(text)}</span></label>`).join('')}
  </div>`;
}

function switchField({ id, label, checked, change }) {
  return `<label class="switch-field" for="${id}"><input type="checkbox" role="switch" id="${id}" data-change="${change}"${checked ? ' checked' : ''}>`
    + `<span class="switch-track" aria-hidden="true"></span><span>${esc(label)}</span></label>`;
}

function emptyState({ icon: ic, title, text, action = '' }) {
  return `<div class="empty">${icon(ic)}<h2 class="type-title-sm">${esc(title)}</h2><p>${esc(text)}</p>${action}</div>`;
}

const brand = (size = '') =>
  `<span class="brand${size ? ' ' + size : ''}"><img src="assets/brand/zync-mark.svg" alt=""><span class="brand-word">${t.brand}</span></span>`;

function themeButton() {
  const dark = resolvedTheme() === 'dark';
  const label = dark ? t.win.toLight : t.win.toDark;
  return `<button class="btn ghost icon-btn" id="theme-toggle" data-action="theme-toggle" aria-label="${label}" title="${label}">${icon(dark ? 'sun' : 'moon')}</button>`;
}
const closeButton = () =>
  `<button class="btn ghost icon-btn" id="win-close" data-action="win-close" aria-label="${t.win.close}" title="${t.win.close}">${icon('x')}</button>`;

const pageHead = (title, lead, aside = '') =>
  `<div class="page-head"><div><h1 id="page-title" tabindex="-1">${esc(title)}</h1><p>${esc(lead)}</p></div>${aside}</div>`;

/* ================================================================== theme */
const mqlLight = matchMedia('(prefers-color-scheme: light)');
function resolvedTheme() {
  const p = state.settings.theme;
  return p === 'system' ? (mqlLight.matches ? 'light' : 'dark') : p;
}
function applyTheme() {
  document.documentElement.dataset.theme = resolvedTheme();
  try { localStorage.setItem(THEME_KEY, state.settings.theme); } catch { /* private mode: theme just won't persist */ }
}
function setTheme(pref) { state.settings.theme = pref; applyTheme(); render(); }
mqlLight.addEventListener('change', () => { if (state.settings.theme === 'system') { applyTheme(); render(); } });

/* =============================================================== language */
function readLangPref() {
  try {
    const v = localStorage.getItem(LANG_KEY);
    return v === 'system' || MESSAGES[v] ? v : 'system';
  } catch { return 'system'; }
}
/* "system": first browser language we support (pt* → pt-BR, es* → es, en* → en); otherwise English. */
function langFromTags(tags) {
  for (const tag of tags) {
    const l = String(tag).toLowerCase();
    if (l.startsWith('pt')) return 'pt-BR';
    if (l.startsWith('es')) return 'es';
    if (l.startsWith('en')) return 'en';
  }
  return 'en';
}
function resolvedLang() {
  const p = state.settings.lang;
  return p === 'system' ? langFromTags(navigator.languages?.length ? navigator.languages : [navigator.language]) : p;
}
/* Numbers and times follow the browser's region when it speaks the chosen language (en-GB, es-MX…). */
function formatLocale(lang) {
  const nav = navigator.language || '';
  return nav.toLowerCase().startsWith(lang.slice(0, 2).toLowerCase()) ? nav : FORMAT_LOCALE[lang];
}
function applyLang() {
  const lang = resolvedLang();
  const loc = formatLocale(lang);
  t = MESSAGES[lang];
  nf1 = new Intl.NumberFormat(loc, { maximumFractionDigits: 1 });
  nfPct = new Intl.NumberFormat(loc, { style: 'percent', maximumFractionDigits: 0 });
  dtTime = new Intl.DateTimeFormat(loc, { hour: 'numeric', minute: '2-digit' });
  document.documentElement.lang = lang;
  document.title = t.docTitle;
  try { localStorage.setItem(LANG_KEY, state.settings.lang); } catch { /* private mode: language just won't persist */ }
}
function setLang(pref) { state.settings.lang = pref; applyLang(); render(); }
addEventListener('languagechange', () => { if (state.settings.lang === 'system') { applyLang(); render(); } });

/* Every catalog must have the same keys as pt-BR (the source language). */
function checkCatalogs() {
  const shape = (o, prefix = '') => Object.entries(o).flatMap(([k, v]) =>
    (v && typeof v === 'object' && !Array.isArray(v) ? shape(v, `${prefix}${k}.`) : [prefix + k]));
  const base = shape(MESSAGES['pt-BR']);
  for (const [code] of LANGS) {
    const keys = new Set(shape(MESSAGES[code] ?? {}));
    const missing = base.filter((k) => !keys.has(k));
    if (missing.length) console.warn(`[zync] i18n: "${code}" is missing ${missing.join(', ')}`);
  }
}

function langSelect({ id, label, withSystem = false, compact = false }) {
  const value = withSystem ? state.settings.lang : resolvedLang();
  const options = [...(withSystem ? [['system', t.settings.system.languageSystem]] : []), ...LANGS];
  const aria = label ? ` aria-label="${esc(label)}" title="${esc(label)}"` : '';
  return `<div class="select-wrap${compact ? ' has-lead' : ''}">
      ${compact ? icon('languages', 'lead-icon') : ''}
      <select class="select${compact ? ' sm quiet' : ''}" id="${id}" data-change="lang"${aria}>
        ${options.map(([v, l]) => `<option value="${v}"${v === value ? ' selected' : ''}${v === 'system' ? '' : ` lang="${v}"`}>${esc(l)}</option>`).join('')}
      </select>
      ${icon('chevronDown')}
    </div>`;
}

/* ============================================================== login art */
/* Sonar ping on a grid (from Sentinnel v5), re-read for Zync: the core is the computer and the cells
   that light up as the ring passes are files arriving on demand (a stable subset, not every cell). */
const ART = { cols: 16, rows: 10, cx: 4, cy: 4, pitch: 24, reach: 168 };
const cellNoise = (c, r) => { const h = Math.sin(c * 12.9898 + r * 78.233) * 43758.5453; return h - Math.floor(h); };
function loginArt(paused) {
  const { cols, rows, cx, cy, pitch, reach } = ART;
  let cells = '';
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < cols; c++) {
      const d = Math.hypot(c - cx, r - cy);
      const o = Math.max(0.18, 1 - d / 12);
      const dist = d * pitch - 4;
      const scan = d > 0 && dist <= reach && cellNoise(c, r) < 0.72;
      const style = scan
        ? ` style="--o:${o.toFixed(2)};--peak:${(o + (1 - o) * Math.max(0.35, 1 - d / 7)).toFixed(2)};--t:${(0.75 * (dist - 8) / (reach - 8) - 1.06).toFixed(3)}"`
        : '';
      const cls = d === 0 ? 'hot core' : d < 2.2 ? 'hot' : d < 4.5 ? 'warm' : 'cold';
      cells += `<rect x="${c * pitch + 6}" y="${r * pitch + 6}" width="12" height="12" rx="3" class="${cls}${scan ? ' scan' : ''}" opacity="${o.toFixed(2)}"${style}/>`;
    }
  }
  const ox = cx * pitch + 12;
  const oy = cy * pitch + 12;
  return `<svg class="login-art${paused ? ' is-paused' : ''}" viewBox="0 0 ${cols * pitch} ${rows * pitch}" aria-hidden="true" focusable="false">`
    + `<circle class="art-halo" cx="${ox}" cy="${oy}" r="8" style="--grow:${(reach / 8).toFixed(2)}"/>${cells}</svg>`;
}

/* ================================================================ screens */
function loginScreen() {
  const s = state.login;
  const L = t.login;
  const busy = s === 'waiting';
  const artLabel = state.artPaused ? L.playArt : L.pauseArt;

  const signIn = `<button class="btn primary lg block" id="login-signin" data-action="login-start"${busy ? ' aria-busy="true" aria-disabled="true"' : ''}>
      ${busy ? '<span class="spinner" aria-hidden="true"></span>' : '<span class="g-tile"><img src="assets/brand/google-g.svg" alt=""></span>'}
      <span>${busy ? L.waiting : L.signIn}</span>
    </button>`;

  const waiting = `<div class="callout info">${icon('info')}<div>
        <p>${L.waitText}</p>
        <p class="countdown">${L.expiresIn} <span id="login-countdown">${fmtCountdown()}</span></p>
        <div class="callout-actions">
          <button class="btn secondary sm" id="login-reopen" data-action="login-reopen">${L.reopen}</button>
          <button class="btn secondary sm" id="login-copy" data-action="login-copy">${L.copyLink}</button>
        </div>
      </div></div>
      <button class="btn ghost justify-self-center" id="login-cancel" data-action="login-cancel">${L.cancel}</button>`;

  const error = `<div class="callout danger">${icon('alertCircle')}<div>
        <p class="font-semibold">${L.errorTitle}</p>
        <p>${L.errorText}</p>
        <div class="callout-actions"><button class="btn secondary sm" id="login-retry" data-action="login-start">${icon('refresh')}${L.retry}</button></div>
      </div></div>`;

  return `<div class="login">
    <div class="login-brand">
      ${brand('lg')}
      <div class="login-art-wrap">${loginArt(state.artPaused)}</div>
      <div class="login-pitch">
        <p class="type-headline">${L.pitchTitle}</p>
        <ul>${L.pitch.map((p) => `<li>${icon(p.icon)}<span><strong>${p.label}</strong> — ${p.text}</span></li>`).join('')}</ul>
      </div>
      <div class="login-brand-foot">
        <span>
          <img class="only-dark" src="assets/brand/sincro8-dark.svg" alt="Sincro8">
          <img class="only-light" src="assets/brand/sincro8-light.svg" alt="Sincro8">
        </span>
        <span class="login-brand-meta">
          <button class="btn ghost icon-btn sm art-toggle" id="art-toggle" data-action="art-toggle" aria-label="${artLabel}" title="${artLabel}">${icon(state.artPaused ? 'play' : 'pause')}</button>
          <span>${L.protoNote}</span>
        </span>
      </div>
    </div>
    <div class="login-panel">
      <div class="login-controls">${langSelect({ id: 'login-lang', label: L.langLabel, compact: true })}${themeButton()}${closeButton()}</div>
      <div class="login-form" data-enter>
        <h1 id="page-title" tabindex="-1">${L.title}</h1>
        <p class="lead">${L.lead}</p>
        ${s === 'error' ? error : signIn}
        ${busy ? waiting : ''}
        <p class="login-safety">${icon('lock')}<span>${L.safety}</span></p>
        ${busy ? '' : `<p class="type-body-sm text-tertiary">${L.trouble} <button class="text-link" id="login-copy-link" data-action="login-copy">${L.copyLoginLink}</button></p>`}
      </div>
    </div>
  </div>`;
}

function onboardingScreen() {
  const O = t.onboarding;
  const a = accountByEmail(PRIMARY_EMAIL) ?? demoData().accounts[0];
  const ob = state.onboarding;
  return `<div class="content">
      <div class="content-narrow stack" data-enter>
        ${pageHead(O.title, O.lead)}
        <section class="panel" aria-labelledby="ob-account-h">
          <div class="panel-head"><h2 id="ob-account-h">${O.accountCard}</h2></div>
          <div class="panel-body stack">
            <div class="flex items-center gap-3">
              <span class="avatar lg" aria-hidden="true">${esc(a.initials)}</span>
              <div class="min-w-0 flex-1">
                <p class="type-title-sm truncate">${esc(a.name)}</p>
                <p class="type-mono text-secondary truncate">${esc(a.email)}</p>
              </div>
              ${badge('success', O.connected)}
            </div>
            ${meter({ label: O.spaceUsed, value: t.common.of(fmtBytes(a.quotaUsed), fmtBytes(a.quotaTotal)), ratio: a.quotaUsed / a.quotaTotal })}
          </div>
        </section>
        <section class="panel">
          <div class="panel-head"><h2><label for="ob-mount">${O.mountCard}</label></h2></div>
          <div class="panel-body grid gap-2">
            <div class="flex gap-2">
              <input class="input mono" id="ob-mount" value="${esc(ob.mount)}" spellcheck="false" autocomplete="off" data-change="ob-mount" aria-describedby="ob-mount-help">
              <button class="btn secondary" id="ob-choose" data-action="choose-folder">${icon('folderOpen')}${O.choose}</button>
            </div>
            <p class="field-help" id="ob-mount-help">${O.mountHelp}</p>
          </div>
        </section>
        <section class="panel" aria-labelledby="ob-docs-h">
          <div class="panel-head"><h2 id="ob-docs-h">${O.docsCard}</h2></div>
          <div class="panel-body grid gap-2 justify-items-start">
            ${segmented({ name: 'ob-docs', labelledby: 'ob-docs-h', options: [['shortcut', t.docsMode.shortcut], ['export', t.docsMode.export]], value: ob.docsMode, change: 'ob-docs' })}
            <p class="field-help">${t.docsHelp[ob.docsMode]}</p>
          </div>
        </section>
        <section class="panel" aria-labelledby="ob-system-h">
          <div class="panel-head"><h2 id="ob-system-h">${O.systemCard}</h2></div>
          <div class="panel-body">${switchField({ id: 'ob-autostart', label: O.autostart, checked: ob.autostart, change: 'ob-autostart' })}</div>
        </section>
      </div>
    </div>
    <div class="content-foot">
      <button class="btn ghost" id="ob-back" data-action="go" data-route="login">${icon('chevronLeft')}${O.back}</button>
      <button class="btn primary" id="ob-finish" data-action="onboarding-finish">${O.finish}</button>
    </div>`;
}

function accountCard(a, i, count) {
  const A = t.accounts;
  const s = effectiveState(a);
  const ratio = a.quotaUsed / a.quotaTotal;
  const full = ratio >= 0.9;
  const open = state.openMenu === i;
  const note = t.accountNote[s];
  const noteTone = s === 'offline' ? 'text-warning-text' : 'text-danger-text';
  const label = full ? `${A.spaceUsed} <span class="font-medium text-warning-text">· ${A.nearlyFull}</span>` : A.spaceUsed;
  const pauseBtn = s === 'reauth'
    ? `<button class="btn primary sm" id="acct-${i}-reauth" data-action="account-reauth" data-index="${i}">${icon('key')}${A.reauth}</button>`
    : `<button class="btn secondary sm" id="acct-${i}-pause" data-action="account-pause" data-index="${i}">${icon(s === 'paused' ? 'play' : 'pause')}${s === 'paused' ? A.resume : A.pause}</button>`;
  const otherDocs = a.docsMode === 'shortcut' ? 'export' : 'shortcut';
  const menu = open ? `<div class="menu${i === count - 1 && count > 1 ? ' up' : ''}" id="acct-${i}-menu" role="menu" aria-labelledby="acct-${i}-more">
        <button class="menu-item" role="menuitem" tabindex="-1" id="acct-${i}-m-reauth" data-action="account-reauth" data-index="${i}">${icon('key')}${A.menu.reauth}</button>
        <button class="menu-item" role="menuitem" tabindex="-1" id="acct-${i}-m-cache" data-action="account-clear-cache" data-index="${i}">${icon('eraser')}${A.menu.clearCache}</button>
        <button class="menu-item" role="menuitem" tabindex="-1" id="acct-${i}-m-docs" data-action="account-docs" data-index="${i}">${icon('fileText')}${A.menu.docsTo(t.docsMode[otherDocs])}</button>
        <div class="menu-sep" role="separator"></div>
        <button class="menu-item is-danger" role="menuitem" tabindex="-1" id="acct-${i}-m-remove" data-action="account-remove" data-index="${i}">${icon('userMinus')}${A.menu.remove}</button>
      </div>` : '';

  return `<article class="panel is-row" aria-labelledby="acct-${i}-email">
    <div class="flex items-center gap-3">
      <span class="avatar md" aria-hidden="true">${esc(a.initials)}</span>
      <div class="min-w-0 flex-1">
        <h2 class="type-title-sm truncate" id="acct-${i}-email">${esc(a.email)}</h2>
        <p class="type-body-sm text-secondary truncate">${esc(a.name)}</p>
      </div>
      ${stateBadge(s)}
    </div>
    ${meter({ label, value: t.common.of(fmtBytes(a.quotaUsed), fmtBytes(a.quotaTotal)), ratio, tone: full ? 'warning' : '', name: `${A.spaceUsed}, ${a.email}` })}
    ${note ? `<p class="type-body-sm ${noteTone} flex items-center gap-2">${icon(s === 'offline' ? 'alertTriangle' : 'alertCircle')}${note}</p>` : ''}
    <div class="flex items-center gap-3">
      <div class="min-w-0 flex-1">
        <p class="type-mono-sm text-secondary truncate" title="${esc(a.mount)}">${esc(a.mount)}</p>
        <p class="type-body-sm text-tertiary">${A.docs(t.docsMode[a.docsMode])}</p>
      </div>
      <div class="flex items-center gap-2">
        <button class="btn secondary sm" id="acct-${i}-open" data-action="account-open" data-index="${i}">${icon('folderOpen')}${A.openFolder}</button>
        ${pauseBtn}
        <div class="menu-anchor">
          <button class="btn ghost icon-btn sm" id="acct-${i}-more" data-action="account-menu" data-index="${i}" aria-haspopup="menu" aria-expanded="${open}"${open ? ` aria-controls="acct-${i}-menu"` : ''} aria-label="${esc(A.more(a.email))}" title="${A.moreTitle}">${icon('more')}</button>
          ${menu}
        </div>
      </div>
    </div>
  </article>`;
}

function accountsScreen() {
  const A = t.accounts;
  const list = state.empty.accounts ? [] : state.accounts;
  const add = list.length ? `<button class="btn primary" id="accounts-add" data-action="go" data-route="login">${icon('plus')}${A.add}</button>` : '';
  const body = list.length
    ? list.map((a, i) => accountCard(a, i, list.length)).join('')
    : `<section class="panel">${emptyState({ icon: 'cloud', title: A.emptyTitle, text: A.emptyText,
        action: `<button class="btn primary" id="accounts-empty-cta" data-action="go" data-route="login"><span class="g-tile"><img src="assets/brand/google-g.svg" alt=""></span>${A.emptyCta}</button>` })}</section>`;
  return `<div class="content"><div class="stack" data-enter>${pageHead(A.title, A.lead, add)}${body}</div></div>`;
}

const ACTION_TONE = { uploaded: 'success', downloaded: 'success', moved: 'success', trash: '', conflict: 'warning' };

function activityScreen() {
  const V = t.activity;
  const f = state.activityFilter;
  const match = (x) => f === 'all' || x.account === f;
  const transfers = state.empty.activity ? [] : state.transfers.filter(match);
  const recent = state.recent.filter(match);
  const quotaAcct = accountByEmail('b.lima@example.org');
  const showQuota = !state.empty.activity && quotaAcct && match(quotaAcct);
  const options = [['all', V.all], ...state.accounts.map((a) => [a.email, shortEmail(a.email), a.email])];
  const filter = state.accounts.length > 1 ? segmented({ name: 'activity-filter', label: V.filterLabel, options, value: f, change: 'activity-filter' }) : '';

  const rows = transfers.map((tr) => {
    const paused = transferPaused(tr);
    const dirLabel = tr.dir === 'down' ? V.down : V.up;
    return `<li class="transfer">
      <span class="dir-tile ${tr.dir === 'down' ? 'text-info-text' : 'text-accent-text'}" title="${dirLabel}">${icon(tr.dir === 'down' ? 'arrowDown' : 'arrowUp')}<span class="sr-only">${dirLabel}</span></span>
      <div class="min-w-0">
        <p class="font-medium truncate">${esc(tr.name)}</p>
        <p class="type-mono-sm text-tertiary truncate">${esc(tr.path)}</p>
      </div>
      <div class="text-right type-mono-sm tabular whitespace-nowrap">
        <p class="text-secondary">${fmtPct(tr.done)} · ${fmtBytes(tr.size)}</p>
        <p class="text-tertiary">${paused ? V.paused : fmtSpeed(tr.speed)}</p>
      </div>
      ${meterTrack({ ratio: tr.done, thin: true, tone: paused ? 'muted' : '', name: tr.name, valuetext: t.common.of(fmtPct(tr.done), fmtBytes(tr.size)) })}
    </li>`;
  }).join('');

  const inProgress = `<section class="panel" aria-labelledby="act-progress-h">
      <div class="panel-head"><h2 id="act-progress-h">${V.inProgress}</h2>${transfers.length ? `<span class="panel-meta">${V.meta(transfers.length, state.queueCount)}</span>` : ''}</div>
      ${transfers.length
        ? `<ul class="row-list border-t border-border-subtle">${rows}</ul>
           <div class="panel-foot"><button class="btn ghost sm" id="act-pause-all" data-action="pause-all">${icon(state.syncPaused ? 'play' : 'pause')}${state.syncPaused ? V.resumeAll : V.pauseAll}</button></div>`
        : emptyState({ icon: 'checkCircle', title: V.emptyTitle, text: V.emptyText })}
    </section>`;

  const quota = showQuota ? `<div class="callout danger">${icon('alertCircle')}<div>
      <p>${V.quota(esc(quotaAcct.email), 'backup-2026.tar', fmtBytes(4.2e9))}</p>
      <div class="callout-actions">
        <button class="btn secondary sm" id="act-retry" data-action="retry-upload">${icon('refresh')}${V.retry}</button>
        <button class="text-link" id="act-manage" data-action="manage-storage">${V.manage}</button>
      </div>
    </div></div>` : '';

  const C = V.cols;
  const table = recent.length ? `<div class="table-wrap"><table class="data-table">
      <thead><tr><th scope="col">${C.time}</th><th scope="col">${C.file}</th><th scope="col">${C.action}</th><th scope="col">${C.account}</th></tr></thead>
      <tbody>${recent.map((r) => `<tr${r.state === 'warning' ? ' class="is-pending"' : ''}>
        <td class="type-mono-sm text-secondary whitespace-nowrap">${esc(fmtTime(r.time))}</td>
        <td><p class="flex items-center gap-2">${icon('file', 'text-tertiary')}<span>${esc(r.name)}</span></p>${r.state === 'warning' ? `<p class="type-body-sm text-tertiary mt-0.5 pl-[26px]">${V.conflictNote}</p>` : ''}</td>
        <td>${badge(ACTION_TONE[r.action] ?? '', V.actions[r.action])}</td>
        <td class="type-body-sm text-secondary">${esc(r.account)}</td>
      </tr>`).join('')}</tbody>
    </table></div>` : `<div class="panel-body"><p class="type-body-sm text-tertiary">${V.noRecent}</p></div>`;

  const recentCard = `<section class="panel" aria-labelledby="act-recent-h">
      <div class="panel-head"><h2 id="act-recent-h">${V.recent}</h2><span class="panel-meta">${V.recentMeta}</span></div>
      ${table}
    </section>`;

  return `<div class="content"><div class="stack" data-enter>${pageHead(V.title, V.lead, filter)}${inProgress}${quota}${recentCard}</div></div>`;
}

function offlineScreen() {
  const F = t.offline;
  const pins = state.empty.offline ? [] : state.pins;
  const offlineBytes = state.empty.offline ? 0 : pinnedBytes();
  const limit = state.settings.cacheLimitGib * 1e9;
  const add = `<button class="btn primary" id="offline-add" data-action="pins-open">${icon('plus')}${F.add}</button>`;

  const disk = `<section class="panel" aria-labelledby="off-disk-h">
      <div class="panel-head"><h2 id="off-disk-h">${F.diskCard}</h2></div>
      <div class="panel-body grid gap-4">
        <div class="grid grid-cols-2 gap-6">
          ${meter({ label: F.offlineMeter, value: fmtBytes(offlineBytes), ratio: offlineBytes / limit, tone: 'success' })}
          ${meter({ label: F.cacheMeter, value: t.common.of(fmtBytes(state.cache.used), fmtBytes(limit)), ratio: state.cache.used / limit, tone: state.cache.used > limit ? 'warning' : '' })}
        </div>
        <p class="type-body-sm text-tertiary">${F.diskNote} <a class="text-link" id="off-settings-link" href="#settings">${F.diskNoteLink}</a>.</p>
      </div>
    </section>`;

  const rows = pins.map((p, i) => {
    const ready = p.state === 'ready';
    return `<li class="pin-row">
      ${icon('folder')}
      <div class="min-w-0">
        <p class="type-mono truncate">${esc(p.path)}</p>
        <p class="type-body-sm text-tertiary truncate">${esc(p.account)}</p>
      </div>
      <span class="type-mono-sm text-secondary tabular whitespace-nowrap">${fmtBytes(p.size)}</span>
      <div class="pin-state">
        ${ready ? badge('success', F.ready) : badge('info', F.downloading(fmtPct(p.progress ?? 0)), true)}
        ${ready ? '' : meterTrack({ ratio: p.progress ?? 0, thin: true, name: p.path })}
      </div>
      <button class="btn ghost sm" id="pin-${i}-remove" data-action="pin-remove" data-index="${i}" aria-label="${esc(F.removeLabel(p.path))}">${F.remove}</button>
    </li>`;
  }).join('');

  const folders = `<section class="panel" aria-labelledby="off-folders-h">
      <div class="panel-head"><h2 id="off-folders-h">${F.foldersCard}</h2>${pins.length ? `<span class="panel-meta">${F.foldersMeta(pins.length)}</span>` : ''}</div>
      ${pins.length
        ? `<ul class="row-list border-t border-border-subtle">${rows}</ul>`
        : emptyState({ icon: 'hardDriveDownload', title: F.emptyTitle, text: F.emptyText,
            action: `<button class="btn secondary" id="offline-empty-add" data-action="pins-open">${icon('plus')}${F.add}</button>` })}
    </section>`;

  return `<div class="content"><div class="stack" data-enter>${pageHead(F.title, F.lead, add)}${disk}${folders}</div></div>`;
}

function settingsScreen() {
  const S = t.settings;
  const st = state.settings;
  const limit = st.cacheLimitGib * 1e9;
  const invalid = state.cacheLimitDraft != null;
  const card = (id, title, desc, body) => `<section class="panel" aria-labelledby="${id}-h">
      <div class="panel-head"><div><h2 id="${id}-h">${title}</h2>${desc ? `<p>${desc}</p>` : ''}</div></div>
      <div class="panel-body">${body}</div>
    </section>`;

  const cache = card('set-cache', S.cache.title, S.cache.desc, `<div class="grid gap-4">
      <div class="grid grid-cols-[180px_minmax(0,1fr)] gap-6 items-end">
        <div class="field">
          <label class="field-label" for="set-cache-limit">${S.cache.limit}</label>
          <input class="input tabular" type="number" inputmode="numeric" min="1" max="2000" step="1" id="set-cache-limit" data-change="cache-limit"
            value="${esc(invalid ? state.cacheLimitDraft : st.cacheLimitGib)}"${invalid ? ' aria-invalid="true" aria-describedby="set-cache-err"' : ''}>
        </div>
        ${meter({ label: S.cache.used(fmtBytes(state.cache.used)), value: fmtPct(state.cache.used / limit), ratio: state.cache.used / limit, tone: state.cache.used > limit ? 'warning' : '', name: S.cache.title })}
      </div>
      ${invalid ? `<p class="field-error" id="set-cache-err">${icon('alertCircle')}${S.cache.invalid}</p>` : ''}
      <div class="flex items-center gap-3">
        <button class="btn secondary" id="set-cache-clear" data-action="cache-clear">${icon('eraser')}${S.cache.clear}</button>
        <p class="field-help">${S.cache.clearHelp}</p>
      </div>
    </div>`);

  const sync = card('set-sync', S.sync.title, S.sync.desc, `<div class="grid gap-4 justify-items-start">
      <div class="field w-[240px]">
        <label class="field-label" for="set-poll">${S.sync.interval}</label>
        <div class="select-wrap">
          <select class="select" id="set-poll" data-change="poll">${S.sync.options.map(([v, l]) => `<option value="${v}"${v === st.pollInterval ? ' selected' : ''}>${l}</option>`).join('')}</select>
          ${icon('chevronDown')}
        </div>
      </div>
      ${switchField({ id: 'set-metered', label: S.sync.metered, checked: st.pauseOnMetered, change: 'metered' })}
    </div>`);

  const docs = card('set-docs', S.docs.title, S.docs.desc, `<div class="grid gap-2 justify-items-start">
      ${segmented({ name: 'set-docs', labelledby: 'set-docs-h', options: [['shortcut', t.docsMode.shortcut], ['export', t.docsMode.export]], value: st.docsMode, change: 'set-docs' })}
      <p class="field-help">${t.docsHelp[st.docsMode]}</p>
      <p class="field-help">${S.docs.note}</p>
    </div>`);

  const del = card('set-del', S.del.title, S.del.desc, `<div class="grid gap-3">
      <fieldset class="radio-list" aria-labelledby="set-del-h">
        <label class="check" for="set-del-trash"><input type="radio" name="set-del" id="set-del-trash" value="trash" data-change="delete-mode"${st.deleteMode === 'trash' ? ' checked' : ''}><span>${S.del.trash}</span></label>
        <label class="check" for="set-del-permanent"><input type="radio" name="set-del" id="set-del-permanent" value="permanent" data-change="delete-mode"${st.deleteMode === 'permanent' ? ' checked' : ''}><span>${S.del.permanent}</span></label>
      </fieldset>
      ${st.deleteMode === 'permanent' ? `<div class="callout warning">${icon('alertTriangle')}<div><p>${S.del.warn}</p></div></div>` : ''}
    </div>`);

  const system = card('set-system', S.system.title, '', `<div class="grid gap-4 justify-items-start">
      ${switchField({ id: 'set-autostart', label: S.system.autostart, checked: st.autostart, change: 'autostart' })}
      ${switchField({ id: 'set-notify', label: S.system.notifications, checked: st.notifications, change: 'notifications' })}
      <div class="grid gap-1.5">
        <span class="field-label" id="set-theme-label">${S.system.theme}</span>
        ${segmented({ name: 'set-theme', labelledby: 'set-theme-label', options: Object.entries(S.system.themes), value: st.theme, change: 'theme' })}
      </div>
      <div class="field w-[240px]">
        <label class="field-label" for="set-lang">${S.system.language}</label>
        ${langSelect({ id: 'set-lang', withSystem: true })}
      </div>
    </div>`);

  const about = card('set-about', S.about.title, '', `<div class="grid gap-2">
      <p class="type-mono text-secondary">${S.about.version}</p>
      <p class="flex flex-wrap gap-x-4 gap-y-1">
        <button class="text-link" id="about-logs" data-action="soon">${S.about.logs}</button>
        <button class="text-link" id="about-licenses" data-action="soon">${S.about.licenses}</button>
        <button class="text-link" id="about-report" data-action="soon">${S.about.report}</button>
      </p>
    </div>`);

  return `<div class="content"><div class="stack" data-enter>${pageHead(S.title, S.lead)}${cache}${sync}${docs}${del}${system}${about}</div></div>`;
}

function trayMenu(s) {
  const T = t.tray;
  const info = T.states[s];
  const head = {
    idle: `<p>${info.head}</p>`,
    syncing: `<p>${info.head}</p>${meterTrack({ ratio: 0.41, thin: true, name: T.syncProgress })}`,
    error: `<p class="is-danger">${info.head}</p>`,
    paused: `<p>${info.head}</p>`,
  }[s];
  const item = (id, ic, label, action, extra = '') =>
    `<button class="menu-item" role="menuitem" id="tray-${s}-${id}" data-action="${action}"${extra}>${icon(ic)}<span>${label}</span></button>`;
  const accounts = state.accounts.length ? state.accounts : demoData().accounts;
  return `<div class="tray-menu" role="menu" aria-label="${esc(T.menuLabel(info.label))}">
      <div class="tray-menu-head">${head}</div>
      <div class="menu-sep" role="separator"></div>
      <div class="has-sub">
        <button class="menu-item" role="menuitem" id="tray-${s}-open" aria-haspopup="menu">${icon('folderOpen')}<span>${T.openFolder}</span>${icon('chevronRight', 'chev')}</button>
        <div class="submenu" role="menu" aria-label="${T.openFolder}">
          ${accounts.map((a, i) => `<button class="menu-item" role="menuitem" id="tray-${s}-acct-${i}" data-action="open-mount" data-mount="${esc(a.mount)}"><span class="avatar" aria-hidden="true">${esc(a.initials)}</span><span>${esc(a.email)}</span></button>`).join('')}
        </div>
      </div>
      ${s === 'paused' ? item('toggle', 'play', T.resume, 'tray-resume') : item('toggle', 'pause', T.pause, 'tray-pause')}
      <div class="menu-sep" role="separator"></div>
      ${item('activity', 'activity', T.activity, 'go', ' data-route="activity"')}
      ${item('settings', 'sliders', T.settings, 'go', ' data-route="settings"')}
      <div class="menu-sep" role="separator"></div>
      ${item('quit', 'logOut', T.quit, 'tray-quit')}
    </div>`;
}

function trayScene() {
  const T = t.tray;
  const current = { synced: 'idle', syncing: 'syncing', paused: 'paused' }[globalState()];
  return `<div class="tray-scene" data-enter>
    <div><h1 id="page-title" tabindex="-1">${T.title}</h1><p class="mt-1 text-secondary">${T.lead}</p></div>
    <div class="plasma-panel" aria-hidden="true">
      <span class="plasma-launcher">${icon('grid')}</span>
      <span class="spacer"></span>
      <span class="plasma-icon">${icon('wifi')}</span>
      <span class="plasma-icon">${icon('volume')}</span>
      <span class="plasma-icon">${icon('battery')}</span>
      <span class="plasma-icon is-zync">${trayGlyph(current)}</span>
      <span class="plasma-clock">${fmtTime('14:32')}</span>
    </div>
    <div class="tray-cols">
      ${['idle', 'syncing', 'error', 'paused'].map((s) => `<section class="tray-col" aria-labelledby="tray-${s}-h">
        <div class="tray-col-head"><span class="tray-icon-tile">${trayGlyph(s)}</span><div><strong id="tray-${s}-h">${T.states[s].label}</strong><p>${T.iconNote}</p></div></div>
        ${trayMenu(s)}
      </section>`).join('')}
    </div>
  </div>`;
}

const SCREENS = { onboarding: onboardingScreen, accounts: accountsScreen, activity: activityScreen, offline: offlineScreen, settings: settingsScreen };

function railNav() {
  const items = [['accounts', 'users'], ['activity', 'activity'], ['offline', 'hardDriveDownload'], ['settings', 'sliders']];
  return `<nav class="rail" aria-label="${t.nav.label}">
    ${items.map(([r, ic]) => `<a class="nav-item" id="nav-${r}" href="#${r}"${state.route === r ? ' aria-current="page"' : ''}>${icon(ic)}<span>${t.nav[r]}</span></a>`).join('')}
    <div class="rail-foot">${globalBadge()}<span class="rail-version">${t.win.version}</span></div>
  </nav>`;
}

function windowFrame() {
  const r = state.route;
  if (r === 'login') return `<section class="win is-bare" aria-label="${t.windowLabel}">${loginScreen()}</section>`;
  const rail = r !== 'onboarding';
  return `<section class="win" aria-label="${t.windowLabel}">
    <header class="win-bar">
      ${brand()}
      <p class="win-title">${t.win.titles[r]}</p>
      <div class="win-actions">${themeButton()}${closeButton()}</div>
    </header>
    <div class="win-body${rail ? '' : ' no-rail'}">${rail ? railNav() : ''}${SCREENS[r]()}</div>
  </section>`;
}

/* ============================================================ page footer */
function reviewItems() {
  const R = t.review;
  const second = state.accounts[1] ?? state.accounts[0];
  switch (state.route) {
    case 'login': return [
      ['login-idle', R.idle, state.login === 'idle'], ['login-waiting', R.waiting, state.login === 'waiting'],
      ['login-error', R.error, state.login === 'error'], ['login-done', R.done]];
    case 'accounts': return [
      ['accounts-list', R.list, !state.empty.accounts && state.accounts.length > 0], ['accounts-empty', R.empty, state.empty.accounts || !state.accounts.length],
      ...(second && !state.empty.accounts ? [['accounts-cycle', R.secondState(t.accountState[effectiveState(second)])]] : []),
      ...(state.accounts.length && !state.empty.accounts ? [['accounts-remove', R.removeDialog]] : []),
      ['reset', R.reset]];
    case 'activity': return [
      ['activity-list', R.list, !state.empty.activity], ['activity-empty', R.empty, state.empty.activity],
      ['activity-conflict', R.conflictToast], ['activity-success', R.successToast], ['reset', R.reset]];
    case 'offline': return [
      ['offline-list', R.list, !state.empty.offline], ['offline-empty', R.empty, state.empty.offline],
      ['offline-add', R.addDialog], ['reset', R.reset]];
    case 'settings': return [['settings-permanent', R.permanent, state.settings.deleteMode === 'permanent']];
    default: return [];
  }
}

function pageFoot() {
  const items = reviewItems();
  const review = items.length ? `<div class="review" role="group" aria-label="${t.foot.reviewLabel}">
      <span class="review-label">${t.foot.review}</span>
      ${items.map(([key, label, pressed]) => `<button class="chip" id="rv-${key}" data-action="review" data-value="${key}"${pressed === undefined ? '' : ` aria-pressed="${pressed}"`}>${esc(label)}</button>`).join('')}
    </div>` : '';
  return `<p>${t.foot.line}</p>
    <nav aria-label="${t.foot.screensLabel}">${ROUTES.map((r) => `<a class="foot-link" id="foot-${r}" href="#${r}"${state.route === r ? ' aria-current="page"' : ''}>${t.routes[r]}</a>`).join('<span aria-hidden="true">·</span>')}</nav>
    ${review}`;
}

/* ================================================================= render */
let toastRegion;

function render({ enter = false, focus = null } = {}) {
  const active = document.activeElement;
  const prevFocus = active && active !== document.body && active.id ? active.id : null;
  const oldContent = $('#stage .content');
  const scrollTop = !enter && oldContent ? oldContent.scrollTop : 0;

  document.body.append(toastRegion); // rescue the toast region before the window is replaced
  $('#stage').innerHTML = state.route === 'tray' ? trayScene() : windowFrame();
  $('#page-foot').innerHTML = pageFoot();

  const win = $('#stage .win');
  if (win) { win.append(toastRegion); toastRegion.classList.remove('is-page'); } else { toastRegion.classList.add('is-page'); }

  const content = $('#stage .content');
  if (content) content.scrollTop = scrollTop;
  if (enter) $('[data-enter]')?.classList.add('is-entering');

  const target = focus ? $(focus) : prevFocus ? document.getElementById(prevFocus) : null;
  target?.focus({ preventScroll: !focus });
  if (content && !focus) content.scrollTop = scrollTop;
}

function routeFromHash() {
  const r = location.hash.replace(/^#/, '');
  return ROUTES.includes(r) ? r : 'login';
}
function go(route) {
  if (state.route === route && location.hash === '#' + route) return;
  location.hash = '#' + route;
}

addEventListener('hashchange', () => {
  const r = routeFromHash();
  if (location.hash !== '#' + r) history.replaceState(null, '', '#' + r);
  if (r !== 'login') { stopLoginTimers(); if (state.login === 'waiting') state.login = 'idle'; }
  state.openMenu = null;
  $('#dlg')?.close();
  state.route = r;
  render({ enter: true, focus: '#page-title' });
});

/* ================================================================= toasts */
const TOAST_ICON = { success: 'checkCircle', warning: 'alertTriangle', info: 'info', danger: 'alertCircle' };
let toastSeq = 0;
const toastActions = new Map();

function toast(tone, text, action) {
  const id = `toast-${++toastSeq}`;
  const el = document.createElement('div');
  el.className = `toast ${tone}`;
  el.id = id;
  el.innerHTML = `${icon(TOAST_ICON[tone])}<span class="toast-text">${esc(text)}</span>`
    + (action ? `<button class="btn ghost sm" id="${id}-action" data-action="toast-action" data-toast="${id}">${esc(action.label)}</button>` : '')
    + `<button class="btn ghost icon-btn sm" id="${id}-close" data-action="toast-close" data-toast="${id}" aria-label="${t.toast.close}" title="${t.toast.close}">${icon('x')}</button>`;
  if (action) toastActions.set(id, action.run);
  toastRegion.append(el);
  while (toastRegion.children.length > 3) dismissToast(toastRegion.firstElementChild.id);
  setTimeout(() => dismissToast(id), 6000);
}
function dismissToast(id) {
  const el = document.getElementById(id);
  if (!el) return;
  const hadFocus = el.contains(document.activeElement);
  el.remove();
  toastActions.delete(id);
  if (hadFocus) $('#page-title')?.focus();
}

/* ================================================================== login */
const timers = { login: null, countdown: null };
function fmtCountdown() {
  const left = Math.max(0, Math.round((state.loginDeadline - Date.now()) / 1000)) || 299;
  return `${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}`;
}
function stopLoginTimers() { clearTimeout(timers.login); clearInterval(timers.countdown); }
function startLogin({ auto = true } = {}) {
  stopLoginTimers();
  state.login = 'waiting';
  state.loginDeadline = Date.now() + 299_000;
  timers.countdown = setInterval(() => { const el = $('#login-countdown'); if (el) el.textContent = fmtCountdown(); }, 1000);
  if (auto) timers.login = setTimeout(finishLogin, 3000);
  render();
}
function finishLogin() {
  stopLoginTimers();
  state.login = 'idle';
  toast('success', t.toast.connected);
  if (state.route === 'onboarding') render(); else go('onboarding');
}

/* ================================================================ dialogs */
function openDialog(dialog) {
  state.openMenu = null;
  state.dialog = dialog;
  render();
  const root = $('#dialog-root');
  root.innerHTML = `<dialog class="modal" id="dlg" aria-labelledby="dlg-title" aria-describedby="dlg-desc">${dialogInner()}</dialog>`;
  const dlg = $('#dlg');
  dlg.addEventListener('close', () => {
    const opener = state.dialog?.opener;
    state.dialog = null;
    root.innerHTML = '';
    const el = (opener && document.getElementById(opener)) || $('#page-title');
    el?.focus();
  });
  dlg.showModal();
}
function closeDialog() { $('#dlg')?.close(); }
function refreshDialog() {
  const dlg = $('#dlg');
  if (!dlg) return;
  const focusId = document.activeElement?.id;
  const scroll = $('.modal-body', dlg)?.scrollTop ?? 0;
  dlg.innerHTML = dialogInner();
  const body = $('.modal-body', dlg);
  if (body) body.scrollTop = scroll;
  if (focusId) document.getElementById(focusId)?.focus();
}
function dialogInner() {
  const d = state.dialog;
  if (d.kind === 'remove') {
    const A = t.accounts;
    const a = state.accounts[d.index];
    return `<div class="modal-head"><h2 id="dlg-title" class="type-title-sm">${esc(A.removeTitle(a.email))}</h2>
        <p id="dlg-desc">${esc(A.removeText(fmtBytes(a.cacheUsed)))}</p></div>
      <div class="modal-foot">
        <button class="btn secondary" id="dlg-cancel" data-action="dialog-close" autofocus>${A.cancel}</button>
        <button class="btn danger" id="dlg-confirm" data-action="remove-confirm">${icon('trash')}${A.removeConfirm}</button>
      </div>`;
  }
  if (d.kind === 'pins') {
    const F = t.offline;
    const est = selectedNew().reduce((s, x) => s + x.size, 0);
    return `<div class="modal-head"><h2 id="dlg-title" class="type-title-sm">${F.dialogTitle}</h2>
        <p id="dlg-desc" class="type-body-sm">${F.dialogLead}</p>
        ${state.accounts.length > 1 ? `<div class="mt-4">${segmented({ name: 'dlg-account', label: F.accountLabel, options: state.accounts.map((a) => [a.email, a.email]), value: d.account, change: 'dlg-account' })}</div>` : ''}
      </div>
      <div class="modal-body"><ul class="tree" role="list">${(TREES[d.account] ?? []).map((n) => treeNode(n, 0, d.account)).join('')}</ul></div>
      <div class="modal-foot">
        <span class="note">${est > 0 ? F.estimate(fmtBytes(est)) : F.nothingSelected}</span>
        <button class="btn secondary" id="dlg-cancel" data-action="dialog-close">${F.cancel}</button>
        <button class="btn primary" id="dlg-confirm" data-action="pins-add"${est > 0 ? '' : ' disabled'}>${F.confirm}</button>
      </div>`;
  }
  return '';
}

/* Folder tree for the "add offline folder" dialog. */
const keyOf = (acc, path) => `${acc}|${path}`;
const isPinned = (acc, path) => state.pins.some((p) => p.account === acc && (path === p.path || path.startsWith(p.path + '/')));
function findNode(nodes, path) {
  for (const n of nodes) {
    if (n.path === path) return n;
    const hit = n.children && findNode(n.children, path);
    if (hit) return hit;
  }
  return null;
}
/* Newly checked folders, minus already-offline ones and minus children of a checked parent. */
function selectedNew() {
  const out = [];
  for (const key of state.dialog?.checked ?? []) {
    const [acc, path] = key.split('|');
    if (!accountByEmail(acc) || isPinned(acc, path)) continue;
    const coveredByParent = [...state.dialog.checked].some((k) => k !== key && k.startsWith(acc + '|') && path.startsWith(k.split('|')[1] + '/'));
    if (coveredByParent) continue;
    const node = findNode(TREES[acc] ?? [], path);
    if (node) out.push({ acc, path, size: node.size });
  }
  return out;
}
function treeNode(n, depth, acc) {
  const F = t.offline;
  const key = keyOf(acc, n.path);
  const kids = n.children?.length > 0;
  const open = state.dialog.expanded.has(key);
  const cid = `tree-${slug(key)}`;
  const toggle = kids
    ? `<button class="tree-toggle" id="${cid}-toggle" data-action="tree-toggle" data-key="${esc(key)}" aria-expanded="${open}" aria-label="${esc(F.subfolders(n.name))}">${icon('chevronRight')}</button>`
    : '<span class="tree-spacer"></span>';
  let label;
  if (n.size == null) {
    label = `<span class="tree-check">${icon(n.icon ?? 'folder')}<span class="font-medium">${esc(n.name)}</span></span>`;
  } else {
    const pinned = isPinned(acc, n.path);
    const checked = pinned || state.dialog.checked.has(key);
    label = `<label class="tree-check${pinned ? ' is-disabled' : ''}" for="${cid}">
        <input type="checkbox" id="${cid}" data-change="tree-check" data-key="${esc(key)}"${checked ? ' checked' : ''}${pinned ? ' disabled' : ''}>
        ${icon('folder')}<span class="truncate">${esc(n.name)}</span>${pinned ? badge('success', F.alreadyOffline) : ''}
      </label><span class="tree-size">${fmtBytes(n.size)}</span>`;
  }
  return `<li><div class="tree-row" style="--depth:${depth}">${toggle}${label}</div>${kids && open ? `<ul role="list">${n.children.map((c) => treeNode(c, depth + 1, acc)).join('')}</ul>` : ''}</li>`;
}

function openRemoveDialog(index, opener) {
  if (!state.accounts[index]) return;
  openDialog({ kind: 'remove', index, opener });
}
function openPinsDialog(opener) {
  if (!state.accounts.length) { toast('info', t.toast.needAccount); return; }
  const acc = state.accounts.some((a) => a.email === PRIMARY_EMAIL) ? PRIMARY_EMAIL : state.accounts[0].email;
  const expanded = new Set();
  for (const [email, roots] of Object.entries(TREES)) {
    const walk = (nodes) => nodes.forEach((n) => { if (n.children && !(email === PRIMARY_EMAIL && n.path === 'My Drive/Projetos')) { expanded.add(keyOf(email, n.path)); walk(n.children); } });
    walk(roots);
  }
  openDialog({ kind: 'pins', opener, account: acc, expanded, checked: new Set([keyOf(PRIMARY_EMAIL, 'My Drive/Sincro8/Comercial')]) });
}

/* ================================================================ actions */
function removeAccount(a) {
  state.accounts = state.accounts.filter((x) => x !== a);
  state.pins = state.pins.filter((p) => p.account !== a.email);
  state.transfers = state.transfers.filter((x) => x.account !== a.email);
  state.recent = state.recent.filter((x) => x.account !== a.email);
  state.cache.used = Math.max(0, state.cache.used - a.cacheUsed);
  if (state.activityFilter === a.email) state.activityFilter = 'all';
}
function resetDemo() {
  Object.assign(state, demoData(), { syncPaused: false, activityFilter: 'all', openMenu: null, cacheLimitDraft: null,
    empty: { accounts: false, activity: false, offline: false } });
}
function conflictToast() { toast('warning', t.toast.conflict, { label: t.toast.view, run: () => go('activity') }); }
const accountAt = (el) => state.accounts[Number(el.dataset.index)];

const actions = {
  go: (el) => go(el.dataset.route),
  'theme-toggle': () => setTheme(resolvedTheme() === 'dark' ? 'light' : 'dark'),
  'win-close': () => toast('info', t.toast.closeWindow),
  soon: () => toast('info', t.toast.soon),

  'login-start': () => startLogin(),
  'login-cancel': () => { stopLoginTimers(); state.login = 'idle'; render({ focus: '#login-signin' }); },
  'login-reopen': () => toast('info', t.toast.reopened),
  'login-copy': () => toast('success', t.toast.linkCopied),
  'art-toggle': () => { state.artPaused = !state.artPaused; render(); },

  'choose-folder': () => toast('info', t.toast.chooseFolder),
  'onboarding-finish': () => {
    const ob = state.onboarding;
    let a = accountByEmail(PRIMARY_EMAIL);
    if (!a) { a = demoData().accounts[0]; state.accounts.unshift(a); }
    a.mount = ob.mount;
    a.docsMode = ob.docsMode;
    state.empty.accounts = false;
    toast('success', t.toast.mounted(ob.mount));
    go('accounts');
  },

  'account-open': (el) => toast('info', t.toast.openFolder(accountAt(el).mount)),
  'account-pause': (el) => {
    const a = accountAt(el);
    const paused = effectiveState(a) === 'paused';
    if (paused) { a.state = a.prevState ?? 'synced'; if (state.syncPaused) state.syncPaused = false; } else { a.prevState = a.state; a.state = 'paused'; }
    toast('info', paused ? t.toast.accountResumed(a.email) : t.toast.accountPaused(a.email));
    render();
  },
  'account-menu': (el) => {
    const i = Number(el.dataset.index);
    state.openMenu = state.openMenu === i ? null : i;
    render({ focus: state.openMenu === i ? `#acct-${i}-menu [role="menuitem"]` : `#acct-${i}-more` });
  },
  'account-reauth': (el) => {
    const a = accountAt(el);
    state.openMenu = null;
    if (a.state === 'reauth' || a.state === 'error') a.state = 'syncing';
    toast('info', t.toast.reauth(a.email));
    render({ focus: `#acct-${el.dataset.index}-more` });
  },
  'account-clear-cache': (el) => {
    const a = accountAt(el);
    const freed = Math.max(0, a.cacheUsed - pinnedBytes(a.email));
    a.cacheUsed -= freed;
    state.cache.used = Math.max(0, state.cache.used - freed);
    state.openMenu = null;
    toast('success', freed > 0 ? t.toast.cacheCleared(fmtBytes(freed)) : t.toast.nothingToClear);
    render({ focus: `#acct-${el.dataset.index}-more` });
  },
  'account-docs': (el) => {
    const a = accountAt(el);
    a.docsMode = a.docsMode === 'shortcut' ? 'export' : 'shortcut';
    state.openMenu = null;
    toast('success', t.toast.docsChanged(a.email, t.docsMode[a.docsMode]));
    render({ focus: `#acct-${el.dataset.index}-more` });
  },
  'account-remove': (el) => openRemoveDialog(Number(el.dataset.index), `acct-${el.dataset.index}-more`),
  'remove-confirm': () => {
    const a = state.accounts[state.dialog.index];
    removeAccount(a);
    render();
    state.dialog.opener = state.accounts.length ? 'accounts-add' : 'accounts-empty-cta';
    closeDialog();
    toast('success', t.toast.removed(a.email));
  },
  'dialog-close': () => closeDialog(),

  'pause-all': () => {
    state.syncPaused = !state.syncPaused;
    toast('info', state.syncPaused ? t.toast.allPaused : t.toast.allResumed);
    render();
  },
  'retry-upload': () => toast('info', t.toast.retryUpload),
  'manage-storage': () => toast('info', t.toast.manageStorage),

  'pins-open': (el) => openPinsDialog(el.id),
  'pin-remove': (el) => {
    const p = state.pins[Number(el.dataset.index)];
    state.pins = state.pins.filter((x) => x !== p);
    const next = state.pins.length ? `#pin-${Math.min(Number(el.dataset.index), state.pins.length - 1)}-remove` : '#offline-empty-add';
    toast('success', t.toast.pinRemoved(p.path));
    render({ focus: next });
  },
  'tree-toggle': (el) => {
    const k = el.dataset.key;
    if (state.dialog.expanded.has(k)) state.dialog.expanded.delete(k); else state.dialog.expanded.add(k);
    refreshDialog();
  },
  'pins-add': () => {
    const sel = selectedNew();
    sel.forEach((s) => state.pins.push({ path: s.path, size: s.size, state: 'downloading', progress: 0, account: s.acc }));
    state.empty.offline = false;
    render();
    state.dialog.opener = 'offline-add';
    closeDialog();
    toast('success', t.toast.pinsAdded(sel.length));
  },

  'cache-clear': () => {
    const freed = Math.max(0, state.cache.used - pinnedBytes());
    state.cache.used -= freed;
    state.accounts.forEach((a) => { a.cacheUsed = Math.min(a.cacheUsed, pinnedBytes(a.email)); });
    toast('success', freed > 0 ? t.toast.cacheCleared(fmtBytes(freed)) : t.toast.nothingToClear);
    render();
  },

  'open-mount': (el) => toast('info', t.toast.openFolder(el.dataset.mount)),
  'tray-pause': () => { state.syncPaused = true; toast('info', t.toast.allPaused); render(); },
  'tray-resume': () => { state.syncPaused = false; toast('info', t.toast.allResumed); render(); },
  'tray-quit': () => toast('info', t.toast.quit),

  'toast-action': (el) => { const run = toastActions.get(el.dataset.toast); dismissToast(el.dataset.toast); run?.(); },
  'toast-close': (el) => dismissToast(el.dataset.toast),

  review: (el) => REVIEW[el.dataset.value]?.(el),
};

const STATE_CYCLE = ['syncing', 'offline', 'error', 'reauth', 'paused', 'synced'];
const REVIEW = {
  'login-idle': () => { stopLoginTimers(); state.login = 'idle'; render(); },
  'login-waiting': () => startLogin({ auto: false }),
  'login-error': () => { stopLoginTimers(); state.login = 'error'; render(); },
  'login-done': () => finishLogin(),
  'accounts-list': () => { if (!state.accounts.length) state.accounts = demoData().accounts; state.empty.accounts = false; render(); },
  'accounts-empty': () => { state.empty.accounts = true; state.openMenu = null; render(); },
  'accounts-cycle': () => {
    const a = state.accounts[1] ?? state.accounts[0];
    if (!a) return;
    state.syncPaused = false;
    a.state = STATE_CYCLE[(STATE_CYCLE.indexOf(a.state) + 1) % STATE_CYCLE.length];
    render();
  },
  'accounts-remove': (el) => openRemoveDialog(0, el.id),
  'activity-list': () => { state.empty.activity = false; render(); },
  'activity-empty': () => { state.empty.activity = true; render(); },
  'activity-conflict': () => conflictToast(),
  'activity-success': () => toast('success', t.toast.connected),
  'offline-list': () => { state.empty.offline = false; if (!state.pins.length) state.pins = demoData().pins; render(); },
  'offline-empty': () => { state.empty.offline = true; render(); },
  'offline-add': (el) => openPinsDialog(el.id),
  'settings-permanent': () => { state.settings.deleteMode = state.settings.deleteMode === 'permanent' ? 'trash' : 'permanent'; render(); },
  reset: () => { resetDemo(); render(); toast('info', t.toast.demoReset); },
};

const changes = {
  'ob-docs': (el) => { state.onboarding.docsMode = el.value; render(); },
  'ob-autostart': (el) => { state.onboarding.autostart = el.checked; },
  'ob-mount': (el) => { state.onboarding.mount = el.value.trim() || state.onboarding.mount; },
  'activity-filter': (el) => { state.activityFilter = el.value; render(); },
  'cache-limit': (el) => {
    const v = Number(el.value);
    if (Number.isInteger(v) && v >= 1 && v <= 2000) {
      state.cacheLimitDraft = null;
      state.settings.cacheLimitGib = v;
      state.cache.limit = v * 1e9;
    } else {
      state.cacheLimitDraft = el.value;
    }
    render();
  },
  poll: (el) => { state.settings.pollInterval = Number(el.value); },
  metered: (el) => { state.settings.pauseOnMetered = el.checked; },
  'set-docs': (el) => { state.settings.docsMode = el.value; render(); },
  'delete-mode': (el) => { state.settings.deleteMode = el.value; render(); },
  autostart: (el) => { state.settings.autostart = el.checked; },
  notifications: (el) => { state.settings.notifications = el.checked; },
  theme: (el) => setTheme(el.value),
  lang: (el) => setLang(el.value),
  'dlg-account': (el) => { state.dialog.account = el.value; refreshDialog(); },
  'tree-check': (el) => {
    const k = el.dataset.key;
    if (el.checked) state.dialog.checked.add(k); else state.dialog.checked.delete(k);
    refreshDialog();
  },
};

/* ========================================================= event wiring */
document.addEventListener('click', (e) => {
  const el = e.target.closest('[data-action]');
  if (state.openMenu != null && !e.target.closest('.menu-anchor')) {
    state.openMenu = null;
    if (!el) render();
  }
  if (!el) return;
  if (el.getAttribute('aria-disabled') === 'true') { e.preventDefault(); return; }
  const fn = actions[el.dataset.action];
  if (fn) { e.preventDefault(); fn(el, e); }
});

document.addEventListener('change', (e) => {
  const el = e.target.closest('[data-change]');
  if (el) changes[el.dataset.change]?.(el, e);
});

/* Menus: arrow keys move between items, Escape/Tab close the account menu and return focus. */
document.addEventListener('keydown', (e) => {
  const menu = e.target.closest('[role="menu"]');
  if (menu && ['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) {
    const items = [...menu.querySelectorAll(':scope > [role="menuitem"], :scope > .has-sub > [role="menuitem"]')];
    const i = items.indexOf(e.target);
    const next = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: items.length - 1 }[e.key];
    items[(next + items.length) % items.length]?.focus();
    e.preventDefault();
    return;
  }
  if (e.key === 'ArrowRight' && e.target.getAttribute('aria-haspopup') === 'menu' && e.target.closest('.has-sub')) {
    e.target.parentElement.querySelector('.submenu [role="menuitem"]')?.focus();
    e.preventDefault();
    return;
  }
  if (e.key === 'ArrowLeft' && e.target.closest('.submenu')) {
    e.target.closest('.has-sub').querySelector(':scope > [role="menuitem"]')?.focus();
    e.preventDefault();
    return;
  }
  if ((e.key === 'Escape' || e.key === 'Tab') && state.openMenu != null && e.target.closest('.menu')) {
    const i = state.openMenu;
    state.openMenu = null;
    e.preventDefault();
    render({ focus: `#acct-${i}-more` });
  }
});

/* =================================================================== init */
/* Tailwind's browser build only reads inline <style type="text/tailwindcss">, so theme.css is fetched
   and injected; the build watches for new style tags and recompiles. */
async function loadThemeCss() {
  try {
    const css = await fetch('theme.css', { cache: 'no-cache' }).then((r) => {
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      return r.text();
    });
    const style = document.createElement('style');
    style.type = 'text/tailwindcss';
    style.textContent = css;
    document.head.append(style);
  } catch (err) {
    console.error('[zync] could not load theme.css; serve this folder over HTTP (see README.md)', err);
    document.body.style.visibility = 'visible';
  }
}

function init() {
  toastRegion = document.getElementById('toasts');
  checkCatalogs();
  applyLang();
  applyTheme();
  loadThemeCss();
  setTimeout(() => { document.body.style.visibility = 'visible'; }, 3000); // never stay hidden if the CDN is unreachable
  if (!ROUTES.includes(location.hash.replace(/^#/, ''))) history.replaceState(null, '', '#login');
  state.route = routeFromHash();
  render({ enter: true });
}

init();
