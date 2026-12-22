// Watch: the Sync Hub's player. The hub runs core and passes streams on, so this page only
// shows lists and plays what the hub hands it. Its screens follow the TV and phone apps'
// (Theme.kt, OtherScreens.kt, BrowseScreen.kt, PhoneBrowse.kt). Every address here is relative,
// so the app works under whatever path a reverse proxy gives the hub. See docs/WATCH.md.
'use strict';

const app = document.getElementById('app');
const KINDS = { live: 'LiveTV', movie: 'Movies', series: 'Series' };
const ICONS = { live: 'live.svg', movie: 'movies.svg', series: 'series.svg' };
/** How many rows or posters to draw at a time, so a 7,000-channel category opens quickly. */
const PAGE = 240;
const PING_EVERY = 10000;
/** As on the TV, a category's first channel previews only once the viewer stays on it. */
const SETTLE_MS = 2500;
const FAVOURITES = '@favourites';
const RECENT = '@recent';
const ALL = '@all';

const state = { home: null, playlist: null };
/** The last stop's report to the hub, which a page waits for before showing where things got to. */
let stopping = Promise.resolve();

class Halt extends Error {}

// ---- Words, in the language of the hub's Device Settings (core's i18n) ----

/** Translations from the English, which is the key. Empty for English. */
let WORDS = {};
/** `english` in the language shown, or as it is when there is no translation. */
const t = (english) => (typeof english === 'string' && WORDS[english]) || english;
/** A sentence with {name} marks, translated, then filled. */
const tf = (template, values = {}) => t(template).replace(/\{(\w+)\}/g, (mark, name) => (name in values ? String(values[name]) : mark));

async function loadWords() {
  try {
    const reply = await fetch('../api/words', { cache: 'no-store', credentials: 'same-origin' });
    const answer = await reply.json();
    WORDS = answer.words || {};
    document.documentElement.lang = answer.language || 'en';
  } catch (_) {
    WORDS = {};
  }
}

/** Labels longer than this are sentences, which wrap, so they keep their size (core's FIT_LONGEST). */
const FIT_LONGEST = 36;
let measurer;
/** How much of its size a translated label keeps, so it is no wider than its English. */
function fitScale(english, shown) {
  if (english === shown || english.length > FIT_LONGEST) return 1;
  measurer = measurer || document.createElement('canvas').getContext('2d');
  measurer.font = `16px ${getComputedStyle(document.body).fontFamily}`;
  const wide = measurer.measureText(shown).width;
  const narrow = measurer.measureText(english).width;
  // Up to 8% wider fits the padding round it (core's FIT_SLACK); never below 70% (FIT_SMALLEST).
  const room = narrow * 1.08;
  return wide > room && narrow > 0 ? Math.max(room / wide, 0.7) : 1;
}

/** A text child of h(): translated, and shrunk inside its element when wider than the English. */
function words(english) {
  const shown = t(english);
  const scale = fitScale(english, shown);
  if (scale >= 1) return document.createTextNode(shown);
  const span = document.createElement('span');
  span.textContent = t(shown);
  // Through the CSSOM, which the page's policy allows where inline styles are not.
  span.style.fontSize = `${scale.toFixed(3)}em`;
  return span;
}

/** Attributes that people read, which h() translates too. */
const SPOKEN = new Set(['placeholder', 'title', 'aria-label', 'alt']);

// ---- Small helpers ----

function h(tag, props, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props || {})) {
    if (value == null || value === false) continue;
    if (key === 'class') el.className = value;
    else if (key === 'text') el.textContent = t(value);
    else if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
    else el.setAttribute(key, value === true ? '' : SPOKEN.has(key) ? t(value) : value);
  }
  for (const child of children.flat(Infinity)) {
    if (child == null || child === false) continue;
    el.append(child instanceof Node ? child : typeof child === 'string' ? words(child) : document.createTextNode(String(child)));
  }
  return el;
}

/** replaceChildren with arrays flattened and empty parts left out. */
function fill(el, ...children) {
  el.replaceChildren(...children.flat(Infinity).filter((child) => child != null && child !== false));
}

function remember(key, value) {
  try {
    if (value == null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch (_) { /* Private browsing: nothing is kept, which is fine. */ }
}

function recall(key) {
  try { return localStorage.getItem(key); } catch (_) { return null; }
}

/** The phone layouts, as Device.kt's Phone form: a narrow screen. */
// A phone turned on its side is still a phone (#107): narrow, or a touch screen under 500
// pixels tall. watch.css uses the same query.
const PHONE = '(max-width: 699px), (pointer: coarse) and (max-height: 499px)';
const phone = () => window.matchMedia(PHONE).matches;
const touch = () => window.matchMedia('(pointer: coarse)').matches;

let toastTimer;
function toast(message) {
  document.querySelector('.toast')?.remove();
  const el = h('div', { class: 'toast', role: 'status' }, message);
  document.body.append(el);
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.remove(), 5000);
}

async function api(path, body) {
  let answer;
  try {
    answer = await fetch(`../api/${path}`, {
      method: body === undefined ? 'GET' : 'POST',
      headers: body === undefined ? {} : { 'Content-Type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
      credentials: 'same-origin',
      cache: 'no-store',
    });
  } catch (_) {
    throw new Error('The Sync Hub did not answer. Check that it is running and this device can reach it.');
  }
  let data = {};
  try { data = await answer.json(); } catch (_) { /* An empty answer. */ }
  if (answer.status === 401 && path !== 'login') {
    showSignIn();
    throw new Halt();
  }
  if (!answer.ok) {
    const error = new Error(data.error || tf('The Sync Hub answered {status}.', { status: answer.status }));
    error.status = answer.status;
    error.locked = Boolean(data.locked);
    throw error;
  }
  return data;
}

/** A question about the open playlist. */
const ask = (path, extra) => api(`watch/${path}`, { playlist: state.playlist?.id, ...extra });

/** Asks for the PIN when the hub says something is locked, then tries once more. */
async function withPin(work) {
  try {
    return await work();
  } catch (error) {
    if (!error.locked) throw error;
    if (!(await askPin())) throw new Halt();
    return work();
  }
}

function report(error) {
  if (!(error instanceof Halt)) toast(error.message || String(error));
}

function clock(seconds) {
  const when = new Date(seconds * 1000);
  return when.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit', hour12: !state.home?.clock24 });
}

function duration(seconds) {
  const whole = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor((whole % 3600) / 60);
  const secs = String(whole % 60).padStart(2, '0');
  return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${secs}` : `${minutes}:${secs}`;
}

/** The logo: its mark, and the wordmark in the page's own condensed font. */
function wordmark(large) {
  return h('div', { class: large ? 'wordmark large' : 'wordmark', role: 'img', 'aria-label': 'OpenIPTV' },
    h('img', { src: 'mark.svg', alt: '' }), h('span', {}, document.createTextNode('Open')), h('span', { class: 'iptv' }, 'IPTV'));
}

const icon = (name, extra = '') => h('img', { class: `icon ${extra}`, src: name, alt: '' });

// ---- Views, with the browser's (and Android's) Back ----

const stack = [];

function draw() {
  const view = stack[stack.length - 1];
  app.replaceChildren(view.el);
  view.shown?.();
}

function open(view) {
  stack[stack.length - 1]?.hidden?.();
  stack.push(view);
  history.pushState({ depth: stack.length }, '');
  draw();
}

function start(view) {
  while (stack.length) stack.pop().leave?.();
  stack.push(view);
  history.replaceState({ depth: 1 }, '');
  draw();
}

/** Swaps the view on top for another, without growing Back, as the section tabs do. */
function swap(view) {
  stack.pop()?.leave?.();
  stack.push(view);
  draw();
}

function back() {
  if (stack.length > 1) history.back();
}

window.addEventListener('popstate', () => {
  if (stack.length <= 1) {
    // Back on Home stays there, as the TV's Home does.
    history.pushState({ depth: 1 }, '');
    return;
  }
  stack.pop().leave?.();
  draw();
});

// ---- Top bars ----

function profileButton() {
  const home = state.home;
  const initial = (home.name || '?').trim().charAt(0).toUpperCase();
  return h('button', { class: 'circle profile', title: home.name, 'aria-label': tf('{name}: menu', { name: home.name }), onclick: (event) => {
    event.stopPropagation();
    toggleMenu();
  } }, home.picture ? h('img', { src: home.picture, alt: '' }) : initial);
}

/** On a phone the menu sits behind a burger, as PhoneMenu does. */
function menuButton() {
  return h('button', { class: 'circle burger', 'aria-label': 'Menu', onclick: (event) => { event.stopPropagation(); toggleMenu(); } }, h('span'), h('span'), h('span'));
}

function toggleMenu() {
  const existing = document.querySelector('.menu');
  if (existing) return existing.remove();
  const close = () => menu.remove();
  const menu = h('div', { class: 'menu', role: 'menu' },
    h('div', { class: 'who' }, state.home.picture ? h('img', { src: state.home.picture, alt: '' }) : null, h('span', {}, state.home.name), h('small', {}, state.home.hub)),
    h('button', { role: 'menuitem', onclick: () => { close(); start(homeView()); } }, 'Home'),
    h('button', { role: 'menuitem', onclick: () => { close(); open(playlistsView()); } }, 'Playlists'),
    // Every login reaches the hub's page, though a profile that is not an admin changes little there (#62).
    h('button', { role: 'menuitem', onclick: () => { location.href = '../'; } }, 'Sync Hub Admin'),
    h('button', { role: 'menuitem', onclick: () => { close(); signOut(); } }, 'Sign Out'));
  document.body.append(menu);
  setTimeout(() => document.addEventListener('click', function away(event) {
    if (!menu.contains(event.target)) {
      menu.remove();
      document.removeEventListener('click', away);
    }
  }), 0);
}

/** The arrow back on a sub-screen, as the apps' TopBar has on touch screens. */
function backArrow() {
  return h('button', { class: 'back', 'aria-label': 'Back', onclick: back }, h('span'));
}

// Esc goes back, as on the desktop app, unless something on top of the screen takes it first.
document.addEventListener('keydown', (event) => {
  if (event.key !== 'Escape' || event.defaultPrevented) return;
  const open = document.querySelector('.menu, .sheet, .dialog-back, .results:not(.hidden)');
  if (open) {
    if (!open.classList.contains('dialog-back')) open.classList.contains('results') ? open.classList.add('hidden') : open.remove();
    return;
  }
  if (event.target.matches?.('input, select, textarea') && event.target.value) return;
  back();
});

/** A sub-screen's bar: the mark, then "| Title", as the TV's. */
function titleBar(title) {
  return h('header', { class: 'bar' },
    backArrow(),
    h('button', { class: 'mark-button', 'aria-label': 'Home', onclick: () => start(homeView()) }, h('img', { class: 'mark', src: 'mark.svg', alt: '' })),
    h('h1', {}, h('span', { class: 'pipe' }, '|'), title),
    h('span', { class: 'grow' }),
    profileButton());
}

/** A section's bar: the mark, LiveTV, Movies, and Series as pills, then Search on Live TV,
 * the playlist button, and the profile. */
function sectionBar(kind, extra) {
  const tabs = h('nav', { class: 'tabs' }, Object.entries(KINDS).map(([key, label]) =>
    h('button', { class: key === kind ? 'pill on' : 'pill', 'aria-current': key === kind ? 'page' : null, onclick: () => {
      if (key !== kind) swap(sectionView(key));
    } }, label)));
  return h('header', { class: 'bar section-bar' },
    touch() ? h('button', { class: 'back', 'aria-label': 'Back', onclick: back }, h('span')) : null,
    phone() ? null : h('button', { class: 'mark-button', 'aria-label': 'Home', onclick: () => start(homeView()) }, h('img', { class: 'mark', src: 'mark.svg', alt: '' })),
    tabs,
    h('span', { class: 'grow' }),
    extra || null,
    phone() ? menuButton() : [
      h('button', { class: 'circle', title: 'Playlists', 'aria-label': 'Playlists', onclick: () => open(playlistsView()) }, icon('playlist.svg', 'white')),
      profileButton(),
    ]);
}

function searchField(placeholder, value, oninput, onenter) {
  const empty = () => { input.value = ''; input.dispatchEvent(new Event('input')); };
  const input = h('input', { type: 'search', placeholder, value: value || '', 'aria-label': placeholder, autocomplete: 'off', oninput: (event) => {
    clear.hidden = !input.value;
    oninput?.(event);
  }, onkeydown: (event) => {
    if (event.key === 'Enter') onenter?.(input.value.trim());
    if (event.key === 'Escape') empty();
  } });
  // A round × at the right empties the box (#82), the same in every browser.
  const clear = h('button', { type: 'button', class: 'clear', title: 'Clear', 'aria-label': 'Clear', onclick: (event) => {
    event.preventDefault();
    empty();
    input.focus();
  } });
  clear.hidden = !input.value;
  return h('label', { class: 'search' }, h('span', { class: 'lens', 'aria-hidden': 'true' }), input, clear);
}

// ---- Signing in ----

async function boot() {
  if ('serviceWorker' in navigator && window.isSecureContext) {
    navigator.serviceWorker.register('sw.js').catch(() => {});
  }
  try {
    const info = await api('info');
    if (!info.logged_in) return showSignIn(info);
    await showHome();
  } catch (error) {
    if (error instanceof Halt) return;
    fill(app, h('div', { class: 'signin' }, wordmark(true),
      h('p', { class: 'problem' }, error.message),
      h('button', { class: 'button primary', onclick: () => location.reload() }, 'Try Again')));
  }
}

function showSignIn(info) {
  const problem = h('p', { class: 'problem', role: 'alert' });
  const name = h('input', { class: 'field', autocomplete: 'username', autocapitalize: 'none', required: true });
  const password = h('input', { class: 'field', type: 'password', autocomplete: 'current-password', required: true });
  const submit = h('button', { class: 'button primary', type: 'submit' }, 'Sign In');
  const form = h('form', { class: 'signin', onsubmit: async (event) => {
    event.preventDefault();
    submit.disabled = true;
    problem.textContent = '';
    try {
      const login = name.value.trim();
      await api('login', { username: login, password: password.value });
      await showHome();
      browserWarning(login);
    } catch (error) {
      problem.textContent = t(error.message);
    } finally {
      submit.disabled = false;
    }
  } },
  wordmark(true),
  info?.needs_setup
    ? h('p', {}, 'This Sync Hub is not set up yet. Choose its login on its admin page first.')
    : h('p', {}, 'Sign in with your profile on this Sync Hub, or with its admin login.'),
  h('label', {}, 'Username', name),
  h('label', {}, 'Password', password),
  problem,
  submit);
  start({ el: form, shown: () => name.focus() });
}

/**
 * Said at every sign-in (#63), until "don't show again" is ticked for this login in this browser:
 * browsers cannot play every stream the apps can.
 */
function browserWarning(login, { always = false } = {}) {
  const key = `watch.warned.${login.toLowerCase()}`;
  const warned = recall(key) === '1';
  if (warned && !always) return;
  // Opened again from Change Playlist's sign (#76), the box shows what was chosen and can be unticked.
  const tick = h('input', { type: 'checkbox' });
  tick.checked = warned;
  const close = () => {
    remember(key, tick.checked ? '1' : null);
    backdrop.remove();
  };
  const ok = h('button', { class: 'button primary', onclick: close }, 'OK');
  const backdrop = h('div', { class: 'dialog-back' },
    h('div', { class: 'dialog warning', role: 'alertdialog', 'aria-label': 'Browser limitations' },
      // The check box sits under the words, level with them rather than with the sign (#63).
      h('div', { class: 'warning-body' }, h('span', { class: 'warning-mark', 'aria-hidden': 'true' }, '⚠︎'),
        h('div', { class: 'warning-words' },
          h('p', { class: 'warning-text' }, 'Due to web browser limitations, some streams may not play properly. If a video fails to start, nothing is broken—just choose a different stream to watch.'),
          h('label', { class: 'check' }, tick, "I understand, don't show again."))),
      h('div', { class: 'buttons' }, ok)));
  document.body.append(backdrop);
  ok.focus();
}

async function signOut() {
  try { await api('logout', {}); } catch (_) { /* Signed out either way. */ }
  showSignIn();
}

// ---- Home ----

async function loadHome() {
  const home = await api('watch/home', {});
  state.home = home;
  const saved = recall('watch.playlist');
  state.playlist = home.playlists.find((playlist) => playlist.id === saved) || state.playlist && home.playlists.find((playlist) => playlist.id === state.playlist.id) || home.playlists[0] || null;
}

async function showHome() {
  await loadHome();
  start(homeView());
}

function homeView() {
  const home = state.home;
  const results = h('div', { class: 'results hidden', role: 'listbox' });
  let searchTimer;
  let asked = '';
  const runSearch = async (text) => {
    clearTimeout(searchTimer);
    asked = text;
    if (text.length < 2 || !state.playlist) return results.classList.add('hidden');
    fill(results, h('p', { class: 'muted' }, 'Searching…'));
    results.classList.remove('hidden');
    try {
      const answer = await ask('search', { query: text });
      if (asked !== text) return;
      if (!answer.sections.length) return fill(results, h('p', { class: 'muted' }, 'Nothing matches.'));
      fill(results, answer.sections.map((section) => h('button', { class: 'result', role: 'option', onclick: () => {
        results.classList.add('hidden');
        open(sectionView(section.kind, { query: text, count: section.count }));
      } }, icon(ICONS[section.kind], 'white small'), h('span', {}, KINDS[section.kind]), h('span', { class: 'count' }, section.count))));
    } catch (error) {
      if (asked === text) fill(results, h('p', { class: 'problem' }, error instanceof Halt ? '' : error.message));
    }
  };
  // A panel's first search downloads its whole lists, so wait for a pause in typing.
  const search = searchField('Search', '', (event) => {
    clearTimeout(searchTimer);
    const text = event.target.value.trim();
    if (!text) { asked = ''; return results.classList.add('hidden'); }
    searchTimer = setTimeout(() => runSearch(text), 700);
  }, runSearch);
  const searchBox = h('div', { class: 'home-search' }, search, results);

  const tile = (kind, extra) => h('button', { class: `tile ${extra || ''}`, onclick: () => openSection(kind) },
    h('img', { src: ICONS[kind], alt: '' }), h('span', {}, KINDS[kind]));
  const bar = (label, image, onclick) => h('button', { class: 'home-bar', onclick },
    icon(image, 'white'), h('span', {}, label));
  const bars = [
    bar('Playlists', 'playlist.svg', () => open(playlistsView())),
    bar('Catch Up', 'catchup.svg', () => openSection('catchup')),
    bar('Favourites', 'favourites.svg', () => openSection('favourites')),
  ];
  const timeLine = h('strong', {});
  const dateLine = h('span', { class: 'teal' }, home.today);
  const tick = () => { timeLine.textContent = new Date().toLocaleTimeString([], { hour: 'numeric', minute: '2-digit', hour12: !home.clock24 }); };
  tick();
  const ticker = setInterval(tick, 15000);

  const noPlaylists = h('p', { class: 'empty' }, home.admin
    ? 'This Sync Hub has no playlists yet. Add one on its admin page.'
    : 'No playlists are shared with your profile yet. Add one on the Sync Hub admin page, or ask whoever runs it.');
  const body = phone()
    ? h('div', { class: 'home phone-home' },
      home.playlists.length ? [searchBox, tile('live', 'wide'), h('div', { class: 'pair' }, tile('movie'), tile('series')), bars] : noPlaylists,
      installHint(),
      h('footer', { class: 'home-footer phone' }, h('span', { class: 'version' }, home.version)))
    : h('div', { class: 'home' },
      home.playlists.length
        ? h('div', { class: 'home-grid' }, tile('live', 'big'), h('div', { class: 'right' }, h('div', { class: 'pair' }, tile('movie'), tile('series')), h('div', { class: 'bars' }, bars)))
        : noPlaylists,
      installHint(),
      h('footer', { class: 'home-footer' },
        h('div', { class: 'left' },
          h('div', {}, h('strong', {}, 'Active Playlist: '), h('span', { class: 'teal' }, state.playlist?.name || 'None')),
          state.playlist?.expires ? h('div', {}, h('strong', {}, 'Playlist Expires: '), h('span', { class: 'teal' }, state.playlist.expires)) : null),
        h('span', { class: 'version' }, home.version),
        h('div', { class: 'right' }, timeLine, dateLine)));
  const bar0 = phone()
    // The profile's picture beside the burger, so a phone shows whose Watch this is (#61).
    ? h('header', { class: 'bar' }, wordmark(), h('span', { class: 'grow' }), profileButton(), menuButton())
    : h('header', { class: 'bar home-bar-top' }, wordmark(), h('span', { class: 'grow' }), home.playlists.length ? searchBox : null, profileButton());
  return { el: h('div', { class: 'screen' }, bar0, body), leave: () => clearInterval(ticker) };
}

/** On an iPhone or iPad in Safari, say how to put Watch on the home screen. */
function installHint() {
  const standalone = window.navigator.standalone || window.matchMedia('(display-mode: standalone)').matches;
  const apple = /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.userAgent.includes('Macintosh') && 'ontouchend' in document);
  if (standalone || !apple || recall('watch.installHint') === 'done') return null;
  const hint = h('div', { class: 'install' },
    h('strong', {}, 'Put OpenIPTV on your home screen: '),
    'tap Share, then Add to Home Screen. It then opens full screen, like an app. ',
    h('button', { class: 'button', onclick: () => { remember('watch.installHint', 'done'); hint.remove(); } }, 'Got It'));
  return hint;
}

// ---- Playlists ----

function playlistsView() {
  // The connected playlist leads, then those in use, as in the apps (#63).
  const ordered = () => [...state.home.playlists].sort((a, b) =>
    (b.id === state.playlist?.id) - (a.id === state.playlist?.id) || !!b.in_use - !!a.in_use);
  const rows = () => ordered().map((playlist) => {
    const active = playlist.id === state.playlist?.id;
    return h('button', { class: active ? 'playlist-row active' : 'playlist-row', onclick: () => {
      // Someone else uses every connection, or stopped less than two minutes ago (#64).
      if (!active && playlist.in_use?.full) {
        return toast(tf('In use by {users}. It is free two minutes after they stop watching.', { users: playlist.in_use.users }));
      }
      state.playlist = playlist;
      remember('watch.playlist', playlist.id);
      start(homeView());
    } },
    h('span', { class: 'names' }, h('strong', {}, playlist.name), h('span', { class: 'hub-note' }, 'From the Sync Hub'), playlist.expires ? h('span', { class: 'muted' }, `Expires ${playlist.expires}`) : null),
    // Who uses it elsewhere, in red beside the connection, as in the apps (#57).
    playlist.in_use ? h('span', { class: 'in-use', title: tf('In use by {users}', { users: playlist.in_use.users }) }, h('span', { class: 'person' }),
      phone() ? tf('In-Use by: {names}', { names: playlist.in_use.names }) : tf('In use by {users}', { users: playlist.in_use.users })) : null,
    active ? h('span', { class: 'connected' }, h('span', { class: 'tick' }, '✓'), 'Connected') : null);
  });
  // Asks again as the page opens, so the pills say who is watching now.
  api('watch/home', {}).then((home) => {
    if (!home?.playlists) return;
    state.home = home;
    const list = body.querySelector('.playlist-list');
    if (list) list.replaceChildren(...rows());
  }).catch(() => {});
  const body = h('div', { class: 'playlists' },
    h('div', { class: 'playlists-head' }, h('h2', {}, 'Sync Hub Playlists'), limitsSign()),
    state.home.playlists.length ? h('div', { class: 'playlist-list' }, rows()) : h('p', { class: 'empty' }, 'No playlists are shared with you yet.'),
    h('p', { class: 'muted' }, 'Playlists are added on the Sync Hub\'s admin page.'));
  return { el: h('div', { class: 'screen' }, titleBar('Change Playlist'), body) };
}

/**
 * The warning sign at the right of Change Playlist's heading (#76): its words show on hover, or on a
 * tap's focus, and a click opens the sign-in's dialog again, where "don't show again" can be unticked.
 */
function limitsSign() {
  return h('button', { class: 'limits-sign', 'aria-label': 'Browser limitations', onclick: () => browserWarning(state.home?.name || '', { always: true }) },
    h('span', { class: 'warning-mark', 'aria-hidden': 'true' }, '⚠︎'),
    h('span', { class: 'bubble' },
      h('span', {}, 'Due to web browser limitations, some streams may not play properly. If a video fails to start, nothing is broken—just choose a different stream to watch.'),
      h('em', {}, 'Click for the dialogue.')));
}

// ---- Sections ----

function openSection(kind) {
  if (!state.playlist) return toast('Choose a playlist first.');
  if (kind === 'catchup') return open(catchUpView());
  // Every section's favourites on one page, as the apps' Favourites (#67).
  if (kind === 'favourites') return open(favouritesView());
  open(sectionView(kind));
}

/**
 * Live TV, Movies, or Series: categories at the left, then the channels and the preview, or the
 * titles. `query` comes from Home's search box: the section opens on All, listing the matches.
 */
function sectionView(kind, { query = '', category: wanted = null, channel = null } = {}) {
  const playlist = state.playlist;
  const remembered = `watch.category.${playlist.id}.${kind}`;
  let categories = [];
  let current = null;
  let items = [];
  let find = kind === 'live' ? '' : query;
  let search = query;
  let order = recall('watch.order') || 'latest';
  // The Genre choice (#78), '' for every genre.
  let genre = '';
  let genreTimer;
  // A category whose genres were still coming when a details page covered the list.
  let genresPaused = null;
  let asRows = recall('watch.rows') === '1';
  let settleTimer;
  let preview = null;
  let categoryFilter = '';

  const categoryList = h('div', { class: 'category-list' });
  const categoryColumn = h('nav', { class: 'categories', 'aria-label': 'Categories' },
    searchField('Search Category', '', (event) => { categoryFilter = event.target.value.trim().toLowerCase(); drawCategories(); }),
    categoryList);
  const chooseButton = h('button', { class: 'button choose', onclick: () => openSheet() }, 'Categories');
  const findBox = kind === 'live' ? null : searchField(kind === 'movie' ? 'Find a Movie' : 'Find a Series', find, (event) => {
    find = event.target.value.trim();
    // Editing Home's search ends it, and stays on the category.
    if (search && current?.id === ALL && find !== search) {
      search = '';
      categories = categories.filter((item) => item.id !== ALL);
      return pick(categories.find((item) => item.id !== FAVOURITES && item.id !== RECENT && !item.locked) || categories[0]);
    }
    drawGenres();
    fillList();
  });
  const layoutButton = kind === 'live' ? null : h('button', { class: 'square', title: 'Posters or rows', 'aria-label': 'Posters or rows', onclick: () => {
    asRows = !asRows;
    remember('watch.rows', asRows ? '1' : '0');
    layoutButton.replaceChildren(h('span', { class: asRows ? 'shape grid' : 'shape lines' }));
    fillList();
  } }, h('span', { class: asRows ? 'shape grid' : 'shape lines' }));
  const orderBox = kind === 'live' ? null : h('select', { class: 'square-select', 'aria-label': 'Order', onchange: () => { order = orderBox.value; remember('watch.order', order); fillList(); } },
    [['latest', 'Latest'], ['popular', 'Popular'], ['az', 'A-Z'], ['za', 'Z-A']].map(([value, label]) => h('option', { value, selected: value === order }, label)));
  // After the order, once any title here has a genre (#78).
  const genreBox = kind === 'live' ? null : h('select', { class: 'square-select genre-select hidden', 'aria-label': 'Genre', onchange: () => { genre = genreBox.value; fillList(); } });
  const list = h('div', { class: 'list' });
  const status = h('p', { class: 'empty' }, 'Loading…');
  const more = h('div', { class: 'more' });
  let shown = 0;
  let filtered = [];
  const observer = new IntersectionObserver((entries) => {
    if (entries.some((entry) => entry.isIntersecting)) drawMore();
  }, { rootMargin: '800px' });
  observer.observe(more);

  // Live TV's top bar keeps Search over the whole section.
  const liveSearch = kind === 'live' ? searchField('Search', search, (event) => {
    if (!event.target.value.trim() && search) { search = ''; dropSearch(); }
  }, (text) => {
    if (text.length < 2) return;
    search = text;
    showSearch();
  }) : null;

  let side = null;
  // A channel picked in the TV Guide, previewed once Live TV is back on screen.
  let fromGuide = null;
  const guideButton = () => h('button', { class: 'button guide-button', onclick: () => {
    if (!filtered.length) return toast('This category has no channels.');
    const at = Math.max(0, filtered.findIndex((entry) => entry.id === preview.current()?.id));
    open(guideView(current?.name || 'TV Guide', filtered, at, (item) => { fromGuide = item; back(); }));
  } }, 'TV Guide');
  if (kind === 'live') {
    preview = livePreview();
    // On a phone the category sits above the preview, as the phone app's does (#67), with the
    // TV Guide beside it in place of the guide under the preview (#72).
    side = h('div', { class: 'side' }, h('div', { class: 'picker-row' }, chooseButton, guideButton()), preview.el);
  }
  const titlesHead = kind === 'live'
    ? h('div', { class: 'toolbar wide-only' }, guideButton())
    : h('div', { class: 'toolbar' }, h('span', { class: 'phone-only' }, chooseButton), layoutButton, orderBox, genreBox, findBox);
  const titles = h('div', { class: kind === 'live' ? 'channels' : 'titles' }, titlesHead, status, list, more);
  const el = h('div', { class: `screen section ${kind}` },
    sectionBar(kind, phone() ? null : liveSearch),
    h('div', { class: 'columns' }, categoryColumn, kind === 'live' ? h('div', { class: 'live-pane' }, side, titles) : titles));

  function categoryButton(item, onPick) {
    return h('button', { class: item.id === current?.id ? 'category on' : 'category', onclick: () => onPick(item) },
      h('span', { class: 'name' }, item.name),
      item.locked ? h('span', { class: 'lock', 'aria-label': 'Locked' }, padlock()) : item.count != null ? h('span', { class: 'count' }, item.count) : null);
  }

  function drawCategories() {
    const shownCategories = categoryFilter ? categories.filter((item) => item.name.toLowerCase().includes(categoryFilter)) : categories;
    fill(categoryList, shownCategories.map((item) => categoryButton(item, pick)));
    fill(chooseButton, h('span', { class: 'name' }, current ? current.name : 'Categories'), h('span', { class: 'arrow', 'aria-hidden': 'true' }, '▾'));
    categoryList.querySelector('.category.on')?.scrollIntoView({ block: 'nearest' });
  }

  function openSheet() {
    let filter = '';
    const listEl = h('div', { class: 'list' });
    const drawSheet = () => fill(listEl, categories.filter((item) => !filter || item.name.toLowerCase().includes(filter)).map((item) => categoryButton(item, (chosen) => { sheet.remove(); pick(chosen); })));
    const sheet = h('div', { class: 'sheet', role: 'dialog', 'aria-label': 'Categories' },
      h('header', { class: 'bar' }, h('button', { class: 'back', 'aria-label': 'Close', onclick: () => sheet.remove() }, h('span')), h('h1', {}, 'Categories')),
      h('div', { class: 'sheet-search' }, searchField('Search Category', '', (event) => { filter = event.target.value.trim().toLowerCase(); drawSheet(); })),
      listEl);
    drawSheet();
    document.body.append(sheet);
    listEl.querySelector('.category.on')?.scrollIntoView({ block: 'center' });
  }

  function showSearch() {
    categories = categories.filter((item) => item.id !== ALL);
    const all = { id: ALL, name: 'All', count: null };
    const firstReal = categories.findIndex((item) => item.id !== FAVOURITES && item.id !== RECENT);
    categories.splice(firstReal < 0 ? categories.length : firstReal, 0, all);
    pick(all);
  }

  function dropSearch() {
    categories = categories.filter((item) => item.id !== ALL);
    pick(categories.find((item) => item.id !== FAVOURITES && item.id !== RECENT && !item.locked) || categories[0]);
  }

  /** Every genre among the category's titles, after Find, with the one chosen kept listed. */
  function drawGenres() {
    if (!genreBox) return;
    const saved = current?.id === FAVOURITES || current?.id === RECENT;
    const text = (current?.id === ALL ? '' : find).toLowerCase();
    const names = new Map();
    for (const item of items) {
      if (text && !item.title.toLowerCase().includes(text)) continue;
      for (const name of item.genres || []) if (!names.has(name.toLowerCase())) names.set(name.toLowerCase(), name);
    }
    if (genre && !names.has(genre.toLowerCase())) names.set(genre.toLowerCase(), genre);
    const sortedNames = [...names.values()].sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base' }));
    fill(genreBox, h('option', { value: '', selected: !genre }, 'All Genres'),
      sortedNames.map((name) => h('option', { value: name, selected: name.toLowerCase() === genre.toLowerCase() }, name)));
    genreBox.classList.toggle('hidden', saved || !sortedNames.length);
  }

  /** While the hub still asks TMDB for a category's movies' genres, it is asked again (#78). */
  function awaitGenres(chosen, waiting) {
    clearTimeout(genreTimer);
    if (!waiting || kind !== 'movie') return;
    genreTimer = setTimeout(async () => {
      if (current !== chosen) return;
      if (!el.isConnected) { genresPaused = chosen; return; }
      try {
        const answer = await ask('items', { kind, category: chosen.id });
        if (current !== chosen) return;
        const known = new Map(answer.items.map((item) => [item.id, item.genres]));
        for (const item of items) item.genres = known.get(item.id) || item.genres;
        drawGenres();
        if (genre) fillList();
        awaitGenres(chosen, answer.genres_waiting);
      } catch { /* the next category or visit asks again */ }
    }, 3000);
  }

  async function pick(chosen) {
    if (!chosen) return;
    clearTimeout(settleTimer);
    clearTimeout(genreTimer);
    current = chosen;
    if (chosen.id !== ALL) remember(remembered, chosen.id);
    drawCategories();
    items = [];
    list.replaceChildren();
    status.textContent = t(chosen.id === ALL ? 'Searching…' : 'Loading…');
    status.classList.remove('hidden');
    try {
      const answer = chosen.id === ALL
        ? await ask('found', { kind, query: search })
        : await withPin(() => ask('items', { kind, category: chosen.id }));
      if (current !== chosen) return;
      if (chosen.locked) chosen.locked = false;
      if (chosen.id === ALL) chosen.count = answer.items.length;
      drawCategories();
      items = answer.items;
      drawGenres();
      fillList();
      awaitGenres(chosen, answer.genres_waiting);
      if (kind === 'live' && items.length && !preview.playing()) {
        // A category waits before its first channel previews, so going through them opens no streams.
        settleTimer = setTimeout(() => {
          const first = items.find((item) => !item.locked);
          if (first && current === chosen && !preview.playing()) choose(first, false);
        }, SETTLE_MS);
      }
    } catch (error) {
      if (current === chosen) status.textContent = t(error instanceof Halt ? 'Locked.' : error.message);
    }
  }

  function sorted(source) {
    if (kind === 'live' || current?.id === FAVOURITES || current?.id === RECENT) return source;
    const copy = source.slice();
    const byTitle = (a, b) => a.title.localeCompare(b.title, undefined, { sensitivity: 'base', numeric: true });
    if (order === 'az') copy.sort(byTitle);
    else if (order === 'za') copy.sort((a, b) => byTitle(b, a));
    else if (order === 'popular' && copy.some((item) => item.rating)) copy.sort((a, b) => b.rating - a.rating);
    else if (order === 'latest' && copy.some((item) => item.added)) copy.sort((a, b) => b.added - a.added);
    return copy;
  }

  function fillList() {
    const text = (current?.id === ALL ? '' : find).toLowerCase();
    const saved = current?.id === FAVOURITES || current?.id === RECENT;
    const wanted = saved ? '' : genre.toLowerCase();
    filtered = sorted(items.filter((item) => (!text || item.title.toLowerCase().includes(text))
      && (!wanted || (item.genres || []).some((name) => name.toLowerCase() === wanted))));
    shown = 0;
    list.className = kind === 'live' ? 'list rows' : asRows ? 'list title-rows' : 'list posters';
    list.replaceChildren();
    const empty = current?.id === FAVOURITES ? 'No favourites here yet.' : current?.id === RECENT ? 'Nothing watched here yet.' : text ? 'Nothing here matches.' : wanted ? tf('Nothing here is {genre}.', { genre }) : 'This category is empty.';
    status.textContent = t(filtered.length ? '' : empty);
    status.classList.toggle('hidden', filtered.length > 0);
    drawMore();
  }

  function drawMore() {
    const next = filtered.slice(shown, shown + PAGE);
    const from = shown;
    shown += next.length;
    list.append(...next.map((item, index) => (kind === 'live' ? channelRow(item, from + index + 1) : asRows ? titleRow(item) : posterCard(item))));
  }

  function channelRow(item, number) {
    return h('button', { class: preview?.current()?.id === item.id ? 'row on' : 'row', 'data-id': item.id, onclick: () => {
      if (preview.current()?.id === item.id && preview.playing()) preview.fullScreen();
      else choose(item, true);
    } },
    h('span', { class: 'number' }, number),
    h('span', { class: 'logo-box' }, item.poster ? h('img', { src: item.poster, alt: '', loading: 'lazy' }) : null),
    h('span', { class: 'name' }, item.title),
    item.locked ? h('span', { class: 'lock', 'aria-label': 'Locked' }, padlock()) : null);
  }

  function choose(item, chosen) {
    clearTimeout(settleTimer);
    for (const row of list.querySelectorAll('.row.on')) row.classList.remove('on');
    list.querySelector(`.row[data-id="${CSS.escape(item.id)}"]`)?.classList.add('on');
    preview.show(item, chosen, () => {
      const index = filtered.findIndex((entry) => entry.id === preview.current()?.id);
      return { list: filtered, index };
    }, (changed) => {
      // A favourite added or taken away changes the Favourites row's count.
      const favourites = categories.find((entry) => entry.id === FAVOURITES);
      if (favourites) {
        favourites.count = Math.max(0, (favourites.count || 0) + (changed ? 1 : -1));
        drawCategories();
      }
    });
  }

  function openTitle(item) {
    open(detailsView(kind, item));
  }

  function posterCard(item) {
    return h('button', { class: 'poster', onclick: () => openTitle(item) },
      h('span', { class: 'art' },
        item.poster ? h('img', { src: item.poster, alt: '', loading: 'lazy' }) : h('img', { class: 'placeholder', src: ICONS[kind], alt: '' }),
        item.continuing ? h('span', { class: 'continue' }, 'Continue Watching') : null,
        item.locked ? h('span', { class: 'lock corner' }, padlock()) : null),
      h('span', { class: 'title' }, item.title));
  }

  function titleRow(item) {
    return h('button', { class: 'title-row', onclick: () => openTitle(item) },
      h('span', { class: 'thumb' }, item.poster ? h('img', { src: item.poster, alt: '', loading: 'lazy' }) : null),
      h('span', { class: 'name' }, item.title, item.continuing ? h('span', { class: 'continue inline' }, 'Continue Watching') : null),
      item.locked ? h('span', { class: 'lock' }, padlock()) : null);
  }

  (async () => {
    try {
      const answer = await ask('categories', { kind });
      categories = [
        { id: FAVOURITES, name: 'Favourites', count: answer.favourites },
        { id: RECENT, name: 'Recently Viewed', count: answer.recent },
        ...answer.categories,
      ];
      if (search) return showSearch();
      // Opened from Home: Favourites if it has any, then Recently Viewed, then the first category.
      const saved = categories.find((item) => item.id === recall(remembered) && !item.locked);
      const first = wanted ? categories.find((item) => item.id === wanted)
        : answer.favourites ? categories[0] : answer.recent ? categories[1] : saved || categories.find((item) => item.id !== FAVOURITES && item.id !== RECENT && !item.locked);
      await pick(first || categories[0]);
      // A channel chosen on the Favourites page previews at once.
      const asked = channel && items.find((item) => item.id === channel);
      if (asked) choose(asked, true);
    } catch (error) {
      status.textContent = t(error instanceof Halt ? '' : error.message);
    }
  })();

  // Back from a title's page finds the list where it was left (#67).
  const scroll = keepScroll(titles);
  return {
    el,
    hidden: () => { scroll.save(); preview?.pause(); },
    shown: () => {
      scroll.restore();
      preview?.resume();
      if (genresPaused && genresPaused === current) awaitGenres(current, true);
      genresPaused = null;
      if (fromGuide) {
        const item = fromGuide;
        fromGuide = null;
        choose(item, true);
      }
    },
    leave: () => {
      clearTimeout(settleTimer);
      observer.disconnect();
      preview?.stop();
    },
    // A phone turned on its side shows the preview's channel full screen (#107).
    turned: () => { if (preview?.playing()) preview.fullScreen(true); },
  };
}

// ---- TV Guide: a category's channels down the left and the hours across (#72) ----

const HALF_HOUR = 1800;

/** As the apps' guide grid, from now on, since Watch has no TV archives: two hours across, one
 * on a phone. The arrows, or a sideways swipe, move it half an hour at a time, up to a day
 * ahead. Rows ask for their guide as they come into view. A channel, or what is on now, goes
 * back to Live TV previewing it; a later programme says when it starts. */
function guideView(heading, channels, startIndex, onPlay) {
  const span = () => (phone() ? 2 : 4) * HALF_HOUR;
  const nowHalf = () => Math.floor(Date.now() / 1000 / HALF_HOUR) * HALF_HOUR;
  let from = nowHalf();
  const answers = new Map();
  const visible = new Set();
  const earlier = h('button', { class: 'square', 'aria-label': 'Earlier', onclick: () => move(-1) }, '‹');
  const later = h('button', { class: 'square', 'aria-label': 'Later', onclick: () => move(1) }, '›');
  const when = h('span', { class: 'when' });
  const times = h('div', { class: 'guide-times' });
  const rows = h('div', { class: 'guide-rows' });
  const more = h('div', { class: 'more' });
  const grid = h('div', { class: 'tv-guide' },
    h('div', { class: 'guide-nav' }, h('span', { class: 'heading' }, heading), earlier, when, later),
    h('div', { class: 'guide-head' }, h('span', { class: 'guide-corner' }), times),
    rows, more);
  const el = h('div', { class: 'screen guide-screen' }, titleBar('TV Guide'), grid);
  const at = (seconds) => `${((seconds - from) / span()) * 100}%`;
  let shown = 0;

  const observer = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      const row = entry.target;
      if (entry.isIntersecting) { visible.add(row); load(row); } else visible.delete(row);
    }
  }, { rootMargin: '200px' });
  const moreObserver = new IntersectionObserver((entries) => {
    if (entries.some((entry) => entry.isIntersecting)) drawMore(PAGE);
  }, { rootMargin: '600px' });

  function drawHead() {
    const end = from + span();
    const today = new Date().toDateString() === new Date(from * 1000).toDateString();
    when.textContent = `${today ? t('Today') : new Date(from * 1000).toLocaleDateString(document.documentElement.lang || [], { weekday: 'short' })} ${clock(from)} – ${clock(end)}`;
    earlier.disabled = from <= nowHalf();
    later.disabled = from >= nowHalf() + 24 * 3600;
    const marks = [];
    for (let t = from; t < end; t += HALF_HOUR) marks.push(h('span', { class: 'tick', 'data-left': at(t) }, clock(t)));
    fill(times, marks);
    // The page's CSP forbids inline styles in markup, so positions are set through the CSSOM.
    for (const mark of times.children) mark.style.left = mark.dataset.left;
  }

  function track(row) { return row.querySelector('.track'); }

  function drawRow(row) {
    const item = channels[Number(row.dataset.index)];
    const programmes = answers.get(`${item.ref}|${from}`);
    const lane = track(row);
    if (!programmes) return fill(lane, h('span', { class: 'gap' }, 'Loading…'));
    const end = from + span();
    const now = Date.now() / 1000;
    const shownProgrammes = programmes.filter((programme) => programme.stop > from && programme.start < end);
    if (!shownProgrammes.length) fill(lane, h('span', { class: 'gap' }, 'No guide'));
    else fill(lane, shownProgrammes.map((programme) => {
      const start = Math.max(programme.start, from);
      const stop = Math.min(programme.stop, end);
      const on = programme.start <= now && programme.stop > now;
      const block = h('button', { class: on ? 'show now' : 'show', title: `${clock(programme.start)} – ${clock(programme.stop)}  ${programme.title}`, onclick: () => {
        if (programme.start > Date.now() / 1000) toast(tf('{title} starts at {start}.', { title: programme.title, start: clock(programme.start) }));
        else onPlay(item);
      } }, h('span', { class: 'name' }, programme.title), h('span', { class: 'time' }, clock(programme.start)));
      block.style.left = at(start);
      block.style.width = `calc(${((stop - start) / span()) * 100}% - 2px)`;
      return block;
    }));
    const line = h('span', { class: 'now-line', 'aria-hidden': 'true' });
    if (now >= from && now < end) { line.style.left = at(now); lane.append(line); }
  }

  async function load(row) {
    const item = channels[Number(row.dataset.index)];
    const key = `${item.ref}|${from}`;
    if (answers.has(key)) return drawRow(row);
    drawRow(row);
    const asked = from;
    try {
      const answer = await ask('guide', { kind: 'live', ref: item.ref, from: asked, until: asked + span() });
      answers.set(`${item.ref}|${asked}`, answer.programmes || []);
    } catch (_) {
      answers.set(`${item.ref}|${asked}`, []);
    }
    if (asked === from) drawRow(row);
  }

  function channelRow(item, index) {
    const row = h('div', { class: 'guide-row', 'data-index': index },
      h('button', { class: 'channel', onclick: () => onPlay(item) },
        h('span', { class: 'number' }, index + 1),
        h('span', { class: 'logo-box' }, item.poster ? h('img', { src: item.poster, alt: '', loading: 'lazy' }) : null),
        h('span', { class: 'name' }, item.title)),
      h('div', { class: 'track' }));
    observer.observe(row);
    return row;
  }

  function drawMore(count) {
    const next = channels.slice(shown, shown + count);
    rows.append(...next.map((item, offset) => channelRow(item, shown + offset)));
    shown += next.length;
    if (shown >= channels.length) moreObserver.disconnect();
  }

  function move(step) {
    const next = Math.min(nowHalf() + 24 * 3600, Math.max(nowHalf(), from + step * HALF_HOUR));
    if (next === from) return;
    from = next;
    drawHead();
    for (const row of visible) load(row);
  }

  // A sideways swipe moves the hours, as on the phone app.
  let swipe = null;
  rows.addEventListener('pointerdown', (event) => { if (event.pointerType !== 'mouse') swipe = { x: event.clientX, y: event.clientY }; });
  rows.addEventListener('pointerup', (event) => {
    if (!swipe) return;
    const dx = event.clientX - swipe.x;
    const dy = event.clientY - swipe.y;
    swipe = null;
    if (Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(dy) * 1.5) move(dx < 0 ? 1 : -1);
  });
  rows.addEventListener('pointercancel', () => { swipe = null; });
  document.addEventListener('keydown', keys);
  function keys(event) {
    if (!el.isConnected || event.target.matches?.('input, select, textarea')) return;
    if (event.key === 'ArrowRight') { event.preventDefault(); move(1); }
    if (event.key === 'ArrowLeft') { event.preventDefault(); move(-1); }
  }

  drawHead();
  drawMore(Math.max(PAGE, startIndex + 40));
  moreObserver.observe(more);
  // The line for now moves on with the clock, and the grid with it past the half hour.
  const timer = setInterval(() => {
    if (from < nowHalf()) { from = nowHalf(); drawHead(); }
    for (const row of visible) load(row);
  }, 60000);
  const scroll = keepScroll(rows);
  let first = true;
  return {
    el,
    shown: () => {
      scroll.restore();
      if (!first) return;
      first = false;
      requestAnimationFrame(() => rows.children[startIndex]?.scrollIntoView({ block: 'center' }));
    },
    hidden: () => scroll.save(),
    leave: () => {
      clearInterval(timer);
      observer.disconnect();
      moreObserver.disconnect();
      document.removeEventListener('keydown', keys);
    },
  };
}

/** Remembers how far the window and `inner` were scrolled as a view goes behind another, and
 * puts them back when it returns, since taking it out of the page loses both. */
function keepScroll(inner) {
  let at = null;
  return {
    save: () => { at = { page: window.scrollY, inner: inner.scrollTop }; },
    restore: () => {
      if (!at) return;
      const { page, inner: top } = at;
      at = null;
      requestAnimationFrame(() => { inner.scrollTop = top; window.scrollTo(0, page); });
    },
  };
}

/** Favourites from Home: LiveTV, Movies, and Series, each under its own heading. */
function favouritesView() {
  const body = h('div', { class: 'favourites' }, h('p', { class: 'empty' }, 'Loading…'));
  const el = h('div', { class: 'screen' }, titleBar('Favourites'), body);
  const group = (kind, items) => {
    const heading = h('h2', { class: 'group-heading' }, KINDS[kind], h('span', { class: 'count' }, items.length));
    if (!items.length) return h('section', { class: 'group' }, heading, h('p', { class: 'muted' }, 'No favourites here yet.'));
    const entries = kind === 'live'
      ? h('div', { class: 'list rows' }, items.map((item, index) => h('button', { class: 'row', onclick: () => open(sectionView('live', { category: FAVOURITES, channel: item.id })) },
        h('span', { class: 'number' }, index + 1),
        h('span', { class: 'logo-box' }, item.poster ? h('img', { src: item.poster, alt: '', loading: 'lazy' }) : null),
        h('span', { class: 'name' }, item.title),
        item.locked ? h('span', { class: 'lock', 'aria-label': 'Locked' }, padlock()) : null)))
      : h('div', { class: 'list posters' }, items.map((item) => h('button', { class: 'poster', onclick: () => open(detailsView(kind, item)) },
        h('span', { class: 'art' },
          item.poster ? h('img', { src: item.poster, alt: '', loading: 'lazy' }) : h('img', { class: 'placeholder', src: ICONS[kind], alt: '' }),
          item.continuing ? h('span', { class: 'continue' }, 'Continue Watching') : null,
          item.locked ? h('span', { class: 'lock corner' }, padlock()) : null),
        h('span', { class: 'title' }, item.title))));
    return h('section', { class: 'group' }, heading, entries);
  };
  const load = async () => {
    try {
      const kinds = ['live', 'movie', 'series'];
      const answers = await Promise.all(kinds.map((kind) => ask('items', { kind, category: FAVOURITES }).catch(() => ({ items: [] }))));
      // As the apps (#97): only the sections that have favourites, or one line when none do.
      const groups = kinds.map((kind, index) => [kind, answers[index].items || []]).filter(([, items]) => items.length);
      fill(body, groups.length
        ? groups.map(([kind, items]) => group(kind, items))
        : h('p', { class: 'empty' }, 'No favourites yet. Use the favourite button on a channel, movie, or series.'));
    } catch (error) {
      fill(body, h('p', { class: 'problem' }, error instanceof Halt ? '' : error.message));
    }
  };
  const scroll = keepScroll(body);
  let drawn = false;
  // Drawn again on coming back, so a favourite taken away on a title's page is gone, then
  // scrolled to where it was.
  return { el, hidden: scroll.save, shown: async () => {
    if (drawn) await load();
    else { drawn = true; load(); }
    scroll.restore();
  } };
}

function padlock() {
  return h('span', { class: 'padlock', 'aria-hidden': 'true' }, h('span', { class: 'shackle' }), h('span', { class: 'body' }));
}

/** The square favourite button, teal when on, as MarkButton is. */
function favouriteButton(on, onToggle) {
  const button = h('button', { class: on ? 'mark on' : 'mark', title: on ? 'Remove from Favourites' : 'Add to Favourites', 'aria-pressed': on ? 'true' : 'false', onclick: async () => {
    button.disabled = true;
    try {
      const now = await onToggle();
      button.classList.toggle('on', now);
      button.setAttribute('aria-pressed', now ? 'true' : 'false');
      button.title = now ? 'Remove from Favourites' : 'Add to Favourites';
    } catch (error) {
      report(error);
    } finally {
      button.disabled = false;
    }
  } }, icon('favourites.svg', 'white'));
  return button;
}

// ---- Live TV's preview, with the guide ----

function livePreview() {
  const video = h('video', { playsinline: true, 'webkit-playsinline': true, autoplay: true, controls: true });
  const note = h('div', { class: 'note' }, 'Choose a channel.');
  const pill = h('span', { class: 'live-pill hidden' }, h('span', { class: 'dot' }), 'LIVE');
  const full = h('button', { class: 'full hidden', 'aria-label': 'Full screen', title: 'Full screen', onclick: () => fullScreen() }, h('span', { class: 'corners' }));
  const frame = h('div', { class: 'frame' }, video, note, pill, full);
  const heading = h('div', { class: 'preview-title' });
  const guide = h('div', { class: 'guide' });
  const el = h('div', { class: 'live-side' }, h('div', { class: 'preview' }, frame), heading, guide);
  // A failure covers the picture, since the browser draws its own warning mark in the middle (#67).
  const say = (message, failed = false) => { note.textContent = t(message); note.classList.remove('hidden'); note.classList.toggle('failed', failed); };
  const player = new Player(video, say);
  let item = null;
  let neighbours = null;
  let onFavourite = null;
  let guideTimer;
  let paused = false;

  video.addEventListener('playing', () => note.classList.add('hidden'));

  function drawHeading(chosen) {
    fill(heading, h('h2', {}, chosen.title), chosen.locked ? null : favouriteButton(chosen.favourite, async () => {
      const answer = await ask('favourite', { ref: chosen.ref });
      chosen.favourite = answer.favourite;
      onFavourite?.(answer.favourite);
      return answer.favourite;
    }));
  }

  async function show(chosen, picked, around, favouriteChanged) {
    item = chosen;
    neighbours = around;
    onFavourite = favouriteChanged;
    drawHeading(chosen);
    guide.replaceChildren();
    note.textContent = t('Starting…');
    note.classList.remove('failed');
    note.classList.remove('hidden');
    pill.classList.add('hidden');
    full.classList.add('hidden');
    try {
      await withPin(() => player.play({ ref: chosen.ref, kind: 'live', chosen: picked }));
      if (item !== chosen) return;
      pill.classList.remove('hidden');
      full.classList.remove('hidden');
      if (chosen.locked) { chosen.locked = false; drawHeading(chosen); }
      loadGuide(chosen);
    } catch (error) {
      if (item === chosen) say(error instanceof Halt ? 'Locked.' : error.message, true);
    }
  }

  async function loadGuide(chosen) {
    clearTimeout(guideTimer);
    try {
      const answer = await ask('guide', { kind: 'live', ref: chosen.ref });
      if (item !== chosen) return;
      drawGuide(answer.programmes);
    } catch (_) {
      if (item === chosen) drawGuide([]);
    }
    guideTimer = setTimeout(() => { if (item === chosen) loadGuide(chosen); }, 60000);
  }

  /** As the TV: a time column, the programme on now highlighted with its description. */
  function drawGuide(programmes) {
    const now = Date.now() / 1000;
    if (!programmes.length) return fill(guide, h('p', { class: 'muted' }, 'No guide for this channel.'));
    fill(guide, programmes.slice(0, phone() ? 3 : 6).map((programme) => {
      const on = programme.start <= now && programme.stop > now;
      return h('div', { class: on ? 'programme now' : 'programme' },
        h('span', { class: 'time' }, clock(programme.start)),
        h('span', { class: 'what' }, h('span', { class: 'name' }, programme.title), on && programme.description ? h('span', { class: 'about' }, programme.description) : null));
    }));
  }

  /** `turned` when the phone was turned on its side, which is no tap: an iPhone opens its own
   * full screen only from a tap, so the player page takes the turned screen instead. */
  function fullScreen(turned = false) {
    if (!item) return;
    // An iPhone shows video full screen only through the video itself.
    if (!turned && video.webkitEnterFullscreen && !document.fullscreenEnabled) return video.webkitEnterFullscreen();
    // Elsewhere the full-screen player takes the same stream over, as the TV's does.
    const view = playerView(null, item.title, true, { player, neighbours, change: (next) => { show(next, true, neighbours, onFavourite); return next; } });
    view.turned = turned;
    open(view);
  }

  return {
    el,
    show,
    current: () => item,
    playing: () => player.active(),
    fullScreen,
    pause: () => { paused = true; },
    resume: () => {
      if (!paused) return;
      paused = false;
      player.attachTo(video, say);
    },
    stop: () => {
      clearTimeout(guideTimer);
      player.stop();
    },
  };
}

// ---- Movie and series pages ----

const SVG = 'http://www.w3.org/2000/svg';
/** Drawn icons for the round buttons, as the apps draw them. */
function drawn(kind) {
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('viewBox', '0 0 20 20');
  svg.setAttribute('aria-hidden', 'true');
  const add = (name, attrs) => {
    const part = document.createElementNS(SVG, name);
    for (const [key, value] of Object.entries(attrs)) part.setAttribute(key, value);
    svg.append(part);
  };
  if (kind === 'play') {
    add('path', { d: 'M5.5 2.5 L17.5 10 L5.5 17.5 Z', fill: 'currentColor' });
  } else {
    // Restart: an arrow going round anticlockwise, with a small play triangle inside.
    add('path', { d: 'M3.5 6.25 A7.5 7.5 0 1 0 10 2.5', fill: 'none', stroke: 'currentColor', 'stroke-width': '1.8', 'stroke-linecap': 'round' });
    add('path', { d: 'M11.2 -0.1 L8.6 2.5 L11.2 5.1', fill: 'none', stroke: 'currentColor', 'stroke-width': '1.8', 'stroke-linecap': 'round', 'stroke-linejoin': 'round' });
    add('path', { d: 'M8.3 6.9 L13.4 10 L8.3 13.1 Z', fill: 'currentColor' });
  }
  return svg;
}

/** A round button whose word slides out to the right while it is the active one, pushing the
 * rest along, as on the apps (#66): the one the keyboard is on, or the one the pointer last
 * reached. That stays open until the pointer reaches another or leaves the row, since closing as
 * the pointer left it slid the next button away from the pointer on its way there. */
function revealButton(label, glyph, onclick, extra = '') {
  const word = h('span', { class: 'word' }, label);
  const button = h('button', { class: `reveal ${extra}`.trim(), 'aria-label': label, onclick },
    h('span', { class: 'glyph' }, glyph), word);
  // The page opens with Play's word showing (#68), until another button is pointed at or focused.
  if (extra.split(' ').includes('primary')) button.classList.add('pointed');
  const others = () => button.closest('.buttons')?.querySelectorAll('.reveal.pointed').forEach((other) => {
    if (other !== button) other.classList.remove('pointed');
  });
  button.addEventListener('focus', others);
  button.addEventListener('pointerdown', others);
  button.addEventListener('pointerenter', (event) => {
    if (event.pointerType !== 'mouse') return;
    const row = button.closest('.buttons');
    row?.querySelectorAll('.reveal.pointed').forEach((other) => other.classList.remove('pointed'));
    button.classList.add('pointed');
    if (row && !row.dataset.pointing) {
      row.dataset.pointing = '1';
      row.addEventListener('pointerleave', () => row.querySelectorAll('.reveal.pointed').forEach((other) => other.classList.remove('pointed')));
    }
  });
  return button;
}

/** Favourite as a round button: its star turns teal while on. */
function favouriteReveal(on, onToggle) {
  const button = revealButton('Favourite', h('span', { class: 'fav-glyph' }), async () => {
    button.disabled = true;
    try {
      const now = await onToggle();
      button.classList.toggle('on', now);
      button.setAttribute('aria-pressed', now ? 'true' : 'false');
    } catch (error) {
      report(error);
    } finally {
      button.disabled = false;
      button.focus();
    }
  }, on ? 'on' : '');
  button.setAttribute('aria-pressed', on ? 'true' : 'false');
  return button;
}

/** As the apps' details: the poster at the left, the title, genre, and plot beside it, one row
 * of buttons, and for a series its episodes across. */
function detailsView(kind, item) {
  const body = h('div', { class: 'details' }, h('p', { class: 'empty' }, 'Loading…'));
  const view = { el: h('div', { class: 'screen' }, titleBar(kind === 'series' ? 'Series Details' : 'Movie Details'), body) };
  let details = null;
  const reload = async () => {
    try {
      await stopping;
      details = await withPin(() => ask('details', { kind, ref: item.ref }));
      (kind === 'series' ? drawSeries : drawMovie)();
    } catch (error) {
      fill(body, h('p', { class: 'empty' }, error instanceof Halt ? 'Locked.' : error.message));
    }
  };
  // Back from the player shows what changed, as the next episode to watch.
  view.shown = () => { if (details) reload(); };

  const favourite = () => favouriteReveal(details.favourite, async () => {
    const answer = await ask('favourite', { kind, ref: item.ref });
    details.favourite = answer.favourite;
    return answer.favourite;
  });
  const play = (extra, title, from) => open(playerView({ kind, ref: item.ref, ...extra }, title, false, null, from));

  function top(text, buttons) {
    // The text opens everything about the title in a window that scrolls (#79).
    const plot = h('p', { class: 'plot clickable', tabindex: '0', role: 'button', title: 'More information', onclick: () => infoDialog(details),
      onkeydown: (event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); infoDialog(details); } } }, text || 'No description.');
    const art = details.poster ? h('img', { class: 'poster-art', src: details.poster, alt: '' }) : h('span', { class: 'poster-art empty-art' }, h('img', { src: ICONS[kind], alt: '' }));
    return { plot, el: h('div', { class: 'top' }, art,
      h('div', { class: 'about' },
        h('h2', {}, details.title),
        details.genre ? h('p', { class: 'genre' }, tf('Genre: {genre}', { genre: details.genre })) : null,
        plot,
        h('button', { class: 'more-info', onclick: () => infoDialog(details) }, 'More Information'),
        details.cast?.length ? h('p', { class: 'cast' }, h('strong', {}, 'Cast: '), details.cast.slice(0, 8).join(', ')) : null,
        h('div', { class: 'buttons' }, buttons))) };
  }

  function drawMovie() {
    const buttons = details.resume
      ? [revealButton(tf('Resume - {resume}', { resume: duration(details.resume) }), drawn('play'), () => play({}, details.title, details.resume), 'primary'),
        revealButton('Restart', drawn('restart'), () => play({}, details.title, 0), 'small')]
      : [revealButton('Play', drawn('play'), () => play({}, details.title, 0), 'primary')];
    fill(body, top(details.plot, [buttons, favourite()]).el);
  }

  function drawSeries() {
    if (!details.seasons.length) {
      return fill(body, top(details.plot, [favourite()]).el, h('p', { class: 'empty' }, 'This series has no episodes yet.'));
    }
    let [seasonAt, episodeAt] = details.start || [0, 0];
    seasonAt = Math.min(seasonAt, details.seasons.length - 1);
    const next = details.seasons[seasonAt].episodes[episodeAt] || details.seasons[seasonAt].episodes[0];
    const playEpisode = (episode, from) => play({ episode: episode.code }, `${details.title} - ${episode.code} ${episode.title}`.trim(), from);
    const playButtons = next.resume
      ? [revealButton(tf('Resume - {code}', { code: next.code }), drawn('play'), () => playEpisode(next, next.resume), 'primary'),
        revealButton(tf('Restart - {code}', { code: next.code }), drawn('restart'), () => playEpisode(next, 0), 'small')]
      : [revealButton(tf('Play - {code}', { code: next.code }), drawn('play'), () => playEpisode(next, 0), 'primary')];
    const seasonBox = h('select', { class: 'season', 'aria-label': 'Season', onchange: () => drawEpisodes() },
      details.seasons.map((season, index) => h('option', { value: index, selected: index === seasonAt }, `Season ${season.number}`)));
    const heading = h('h3', { class: 'episodes-heading' });
    const row = h('div', { class: 'episode-row' });
    const head = top(details.plot, [playButtons, details.seasons.length > 1 ? seasonBox : null, favourite()]);
    function drawEpisodes() {
      const season = details.seasons[Number(seasonBox.value)];
      heading.textContent = tf('Episodes ({count})', { count: season.episodes.length });
      fill(row, season.episodes.map((episode) => {
        const share = episode.resume ? Math.min(10, Math.round((episode.resume / Math.max(1, parseLength(episode.duration))) * 10)) : 0;
        const tileEl = h('button', { class: 'episode', onclick: () => {
          if (episode.resume) {
            return resumeMenu(episode.resume, (from) => playEpisode(episode, from), async () => {
              await ask('watched', { kind, ref: item.ref, episode: episode.code });
              reload();
            });
          }
          playEpisode(episode, 0);
        } },
        h('span', { class: 'still' },
          episode.image ? h('img', { src: episode.image, alt: '', loading: 'lazy' }) : null,
          episode.duration ? h('span', { class: 'length' }, episode.duration) : null,
          episode.watched ? h('span', { class: 'watched', title: 'Watched' }, '✓') : null,
          episode.resume ? h('span', { class: 'progress' }, h('span', { class: `bar w${share}` })) : null),
        h('span', { class: 'code' }, episode.code),
        h('span', { class: 'name' }, episode.title || ' '));
        // While an episode has the pointer or focus, its own plot replaces the series' (#43).
        const own = () => { head.plot.textContent = `${episode.code} ${episode.title}: ${episode.plot || t('No description for this episode.')}`; };
        const series = () => { head.plot.textContent = details.plot || t('No description.'); };
        tileEl.addEventListener('mouseenter', own);
        tileEl.addEventListener('focus', own);
        tileEl.addEventListener('mouseleave', series);
        tileEl.addEventListener('blur', series);
        return tileEl;
      }));
      if (Number(seasonBox.value) === seasonAt) row.children[episodeAt]?.scrollIntoView({ inline: 'center', block: 'nearest' });
    }
    drawEpisodes();
    fill(body, head.el, heading, row);
  }

  reload();
  return view;
}

/** Everything about a movie or series (#79): its title, the panel's lines, and the whole plot,
 * in a box that scrolls. Escape, Close, or a click beside it closes it. */
function infoDialog(details) {
  const close = () => { backdrop.remove(); document.removeEventListener('keydown', onKey); };
  const onKey = (event) => { if (event.key === 'Escape') close(); };
  const facts = (details.facts || []).slice();
  if (!facts.some((fact) => fact.label === 'Genre') && details.genre) facts.unshift({ label: 'Genre', value: details.genre });
  if (!facts.some((fact) => fact.label === 'Cast') && details.cast?.length) facts.push({ label: 'Cast', value: details.cast.join(', ') });
  const backdrop = h('div', { class: 'dialog-back', onclick: (event) => { if (event.target === backdrop) close(); } },
    h('div', { class: 'dialog info', role: 'dialog', 'aria-label': 'Information' },
      h('p', { class: 'info-label' }, 'Information'),
      h('div', { class: 'info-body' },
        h('h2', {}, details.title),
        facts.map((fact) => h('p', { class: 'fact' }, h('strong', {}, `${fact.label}: `), fact.value)),
        h('p', { class: 'info-plot' }, details.plot || 'No description for this title.')),
      h('div', { class: 'buttons' }, h('button', { class: 'button primary', onclick: close }, 'Close'))));
  document.addEventListener('keydown', onKey);
  document.body.append(backdrop);
  backdrop.querySelector('.button.primary').focus();
}

/** "00:42:10" or "42 min" to seconds, for an episode's progress bar. */
function parseLength(text) {
  if (!text) return 0;
  const parts = String(text).split(':').map(Number);
  if (parts.length > 1 && parts.every((part) => !Number.isNaN(part))) return parts.reduce((total, part) => total * 60 + part, 0);
  const minutes = parseInt(text, 10);
  return Number.isNaN(minutes) ? 0 : minutes * 60;
}

function resumeMenu(position, then, onWatched) {
  const close = () => backdrop.remove();
  const backdrop = h('div', { class: 'dialog-back', onclick: (event) => { if (event.target === backdrop) close(); } },
    h('div', { class: 'dialog' },
      h('h2', {}, 'Carry On?'),
      h('div', { class: 'buttons column' },
        // Each says what it does (#66).
        h('button', { class: 'button primary', onclick: () => { close(); then(position); } }, tf('Resume from {duration}', { duration: duration(position) })),
        h('button', { class: 'button', onclick: () => { close(); then(0); } }, 'Restart from Beginning'),
        onWatched ? h('button', { class: 'button', onclick: () => { close(); onWatched().catch(report); } }, 'Mark as Watched') : null,
        h('button', { class: 'button', onclick: close }, 'Cancel'))));
  document.body.append(backdrop);
  backdrop.querySelector('.button.primary').focus();
}

// ---- Catch Up: what to carry on watching ----

function catchUpView() {
  const body = h('div', { class: 'catchup' }, h('p', { class: 'empty' }, 'Loading…'));
  const view = { el: h('div', { class: 'screen' }, titleBar('Catch Up'), body) };
  const load = async () => {
    await stopping;
    const rows = [];
    for (const kind of ['movie', 'series']) {
      try {
        const answer = await ask('items', { kind, category: RECENT });
        rows.push(...answer.items.filter((item) => item.continuing).map((item) => ({ kind, item })));
      } catch (error) {
        if (!(error instanceof Halt)) rows.push({ problem: error.message });
      }
    }
    fill(body, h('h2', {}, 'Continue Watching'),
      rows.some((row) => row.item)
        ? h('div', { class: 'list posters' }, rows.filter((row) => row.item).map(({ kind, item }) => h('button', { class: 'poster', onclick: () => open(detailsView(kind, item)) },
          h('span', { class: 'art' }, item.poster ? h('img', { src: item.poster, alt: '' }) : h('img', { class: 'placeholder', src: ICONS[kind], alt: '' }), h('span', { class: 'continue' }, 'Continue Watching')),
          h('span', { class: 'title' }, item.title))))
        : h('p', { class: 'empty' }, 'Nothing to carry on watching yet. A movie or episode stopped part way shows here.'),
      rows.filter((row) => row.problem).map((row) => h('p', { class: 'problem' }, row.problem)),
      h('p', { class: 'muted' }, 'TV archives are in the TV and desktop apps for now.'));
  };
  view.shown = load;
  return view;
}

// ---- The full-screen player ----

/**
 * `request` starts a new stream. For a live channel taken over from the preview, `shared` brings
 * the preview's player, so the stream carries on without restarting, and lets the channel change.
 * `from` is where a film or episode starts, in seconds.
 */
function playerView(request, title, live, shared = null, from = 0) {
  const video = h('video', { playsinline: true, 'webkit-playsinline': true, autoplay: true, controls: true });
  const note = h('div', { class: 'note' }, 'Starting…');
  const heading = h('h1', {}, title);
  const pill = live ? h('span', { class: 'live-pill' }, h('span', { class: 'dot' }), 'LIVE') : null;
  const change = (step) => {
    if (!shared?.neighbours) return;
    const { list, index } = shared.neighbours();
    if (!list.length) return;
    let at = index;
    for (let tries = 0; tries < list.length; tries += 1) {
      at = (at + step + list.length) % list.length;
      if (!list[at].locked) break;
    }
    const next = shared.change(list[at]);
    heading.textContent = t(next.title);
    note.textContent = t('Starting…');
    note.classList.remove('failed');
    note.classList.remove('hidden');
  };
  const channelButtons = shared ? [
    h('button', { class: 'icon-button', 'aria-label': 'Previous channel', title: 'Previous channel', onclick: () => change(-1) }, '▲'),
    h('button', { class: 'icon-button', 'aria-label': 'Next channel', title: 'Next channel', onclick: () => change(1) }, '▼'),
  ] : [];
  const el = h('div', { class: 'player' },
    h('div', { class: 'head' }, h('button', { class: 'back', 'aria-label': 'Back', onclick: back }, h('span')), heading, channelButtons, pill),
    h('div', { class: 'frame' }, video, note));
  const say = (message, failed = false) => { note.textContent = t(message); note.classList.remove('hidden'); note.classList.toggle('failed', failed); };
  const player = shared?.player || new Player(video, say);
  video.addEventListener('playing', () => note.classList.add('hidden'));
  const keys = (event) => {
    if (!shared) return;
    if (event.key === 'PageUp' || event.key === 'ArrowUp') { event.preventDefault(); change(-1); }
    if (event.key === 'PageDown' || event.key === 'ArrowDown') { event.preventDefault(); change(1); }
  };
  document.addEventListener('keydown', keys);

  if (shared) {
    player.attachTo(video, say);
  } else {
    withPin(() => player.play(request, from)).catch((error) => say(error instanceof Halt ? 'Locked.' : error.message, true));
  }
  return {
    el,
    shown: () => document.documentElement.requestFullscreen?.().catch(() => {}),
    leave: () => {
      document.removeEventListener('keydown', keys);
      if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
      // The preview takes its stream back untouched; a film or episode ends here.
      if (!shared) player.stop();
    },
  };
}

// ---- Playing one stream from the hub ----

let hlsLoading = null;
function loadHls() {
  if (window.Hls) return Promise.resolve(window.Hls);
  hlsLoading ||= new Promise((resolve, reject) => {
    const script = h('script', { src: 'hls.min.js' });
    script.onload = () => resolve(window.Hls);
    script.onerror = () => reject(new Error('The player could not load.'));
    document.head.append(script);
  });
  return hlsLoading;
}

/**
 * hls.js wherever it can run, since it is what plays live TV on Android phones and computers.
 * iPhones from iOS 17.1 run it through ManagedMediaSource: their own player would not start the
 * hub's live channels. Older iPhones have only their own player.
 */
function nativeHls(video) {
  return video.canPlayType('application/vnd.apple.mpegurl') !== '' && !window.MediaSource && !window.ManagedMediaSource;
}


/** Whether an audio track is English, by its language code or its name (#113). */
function isEnglish(lang, name) {
  return /^en(g)?([-_]|$)/i.test(lang || '') || /english/i.test(name || '');
}

/** Plays a file's English audio track when it has several and one is English. */
function englishAudio(video) {
  const tracks = video.audioTracks;
  if (!tracks || tracks.length < 2) return;
  const all = Array.from(tracks);
  const english = all.findIndex((track) => isEnglish(track.language, track.label));
  if (english < 0 || all[english].enabled) return;
  all.forEach((track, index) => { track.enabled = index === english; });
}

class Player {
  constructor(video, say) {
    this.video = video;
    this.say = say;
    this.info = null;
    this.request = null;
    this.hls = null;
    this.timer = null;
    this.resumeAt = 0;
  }

  active() {
    return Boolean(this.info);
  }

  /** Where the viewer is, for the hub to keep, as the apps do when their player stops. */
  where() {
    const video = this.video;
    const length = Number.isFinite(video.duration) ? video.duration : 0;
    return { position: video.currentTime || 0, duration: this.info?.live ? 0 : length };
  }

  async play(request, resumeAt = 0) {
    this.stop();
    this.request = request;
    this.resumeAt = resumeAt;
    const info = await ask('play', request);
    this.info = info;
    await this.attachTo(this.video);
    this.timer = setInterval(() => this.ping(), PING_EVERY);
    return info;
  }

  /** Shows the stream in `video`, as when the full-screen player takes the preview's over. */
  async attachTo(video, say) {
    if (say) this.say = say;
    if (!this.info) return;
    if (this.video !== video) this.detach();
    this.video = video;
    if (this.hls) this.hls.destroy();
    this.hls = null;
    video.onended = () => this.finished();
    const { src, hls } = this.info;
    if (hls && !nativeHls(video)) {
      let Hls;
      try { Hls = await loadHls(); } catch (error) { return this.say(error.message, true); }
      if (Hls.isSupported()) {
        const engine = new Hls({ enableWorker: true, backBufferLength: 60 });
        this.hls = engine;
        engine.on(Hls.Events.ERROR, (_, data) => {
          if (!data.fatal) return;
          if (data.type === Hls.ErrorTypes.NETWORK_ERROR) engine.startLoad();
          else if (data.type === Hls.ErrorTypes.MEDIA_ERROR) engine.recoverMediaError();
          else this.say('This stream will not play in this browser.', true);
        });
        // English plays whenever a title has it, not its first track (#113).
        engine.on(Hls.Events.AUDIO_TRACKS_UPDATED, (_, data) => {
          const english = (data.audioTracks || []).findIndex((track) => isEnglish(track.lang, track.name));
          if (english >= 0 && engine.audioTrack !== english) engine.audioTrack = english;
        });
        engine.loadSource(src);
        engine.attachMedia(video);
        this.start(video);
        return;
      }
    }
    // Safari lists a file's audio tracks; English plays when there is one (#113).
    video.addEventListener('loadedmetadata', () => englishAudio(video), { once: true });
    video.src = src;
    video.onerror = () => this.say(this.info?.live
      ? 'This channel will not play here.'
      : 'This title will not play in this browser. Many films come as MKV, which browsers do not play; the TV app can.', true);
    this.start(video);
  }

  /** Browsers start sound only after a tap, so a preview that starts by itself starts muted. */
  start(video) {
    video.play().catch(() => {
      video.muted = true;
      video.play().catch(() => this.say('Press play.'));
    });
    if (this.resumeAt) {
      const at = this.resumeAt;
      this.resumeAt = 0;
      video.addEventListener('loadedmetadata', () => { video.currentTime = at; }, { once: true });
    }
  }

  detach() {
    if (this.hls) this.hls.destroy();
    this.hls = null;
    this.video.onerror = null;
    this.video.onended = null;
    this.video.removeAttribute('src');
    this.video.load();
  }

  async ping() {
    if (!this.info) return;
    try {
      const answer = await api('watch/ping', { token: this.info.token, ...this.where() });
      if (answer.closed) {
        this.stop();
        this.say(t("The Sync Hub's admin closed your connection to this playlist."));
      } else if (answer.taken) {
        this.stop();
        this.say(tf('Stopped: this account is now playing on {taken}.', { taken: answer.taken }));
      } else if (answer.gone && this.request && !document.hidden) {
        // The hub let it go while this page slept, so start again, where a film had got to.
        const request = this.request;
        const at = this.info.live ? 0 : this.video.currentTime;
        this.play(request, at).catch((error) => this.say(error.message, true));
      }
    } catch (_) { /* The next ping tries again. */ }
  }

  finished() {
    if (!this.info || this.info.live) return;
    this.stop(true);
    this.say('Finished.');
  }

  stop(ended = false) {
    clearInterval(this.timer);
    this.timer = null;
    const info = this.info;
    const where = info ? this.where() : null;
    this.info = null;
    this.detach();
    if (info) {
      stopping = fetch('../api/watch/stop', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ token: info.token, ...where, ended }), keepalive: true, credentials: 'same-origin' }).catch(() => {});
    }
  }
}

// Coming back to the app, as from another app on a phone, carries on at once.
document.addEventListener('visibilitychange', () => {
  if (document.hidden) return;
  for (const player of document.querySelectorAll('video')) player.play?.().catch(() => {});
});

// ---- The PIN ----

function askPin() {
  return new Promise((resolve) => {
    const problem = h('p', { class: 'problem', role: 'alert' });
    const field = h('input', { class: 'field', type: 'password', inputmode: 'numeric', autocomplete: 'off', maxlength: 8, 'aria-label': 'PIN' });
    const finish = (result) => { backdrop.remove(); resolve(result); };
    const form = h('form', { class: 'dialog', onsubmit: async (event) => {
      event.preventDefault();
      try {
        await api('watch/unlock', { pin: field.value });
        finish(true);
      } catch (error) {
        problem.textContent = t(error.message);
        field.value = '';
        field.focus();
      }
    } },
    h('h2', {}, 'Enter the PIN'),
    h('p', {}, 'This is locked by Parental Control.'),
    field, problem,
    h('div', { class: 'buttons' },
      h('button', { class: 'button', type: 'button', onclick: () => finish(false) }, 'Cancel'),
      h('button', { class: 'button primary', type: 'submit' }, 'Open')));
    const backdrop = h('div', { class: 'dialog-back' }, form);
    document.body.append(backdrop);
    field.focus();
  });
}

// Crossing between the phone and wider layouts draws Home again in the other one.
let wasPhone = phone();
window.addEventListener('resize', () => {
  if (phone() === wasPhone || !state.home) return;
  wasPhone = phone();
  const top = stack[stack.length - 1];
  if (top?.el.classList.contains('player')) return;
  start(homeView());
});

// Turning a phone on its side shows what Live TV previews full screen, and turning it upright
// again goes back to the channels from a player opened that way (#107). A film or episode
// already plays in the full-screen player, which takes either way.
const landscape = window.matchMedia('(orientation: landscape)');
landscape.addEventListener('change', () => {
  if (!touch() || !phone()) return;
  // An iPhone's own full screen, opened by a tap, turns by itself.
  if ([...document.querySelectorAll('video')].some((video) => video.webkitDisplayingFullscreen)) return;
  const top = stack[stack.length - 1];
  if (landscape.matches) top?.turned?.();
  else if (top?.el.classList.contains('player') && top.turned) back();
});

loadWords().then(boot);
