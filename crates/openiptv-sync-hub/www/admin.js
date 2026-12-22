"use strict";

const app = document.getElementById("app");
let timer = null;

/** Text always goes in as text, because device names come from the devices. */
// ---- Words, in the language of the hub's Device Settings (core's i18n) ----

/** Translations from the English, which is the key. Empty for English. */
let WORDS = {};
/** `english` in the language shown, or as it is when there is no translation. */
const t = (english) => (typeof english === 'string' && WORDS[english]) || english;
/** A sentence with {name} marks, translated, then filled. */
const tf = (template, values = {}) => t(template).replace(/\{(\w+)\}/g, (mark, name) => (name in values ? String(values[name]) : mark));

async function loadWords() {
  try {
    const reply = await fetch('api/words', { cache: 'no-store', credentials: 'same-origin' });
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

function h(tag, attrs, ...children) {
  const [name, ...classes] = tag.split(".");
  const element = document.createElement(name);
  if (classes.length) element.className = classes.join(" ");
  for (const [key, value] of Object.entries(attrs || {})) {
    if (key.startsWith("on")) element.addEventListener(key.slice(2), value);
    else if (value !== false && value != null) element.setAttribute(key, SPOKEN.has(key) ? t(value) : value);
  }
  element.append(...children.flat().filter((child) => child != null).map((child) => (typeof child === "string" ? words(child) : child)));
  return element;
}

async function call(method, path, body) {
  const reply = await fetch(`api/${path}`, {
    method,
    headers: body ? { "content-type": "application/json" } : undefined,
    body: body ? JSON.stringify(body) : undefined,
  });
  const answer = await reply.json().catch(() => ({}));
  if (reply.status === 401 && (path === "status" || path === "me" || /^(own|profiles|me)\//.test(path))) {
    start();
    throw new Error("Log in first.");
  }
  if (!reply.ok) throw new Error(answer.error || "The hub did not answer.");
  return answer;
}

function field(label, name, type = "text", autocomplete = "off") {
  return h("label", null, label, h("input", { name, type, autocomplete, required: true }));
}

function form(title, intro, fields, button, path) {
  const problem = h("p.problem", { role: "alert" });
  const element = h("form", {
    onsubmit: async (event) => {
      event.preventDefault();
      problem.textContent = "";
      try {
        await call("POST", path, Object.fromEntries(new FormData(element)));
        start();
      } catch (error) {
        problem.textContent = t(error.message);
      }
    },
  }, fields, h("button.primary", { type: "submit" }, button), problem);
  app.replaceChildren(h("section.narrow", null, h("h2", null, title), intro && h("p.muted", null, intro), element));
  element.querySelector("input").focus();
}

function showSetup() {
  form(
    "Set up IPTV-Sync Hub",
    "The setup token is in the hub's log, so that only you can choose this login. With Docker, run: docker logs iptv-sync-hub. A hub run by the OpenIPTV desktop app shows it in Settings, Sync.",
    [field("Setup token", "setup_token"), field("Username", "username", "text", "username"), field("Password, at least 8 characters", "password", "password", "new-password")],
    "Create Login",
    "setup",
  );
}

function showLogin() {
  const intro = restoredNote ? "The backup is restored. Log in with its admin login, or a profile's name and password." : "Log in as the admin, or with your profile's name and password.";
  restoredNote = false;
  form("IPTV-Sync Hub", intro, [field("Username", "username", "text", "username"), field("Password", "password", "password", "current-password")], "Log In", "login");
}

function ago(seconds) {
  if (!seconds) return "never";
  const age = Math.max(0, Date.now() / 1000 - seconds);
  if (age < 90) return "just now";
  if (age < 5400) return tf('{round} minutes ago', { round: Math.round(age / 60) });
  if (age < 129600) return tf('{round} hours ago', { round: Math.round(age / 3600) });
  return new Date(seconds * 1000).toLocaleDateString();
}

function confirmFirst(title, text, yes, action) {
  const dialog = document.getElementById("confirm");
  document.getElementById("confirm-title").textContent = title;
  document.getElementById("confirm-text").textContent = text;
  const yesButton = document.getElementById("confirm-yes");
  yesButton.textContent = t(yes);
  yesButton.onclick = () => {
    dialog.close();
    action();
  };
  document.getElementById("confirm-no").onclick = () => dialog.close();
  dialog.showModal();
  document.getElementById("confirm-no").focus();
}

function act(path, body) {
  document.getElementById("problem").textContent = "";
  return call("POST", path, body).then(draw).catch((error) => {
    document.getElementById("problem").textContent = t(error.message);
  });
}

/** The last try at copying the token, so its note outlasts the card redrawing each second. */
let tokenCopied = { code: "", at: 0, done: false };

/** Two overlapping sheets, the usual mark for copying. Drawn here, since the CSP allows no inline styles. */
function copyIcon() {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  for (const [x, y] of [[3, 3], [8, 8]]) {
    const sheet = document.createElementNS("http://www.w3.org/2000/svg", "rect");
    for (const [key, value] of Object.entries({ x, y, width: 13, height: 13, rx: 2 })) sheet.setAttribute(key, value);
    svg.append(sheet);
  }
  return svg;
}

/**
 * Copies the access token's digits (#94). The page is usually plain HTTP on the network, where
 * browsers give no clipboard API, so it falls back to selecting the digits and copying them.
 */
async function copyText(text) {
  if (navigator.clipboard && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch (_) { /* falls back below */ }
  }
  const area = h("textarea.offscreen", { readonly: "" });
  area.value = text;
  document.body.append(area);
  area.select();
  let done = false;
  try { done = document.execCommand("copy"); } catch (_) { done = false; }
  area.remove();
  return done;
}

function copyTokenButton(code) {
  const recent = tokenCopied.code === code && Date.now() - tokenCopied.at < 2500;
  const note = !recent ? "" : tokenCopied.done ? "Copied" : "Could not copy. Select the digits instead.";
  return h("button.icon-button", {
    type: "button",
    id: "copy-token",
    title: "Copy the access token",
    "aria-label": "Copy the access token",
    onclick: async () => {
      const done = await copyText(code);
      tokenCopied = { code, at: Date.now(), done };
      const shown = document.getElementById("token-copied");
      if (shown) shown.textContent = t(done ? "Copied" : "Could not copy. Select the digits instead.");
      const button = document.getElementById("copy-token");
      if (button) button.focus();
    },
  }, copyIcon(), h("span.copied", { id: "token-copied", role: "status" }, note));
}

function tokenCard(token, hub) {
  const local = hub.addresses.map((address) => `${address}:${hub.sync_port}`);
  // Its address behind a reverse proxy too, which devices away from home can use (#99).
  const shown = hub.public_url ? [...local, hub.public_url] : local;
  const where = shown.length ? shown.join("   ") : tf("This computer's network address, port {sync_port}", { sync_port: hub.sync_port });
  const body = token
    ? [
      h("div.token-row", null,
        h("div.token", { id: "token" }, `${token.code.slice(0, 4)} ${token.code.slice(4)}`),
        copyTokenButton(token.code)),
      h("p.muted", null, tf('Works for one device, then changes. Expires in {seconds}:{padStart}.', { seconds: Math.floor(token.seconds / 60), padStart: String(token.seconds % 60).padStart(2, "0") })),
      h("button", { type: "button", onclick: () => act("token", { open: false }) }, "Stop Pairing"),
    ]
    : [h("button.primary", { type: "button", onclick: () => act("token", { open: true }) }, "Generate Access Token")];
  return h("section", null, h("h2", null, "Pair a device"), body,
    h("p.muted", null, tf('Devices may find this hub by themselves. If not, enter: {where}', { where })),
    h("p.muted", null, "Phones need no token: they sign in with a profile's name and password, or yours, at this address or this page's address behind a reverse proxy."));
}

function playlistsCard(own) {
  const describe = (playlist) => {
    const source = playlist.source.xtream ? tf('Xtream, {host}', { host: playlist.source.host })
      : playlist.source.file ? tf('M3U file, {file}', { file: playlist.source.file })
      : `M3U, ${playlist.source.url_host || "no address"}`;
    const { live, movie, series } = playlist.counts;
    const total = live + movie + series;
    const counted = total
      ? `${total} ${total === 1 ? "category" : "categories"}${playlist.hidden ? `, ${playlist.hidden} hidden` : ""}`
      : "Categories not read yet";
    // Who gets it: profiles while they are on, else paired devices.
    const byProfile = byProfiles();
    const people = byProfile ? draw.profiles.list : (draw.clients || []);
    const left = ((byProfile ? playlist.profile_left_out : playlist.left_out) || []).length;
    const noun = t(byProfile ? "profiles" : "devices");
    const sharing = !people.length || !left ? "" : left >= people.length ? tf(' For no {noun}.', { noun }) : tf(' For {count} of {count2} {noun}.', { count: people.length - left, count2: people.length, noun });
    return `${source}. ${counted}.${playlist.expires ? ` Expires ${playlist.expires}.` : ""}${sharing}`;
  };
  return h("section", null, h("h2", null, "Playlists"),
    own.playlists.length === 0 ? h("p.muted", null, "None yet. Add one here and every paired device gets it.") : null,
    // A profile that is not an admin changes only the playlists it added (#62).
    own.playlists.map((playlist) => h("div.device", null,
      h("div.grow", null, h("strong", null, playlist.name), h("div.muted", null, describe(playlist))),
      h("button.primary", { type: "button", onclick: () => openCategories(playlist.id, playlist.mine === false) }, "Categories"),
      playlist.mine === false ? null : h("button", { type: "button", onclick: () => playlistEditor(playlist) }, "Edit"),
      playlist.mine === false ? null : h("button", {
        type: "button",
        onclick: () => confirmFirst(
          "Remove this playlist?",
          tf('{name} goes from this hub, and from every paired device at its next check.', { name: playlist.name }),
          "Remove",
          () => act("own/playlist/remove", { id: playlist.id }),
        ),
      }, "Remove"))),
    h("div.row.gap", null,
      h("button.primary", { type: "button", onclick: () => playlistEditor(null) }, "Add Playlist"),
      draw.admin ? h("button", { type: "button", onclick: () => settingsEditor(own.settings) }, "Device Settings") : null,
      own.exists && draw.admin ? h("button.danger", {
        type: "button",
        onclick: () => confirmFirst(
          "Remove the hub's list?",
          "This wipes every playlist, login, and setting saved here. Clients keep the copy they have, and can then edit it. This cannot be undone.",
          "Remove and Wipe",
          () => act("own/remove", { confirm: true }),
        ),
      }, "Remove Hub List") : null),
    h("p.muted.gap", null, "Desktops pick up changes when they start or on Refresh Settings. TVs do on returning to the app, or on opening Settings or Playlists."));
}

/** A form in the editor dialog, which redrawing the page leaves alone. */
function editor(title, fields, button, busyText, submit) {
  const dialog = document.getElementById("editor");
  const problem = h("p.problem", { role: "alert" });
  const save = h("button.primary", { type: "submit" }, button);
  const element = h("form", {
    onsubmit: async (event) => {
      event.preventDefault();
      problem.textContent = "";
      save.disabled = true;
      save.textContent = t(busyText);
      try {
        const answer = await submit(element);
        dialog.close();
        // A profile's own page draws itself and answers nothing here.
        if (answer) {
          document.getElementById("problem").textContent = t(answer.warning || "");
          draw(answer);
        }
      } catch (error) {
        problem.textContent = t(error.message);
      } finally {
        save.disabled = false;
        save.textContent = t(button);
      }
    },
  }, h("h2", null, title), fields, problem,
  h("div.row.end", null, h("button", { type: "button", onclick: () => dialog.close() }, "Cancel"), save));
  dialog.replaceChildren(element);
  dialog.showModal();
  const first = element.querySelector("input:not([type=hidden])");
  if (first) first.focus();
  return element;
}

function input(label, name, attrs) {
  return h("label", null, label, h("input", { name, type: "text", autocomplete: "off", ...attrs }));
}

function check(label, name, checked) {
  return h("label.check", null, h("input", { name, type: "checkbox", checked: checked ? "" : null }), label);
}

function choice(label, name, options, chosen) {
  return h("label", null, label, h("select", { name },
    options.map(([value, text]) => h("option", { value, selected: value === chosen ? "" : null }, text))));
}

/** The largest file the hub takes, as `MAX_UPLOAD` in http.rs. */
const MAX_UPLOAD = 100 * 1024 * 1024;

/** Sends an M3U file, as a new playlist or in place of a playlist's file. */
async function upload(file, fields, id) {
  if (file.size > MAX_UPLOAD) throw new Error("That file is larger than the hub takes, 100 MB.");
  const headers = {
    "content-type": "application/octet-stream",
    "x-playlist-name": encodeURIComponent(fields.name || ""),
    "x-file-name": encodeURIComponent(file.name),
    "x-epg-url": encodeURIComponent(fields.epg_url || ""),
    "x-playlist-id": encodeURIComponent(id || ""),
  };
  // Only the setting the editor showed, so the other is kept.
  if (fields.left_out) headers["x-left-out"] = fields.left_out.map(encodeURIComponent).join(",");
  if (fields.profile_left_out) headers["x-profiles-left-out"] = fields.profile_left_out.map(encodeURIComponent).join(",");
  const reply = await fetch("api/own/playlist/upload", { method: "POST", headers, body: file }).catch(() => null);
  if (!reply) throw new Error("The hub did not take the file. It may be too large.");
  const answer = await reply.json().catch(() => ({}));
  if (reply.status === 401) {
    start();
    throw new Error("Log in first.");
  }
  if (!reply.ok) throw new Error(answer.error || "The hub did not answer.");
  return answer;
}

/** True while the hub has profiles on: then playlists are given to profiles, not devices. */
function byProfiles() {
  return !!(draw.profiles && draw.profiles.allowed && draw.profiles.enabled && draw.profiles.list.length);
}

/**
 * Which profiles get this playlist, while profiles are on. All are ticked at first, and a
 * profile added later gets it too. A device has the playlists of the profile open on it.
 */
function profileChoice(playlist) {
  const left = (playlist && playlist.profile_left_out) || [];
  const box = h("fieldset.devices", null, h("legend", null, "Profiles that get this playlist"));
  draw.profiles.list.forEach((profile) => {
    box.append(h("label.check", null,
      h("input", { type: "checkbox", name: "profile", value: profile.id, checked: left.includes(profile.id) ? null : "" }),
      profile.name));
  });
  box.append(h("p.muted", null, "Each device has the playlists of the profile open on it, on any device they use. Profiles added later get this playlist. Before anyone picks a profile, a device has only the playlists every profile gets."));
  return box;
}

/**
 * Which paired devices get this playlist. All are ticked at first, and a device paired later
 * gets it too. Unticking one removes the playlist from it at its next check.
 */
function deviceChoice(playlist) {
  if (byProfiles()) return profileChoice(playlist);
  const clients = draw.clients || [];
  const left = (playlist && playlist.left_out) || [];
  const box = h("fieldset.devices", null, h("legend", null, "Devices that get this playlist"));
  if (!clients.length) {
    box.append(h("p.muted", null, "No devices are paired yet. Every device paired later gets this playlist."));
    return box;
  }
  clients.forEach((client) => {
    box.append(h("label.check", null,
      h("input", { type: "checkbox", name: "device", value: client.id, checked: left.includes(client.id) ? null : "" }),
      client.name));
  });
  box.append(h("p.muted", null, "A device unticked here loses this playlist at its next check. Devices paired later get it."));
  return box;
}

/** The paired devices, or profiles, left unticked in the editor. */
function leftOut(form, name = "device") {
  return Array.from(form.querySelectorAll(`input[name=${name}]`)).filter((box) => !box.checked).map((box) => box.value);
}

function playlistEditor(playlist) {
  const source = playlist ? playlist.source : { xtream: false };
  // "url" is an M3U address, "file" an M3U file kept on the hub, and "xtream" a panel.
  let mode = source.xtream ? "xtream" : source.file ? "file" : "url";
  const keep = (what) => (playlist ? { placeholder: tf('Leave blank to keep {what}', { what }) } : {});
  const xtreamFields = h("div", null,
    input("Server address", "host", { value: source.host || "", placeholder: "http://example.com:8080" }),
    input("Username", "username", { value: source.username || "" }),
    input("Password", "password", { type: "password", autocomplete: "new-password", ...keep("the saved one") }));
  const m3uFields = h("div", null, input("M3U address", "m3u_url", {
    type: "url",
    ...(playlist && source.url_host ? { placeholder: tf('Leave blank to keep the one at {url_host}', { url_host: source.url_host }) } : { placeholder: "https://example.com/list.m3u" }),
  }));
  const fileInput = h("input", { name: "m3u_file", type: "file", accept: ".m3u,.m3u8,audio/x-mpegurl,audio/mpegurl,text/plain" });
  const fileFields = h("div", null,
    h("label", null, source.file ? tf('M3U file. Leave empty to keep {file}', { file: source.file }) : "M3U file", fileInput),
    h("p.muted", null, "The hub keeps the file and devices download it from the hub. Removing the playlist deletes the file."));
  const typeButtons = [["M3U address", "url"], ["M3U file", "file"], ["Xtream", "xtream"]].map(([label, value]) => {
    const button = h("button", { type: "button", onclick: () => show(value) }, label);
    button.dataset.mode = value;
    return button;
  });
  function show(value) {
    mode = value;
    xtreamFields.hidden = value !== "xtream";
    m3uFields.hidden = value !== "url";
    fileFields.hidden = value !== "file";
    typeButtons.forEach((button) => button.classList.toggle("primary", button.dataset.mode === value));
  }
  show(mode);
  editor(playlist ? "Edit Playlist" : "Add Playlist", [
    input("Name", "name", { value: playlist ? playlist.name : "", required: true }),
    h("div.row.gap-under", null, typeButtons),
    xtreamFields,
    m3uFields,
    fileFields,
    input("Guide address (optional)", "epg_url", {
      type: "url",
      ...(playlist && playlist.epg_host ? { placeholder: tf('Leave blank to keep the one at {epg_host}', { epg_host: playlist.epg_host }) } : {}),
    }),
    playlist && playlist.epg_host ? check("Stop using that guide address", "clear_epg", false) : null,
    deviceChoice(playlist),
    h("p.muted", null, "The hub reads this playlist's categories now, so it has to reach the address itself."),
  ], "Save", "Reading the playlist...", (form) => {
    const fields = Object.fromEntries(new FormData(form));
    delete fields.m3u_file;
    const id = playlist ? playlist.id : "";
    const file = fileInput.files[0];
    if (byProfiles()) fields.profile_left_out = leftOut(form, "profile");
    else fields.left_out = leftOut(form);
    delete fields.device;
    delete fields.profile;
    if (mode === "file" && file) return upload(file, fields, id);
    if (mode === "file" && !source.file) return Promise.reject(new Error("Choose an M3U file."));
    // A file playlist keeps its file when only its name or guide changes.
    return call("POST", "own/playlist/save", { ...fields, id, xtream: mode === "xtream", clear_epg: fields.clear_epg === "on" });
  });
}

function hexColor(rgb) {
  return `#${rgb.map((part) => part.toString(16).padStart(2, "0")).join("")}`;
}

function rgbColor(hex) {
  return [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));
}

/** The waits a TV may take before "Are you still watching?", in minutes; 0 is the app's own (#115). */
const STILL_WATCHING = [
  ["0", "2 hours 30 minutes (the default)"],
  ["30", "30 minutes"], ["60", "1 hour"], ["90", "1 hour 30 minutes"], ["120", "2 hours"],
  ["180", "3 hours"], ["240", "4 hours"], ["360", "6 hours"], ["480", "8 hours"], ["720", "12 hours"],
];

function settingsEditor(settings) {
  editor("Device Settings", [
    h("p.muted", null, "Every paired device takes these from the hub, replacing its own, including its Parental Control and PIN."),
    choice("Live stream format", "live_stream_format", [["Default", "Default"], ["MpegTs", "MPEGTS (.ts)"], ["Hls", "HLS (.m3u8)"]], settings.live_stream_format),
    choice("Channel order", "live_channel_sort", [["Default", "Default"], ["Az", "A-Z"], ["Za", "Z-A"]], settings.live_channel_sort),
    choice("Update playlists while the app stays open", "auto_update", [["EveryTime", "Every time, at most every 15 minutes"], ["Daily", "Every day"], ["TwoDays", "Every 2 days"]], settings.auto_update),
    choice("Time format", "time_format", [["12", "12 hour: 2:30 PM"], ["24", "24 hour: 14:30"]], settings.time_format_24h ? "24" : "12"),
    choice("Date format", "date_format", settings.date_formats, settings.date_format),
    choice("Language", "language", settings.languages, settings.language),
    choice("Ask \"Are you still watching?\" after live TV plays untouched for", "still_watching", STILL_WATCHING, String(settings.still_watching_minutes || 0)),
    input("User agent", "user_agent", { value: settings.user_agent }),
    check("Subtitles", "subtitles_enabled", settings.subtitles.enabled),
    input("Subtitle size, 12 to 72", "subtitle_size", { type: "number", min: 12, max: 72, step: "any", value: settings.subtitles.size, required: true }),
    h("div.row.gap-under", null,
      h("label", null, "Subtitle color", h("input", { name: "subtitle_color", type: "color", value: hexColor(settings.subtitles.color) })),
      h("label", null, "Background", h("input", { name: "subtitle_background", type: "color", value: hexColor(settings.subtitles.background) }))),
    check("Parental Control", "parental_enabled", settings.parental_enabled),
    input(settings.pin_set ? "New PIN, 4 to 8 digits. Leave blank to keep the saved one" : "PIN, 4 to 8 digits", "new_pin", { type: "password", autocomplete: "new-password", inputmode: "numeric" }),
    input("TMDB API key (optional)", "tmdb_api_key", { type: "password", autocomplete: "off", placeholder: settings.tmdb_set ? "Leave blank to keep the saved one" : "" }),
    settings.tmdb_set ? check("Stop using the saved key", "clear_tmdb", false) : null,
  ], "Save", "Saving...", (form) => {
    const fields = Object.fromEntries(new FormData(form));
    return call("POST", "own/settings", {
      user_agent: fields.user_agent,
      time_format_24h: fields.time_format === "24",
      date_format: fields.date_format,
      language: fields.language,
      still_watching_minutes: Number(fields.still_watching),
      live_stream_format: fields.live_stream_format,
      live_channel_sort: fields.live_channel_sort,
      auto_update: fields.auto_update,
      subtitles: {
        enabled: fields.subtitles_enabled === "on",
        size: Number(fields.subtitle_size),
        color: rgbColor(fields.subtitle_color),
        background: rgbColor(fields.subtitle_background),
      },
      parental_enabled: fields.parental_enabled === "on",
      new_pin: fields.new_pin,
      tmdb_api_key: fields.tmdb_api_key,
      clear_tmdb: fields.clear_tmdb === "on",
    });
  });
}

/** The categories page. The status timer stops here, so a redraw cannot end a drag. */
const browsing = { view: null, kind: "live", filter: "", dragged: null, selected: [], readOnly: false };

/** `readOnly` for a playlist this login may only look at (#62). */
async function openCategories(id, readOnly = false) {
  browsing.readOnly = readOnly;
  clearInterval(timer);
  document.getElementById("problem").textContent = "";
  try {
    browsing.view = await call("POST", "own/categories", { id });
    browsing.kind = (browsing.view.sections.find((section) => section.categories.length) || browsing.view.sections[0]).kind;
    browsing.filter = "";
    browsing.selected = [];
    drawCategories();
  } catch (error) {
    document.getElementById("problem").textContent = t(error.message);
    timer = setInterval(refresh, 1000);
  }
}

function section() {
  return browsing.view.sections.find((known) => known.kind === browsing.kind);
}

async function changeCategories(path, fields, focusKey) {
  const problem = document.getElementById("category-problem");
  problem.textContent = "";
  try {
    browsing.view = await call("POST", path, { id: browsing.view.id, kind: browsing.kind, ...fields });
    drawCategories();
    if (focusKey) {
      // A row at the top or bottom has just lost the button that moved it.
      const button = document.querySelector(`[data-key="${CSS.escape(focusKey)}"]:not(:disabled)`)
        || document.querySelector(`[data-key="${CSS.escape(`hide:${focusKey.slice(focusKey.indexOf(":") + 1)}`)}"]`);
      if (button) button.focus();
    }
  } catch (error) {
    problem.textContent = t(error.message);
  }
}

/**
 * Acts on every selected category at once, saved once: `up`, `down`, `top`, `bottom`, `hide`, `show`,
 * `lock`, or `unlock`. The selection stays, so Up can be pressed again.
 */
function changeSelected(action, focusKey) {
  return changeCategories("own/categories/selected", { names: browsing.selected, action }, focusKey);
}

/** Adds a row to the selection, or takes it out. The selection keeps the order rows were chosen in. */
function toggleSelected(name) {
  const at = browsing.selected.indexOf(name);
  if (at >= 0) browsing.selected.splice(at, 1);
  else browsing.selected.push(name);
  drawCategories();
  const box = document.querySelector(`[data-key="${CSS.escape(`pick:${name}`)}"]`);
  if (box) box.focus();
}

/** Over the list while rows are selected: the row buttons, for all of them. */
function selectionBar() {
  if (browsing.readOnly) return null;
  const { categories } = section();
  const count = browsing.selected.length;
  if (count === 0) return null;
  const at = browsing.selected.map((name) => categories.findIndex((category) => category.name === name)).filter((index) => index >= 0);
  const sorted = [...at].sort((left, right) => left - right);
  // Up is possible while any selected row has an unselected one somewhere above it.
  const canUp = sorted.some((index, n) => index > n);
  const canDown = sorted.some((index, n) => index < categories.length - (sorted.length - n));
  const button = (label, action, enabled = true) => h("button.small", {
    type: "button",
    "data-key": `selected:${action}`,
    disabled: enabled ? null : "",
    onclick: () => changeSelected(action, `selected:${action}`),
  }, label);
  const all = count >= categories.length;
  return h("div.selection", { role: "group", "aria-label": "Selected categories" },
    h("strong", null, `${count} selected`),
    // Adds the rest, in the list's order, after those already chosen.
    h("button.small", {
      type: "button",
      "data-key": "selected:all",
      disabled: all ? "" : null,
      onclick: () => {
        categories.forEach((category) => { if (!browsing.selected.includes(category.name)) browsing.selected.push(category.name); });
        drawCategories();
        const next = document.querySelector('[data-key="selected:top"]:not(:disabled)') || document.querySelector('[data-key="selected:hide"]');
        if (next) next.focus();
      },
    }, "Select All"),
    button("Top", "top", canUp), button("Up", "up", canUp), button("Down", "down", canDown), button("Bottom", "bottom", canDown),
    browsing.view.parental ? [button("Lock", "lock"), button("Unlock", "unlock")] : null,
    button("Hide", "hide"), button("Show", "show"),
    h("button.small", { type: "button", onclick: () => { browsing.selected = []; drawCategories(); } }, "Clear Selection"));
}

/** A category's name, struck through while it is hidden (#94). */
function categoryLabel(name, hidden) {
  return hidden ? [h("s.struck", null, name), h("span.sr-only", null, " (hidden)")] : name;
}

/** A hidden category stays among the hidden ones at the bottom, so it moves only among them (#94). */
function canStep(categories, index, by) {
  const next = categories[index + by];
  return Boolean(next) && next.hidden === categories[index].hidden;
}

/** A Hide or Show button: Show, for a hidden category, is red (#94). */
function hideButtonTag(hidden) {
  return hidden ? "button.small.show-hidden" : "button.small";
}

function categoryRow(category, index, categories) {
  const name = category.name;
  const canUp = canStep(categories, index, -1);
  const canDown = canStep(categories, index, 1);
  if (browsing.readOnly) {
    return h(`li.category${category.hidden ? ".off" : ""}`, null,
      h("span.grow.name", null, categoryLabel(name, category.hidden),
        category.locked ? h("span.muted", null, " (locked)") : null));
  }
  const picked = browsing.selected.includes(name);
  // A selected row's buttons act on the whole selection.
  const together = picked && browsing.selected.length > 1;
  const step = (label, to, enabled) => h("button.small", {
    type: "button",
    "data-key": `${label}:${name}`,
    disabled: enabled ? null : "",
    onclick: () => (together
      ? changeSelected(label.toLowerCase(), `${label}:${name}`)
      : changeCategories("own/category/move", { name, to }, `${label}:${name}`)),
  }, label);
  const row = h(`li.category${category.hidden ? ".off" : ""}${picked ? ".picked" : ""}`, {
    draggable: "true",
    ondragstart: (event) => {
      browsing.dragged = index;
      event.dataTransfer.effectAllowed = "move";
      event.dataTransfer.setData("text/plain", name);
    },
    ondragover: (event) => {
      event.preventDefault();
      row.classList.add("target");
    },
    ondragleave: () => row.classList.remove("target"),
    ondrop: (event) => {
      event.preventDefault();
      const dragged = section().categories[browsing.dragged];
      browsing.dragged = null;
      if (dragged && dragged.name !== name) changeCategories("own/category/move", { name: dragged.name, to: index });
      else row.classList.remove("target");
    },
  },
  h("input.pick", {
    type: "checkbox",
    "data-key": `pick:${name}`,
    "aria-label": `Select ${name}`,
    checked: picked ? "" : null,
    onchange: () => toggleSelected(name),
  }),
  h("span.handle", { "aria-hidden": "true" }, "\u2630"),
  h("span.grow.name", null, categoryLabel(name, category.hidden)),
  step("Top", 0, canUp),
  step("Up", index - 1, canUp),
  step("Down", index + 1, canDown),
  browsing.view.parental ? h("button.small", {
    type: "button",
    "data-key": `lock:${name}`,
    "aria-pressed": category.locked ? "true" : "false",
    onclick: () => (together
      ? changeSelected(category.locked ? "unlock" : "lock", `lock:${name}`)
      : changeCategories("own/category/lock", { name, locked: !category.locked }, `lock:${name}`)),
  }, category.locked ? "Unlock" : "Lock") : null,
  h(hideButtonTag(category.hidden), {
    type: "button",
    "data-key": `hide:${name}`,
    "aria-pressed": category.hidden ? "true" : "false",
    onclick: () => (together
      ? changeSelected(category.hidden ? "show" : "hide", `hide:${name}`)
      : changeCategories("own/category/hide", { name, hidden: !category.hidden }, `hide:${name}`)),
  }, category.hidden ? "Show" : "Hide"));
  return row;
}

function drawCategoryList(list) {
  const { categories } = section();
  const wanted = browsing.filter.trim().toLowerCase();
  const rows = categories
    .map((category, index) => [category, index])
    .filter(([category]) => !wanted || category.name.toLowerCase().includes(wanted))
    .map(([category, index]) => categoryRow(category, index, categories));
  list.replaceChildren(...rows);
}

function drawCategories() {
  const { view } = browsing;
  const current = section();
  const list = h("ul.categories");
  const filter = document.activeElement && document.activeElement.id === "category-filter";
  const scrolled = window.scrollY;
  const problem = document.getElementById("category-problem");
  const said = problem ? problem.textContent : "";
  const hiddenCount = current.categories.filter((category) => category.hidden).length;
  app.replaceChildren(
    h("header", null,
      h("button", { type: "button", onclick: start }, "Back"),
      h("h1", null, view.name)),
    h("section", null,
      h("div.row.gap-under", { role: "tablist" }, view.sections.map((known) => h(`button${known.kind === browsing.kind ? ".primary" : ""}`, {
        type: "button",
        role: "tab",
        "aria-selected": known.kind === browsing.kind ? "true" : "false",
        onclick: () => {
          browsing.kind = known.kind;
          browsing.filter = "";
          browsing.selected = [];
          drawCategories();
        },
      }, `${known.label} (${known.categories.length})`))),
      h("div.row.gap-under", null,
        h("input.grow", {
          id: "category-filter",
          type: "search",
          placeholder: "Find a category",
          "aria-label": "Find a category",
          value: browsing.filter,
          oninput: (event) => {
            browsing.filter = event.target.value;
            drawCategoryList(list);
          },
        }),
        browsing.readOnly ? null : h("button", { type: "button", onclick: () => changeCategories("own/section/hide", { hidden: true }) }, "Hide All"),
        browsing.readOnly ? null : h("button", { type: "button", onclick: () => changeCategories("own/section/hide", { hidden: false }) }, "Show All"),
        browsing.readOnly ? null : h("button", {
          type: "button",
          id: "read-categories",
          onclick: async (event) => {
            event.target.disabled = true;
            event.target.textContent = t("Reading...");
            await changeCategories("own/categories/read");
            const again = document.getElementById("read-categories");
            again.disabled = false;
            again.textContent = t("Read Again");
          },
        }, "Read Again")),
      h("p.problem", { id: "category-problem", role: "alert" }, said),
      current.categories.length === 0
        ? h("p.muted", null, tf('{name} lists no {label} categories, or they have not been read yet. Read Again asks the playlist.', { name: view.name, label: current.label }))
        : browsing.readOnly ? h("p.muted", null, tf('{hiddenCount} of {count} hidden. Only an admin, or whoever added this playlist, can change them.', { hiddenCount, count: current.categories.length }))
        : h("p.muted", null, tf('{matches}. Tick several to move, hide, or show them together. {hiddenCount} of {count} hidden. Changes save straight away, and devices get them at their next check.', { matches: matchMedia("(pointer: coarse)").matches ? "Use a row's buttons to move it" : "Drag a row, or use its buttons", hiddenCount, count: current.categories.length })),
      selectionBar(),
      list),
  );
  drawCategoryList(list);
  window.scrollTo(0, scrolled);
  if (filter) document.getElementById("category-filter").focus();
}

/** As `MAX_PICTURE_BYTES` in core's profiles.rs: a picture travels to every device with the list. */
const MAX_PICTURE = 12 * 1024;
const PICTURE_SIZE = 160;

/** A profile's picture in a circle, or its initial when it has none. The page's rules forbid inline styles. */
function avatar(profile) {
  if (profile.picture) {
    return h("img.avatar", { src: `api/picture/${encodeURIComponent(profile.id)}?v=${profile.picture}`, alt: "" });
  }
  return h("span.avatar", { "aria-hidden": "true" }, (profile.name.trim()[0] || "?").toUpperCase());
}

/**
 * The chosen image as a small square JPEG in base64: cropped to its middle, shrunk, and made
 * smaller still until it fits what the hub takes.
 */
async function shrinkPicture(file) {
  if (!file.type.startsWith("image/")) throw new Error("Choose a picture.");
  let bitmap;
  try {
    bitmap = await createImageBitmap(file);
  } catch {
    throw new Error("That picture could not be read.");
  }
  const side = Math.min(bitmap.width, bitmap.height);
  const canvas = document.createElement("canvas");
  canvas.width = PICTURE_SIZE;
  canvas.height = PICTURE_SIZE;
  const context = canvas.getContext("2d");
  context.imageSmoothingQuality = "high";
  context.drawImage(bitmap, (bitmap.width - side) / 2, (bitmap.height - side) / 2, side, side, 0, 0, PICTURE_SIZE, PICTURE_SIZE);
  for (let quality = 0.9; quality > 0.2; quality -= 0.1) {
    const data = canvas.toDataURL("image/jpeg", quality).split(",")[1];
    if (data.length * 3 / 4 <= MAX_PICTURE) return data;
  }
  throw new Error("That picture could not be made small enough. Choose another.");
}

/** The picture fields of a profile's editor. */
function pictureFields(profile) {
  return [
    h("label", null, profile && profile.picture ? "New picture. Leave empty to keep it" : "Picture (optional)",
      h("input", { name: "picture_file", type: "file", accept: "image/*" })),
    profile && profile.picture ? check("Remove the picture", "clear_picture", false) : null,
  ];
}

/** What the picture fields ask for, as the hub takes it. */
async function pictureChange(form) {
  const file = form.querySelector("input[name=picture_file]").files[0];
  const clear = form.querySelector("input[name=clear_picture]");
  return { picture: file ? await shrinkPicture(file) : "", clear_picture: !file && !!(clear && clear.checked) };
}

/** Profiles: off until the admin turns them on, which needs a first profile. */
function profilesCard(profiles) {
  // A hub run inside the desktop app syncs playlists and settings only.
  if (!profiles.allowed) {
    return h("section", null, h("h2", null, "Profiles"),
      h("p.muted", null, "This Sync Hub was started without profiles."));
  }
  if (!profiles.enabled) {
    return h("section", null, h("h2", null, "Profiles"),
      h("p.muted", null, "With profiles on, each person picks their profile when the app starts, and their favourites, watch progress, and category order follow them to every device. Each person can also log in here to manage their own."),
      profiles.list.length ? h("p.muted", null, profiles.list.length === 1 ? t("1 saved profile comes back when you turn them on.") : tf("{count} saved profiles come back when you turn them on.", { count: profiles.list.length })) : null,
      h("button.primary", {
        type: "button",
        onclick: () => (profiles.list.length ? act("profiles/enable", {}) : profileEditor(null, true)),
      }, "Turn On Profiles"));
  }
  return h("section", null, h("h2", null, tf('Profiles ({count})', { count: profiles.list.length })),
    profiles.list.map((profile) => h("div.device", null,
      avatar(profile),
      h("div.grow", null, h("strong", null, profile.name),
        h("div.muted", null, (profile.admin ? "Admin. " : "") + (profile.has_pin ? "Has a PIN on devices." : "No PIN.") + (profile.hide_locked ? " Locked content is hidden." : ""),
          h("span.access", null, tf('Accessible Playlists ({count})', { count: accessible(profile).length })))),
      draw.admin ? h("button", { type: "button", onclick: () => profileEditor(profile, false) }, "Edit") : null,
      draw.admin ? h("button", {
        type: "button",
        onclick: () => confirmFirst(
          "Remove this profile?",
          tf("{name}'s favourites, watch progress, and category order are deleted from this hub. Devices showing it go back to the profile list.", { name: profile.name }),
          "Remove",
          () => act("profiles/remove", { id: profile.id }),
        ),
      }, "Remove") : null)),
    draw.admin ? h("div.row.gap", null,
      h("button.primary", { type: "button", onclick: () => profileEditor(null, false) }, "Add Profile"),
      h("button", {
        type: "button",
        onclick: () => confirmFirst(
          "Turn off profiles?",
          "Devices stop showing the profile list and go back to their own favourites and progress. The profiles stay on this hub, and come back if you turn them on again.",
          "Turn Off",
          () => act("profiles/disable", {}),
        ),
      }, "Turn Off Profiles")) : null,
    h("p.muted.gap", null, "A person logs in to this page with their profile's name and password. An admin profile can change everything here. Any other sees this page without changing it, but can pair a device, add a playlist, and edit or remove the playlists they added. Each also has their own page, for their favourites, progress, and login."));
}

/** The hub's playlists this profile gets: those that do not leave it out. */
function accessible(profile) {
  return draw.playlists.filter((playlist) => !(playlist.profile_left_out || []).includes(profile.id));
}

/** The editor's list of playlists, ticked for those this profile gets. A new profile gets them all. */
function playlistChoice(profile) {
  const box = h("fieldset.devices", null, h("legend", null, "Accessible Playlists"));
  if (draw.playlists.length === 0) box.append(h("p.muted", null, "This hub has no playlists yet."));
  const allowed = profile ? accessible(profile).map((playlist) => playlist.id) : draw.playlists.map((playlist) => playlist.id);
  draw.playlists.forEach((playlist) => {
    box.append(h("label.check", null,
      h("input", { type: "checkbox", name: "playlist", value: playlist.id, checked: allowed.includes(playlist.id) ? "" : null }),
      playlist.name));
  });
  return box;
}

/**
 * The playlists' connections this profile holds now, each with Close Connection (#115): what
 * plays stops, and the profile cannot have that playlist's connection back for two minutes.
 */
function connectionsBox(profile) {
  const box = h("fieldset.devices", null, h("legend", null, "Connections"));
  const held = profile.connections || [];
  const problem = h("p.problem", { role: "alert" });
  if (held.length === 0) box.append(h("p.muted", null, "Not using any playlist's connection now."));
  held.forEach((connection) => {
    const row = h("div.row.connection", null,
      h("div.grow", null,
        h("strong", null, connection.playlist || t("A playlist")),
        h("div.muted", null, connection.idle
          ? tf("Kept for {device} after it stopped", { device: connection.device })
          : tf("{title} on {device}", { title: connection.title, device: connection.device }))),
      h("button", {
        type: "button",
        onclick: async (event) => {
          event.target.disabled = true;
          problem.textContent = "";
          try {
            const answer = await call("POST", "profiles/close", { id: profile.id, account: connection.account });
            row.replaceWith(h("p.muted", null, tf("Closed {playlist}'s connection.", { playlist: connection.playlist || t("A playlist") })));
            if (answer) draw(answer);
          } catch (error) {
            event.target.disabled = false;
            problem.textContent = t(error.message);
          }
        },
      }, "Close Connection"));
    box.append(row);
  });
  box.append(problem);
  box.append(h("p.muted", null, "Closing a connection stops what plays on it, and this profile cannot use that playlist's connection again for two minutes."));
  return box;
}

/** Adds or edits a profile. Turning profiles on with none saved makes the first one here. */
function profileEditor(profile, enabling) {
  editor(enabling ? "Turn On Profiles" : profile ? `Edit ${profile.name}` : "Add Profile", [
    enabling ? h("p.muted", null, "Profiles need at least one. Make the first now, such as your own.") : null,
    input("Name", "name", { value: profile ? profile.name : "", required: true, maxlength: 40 }),
    input(profile ? "New password for their page. Leave blank to keep it" : "Password for their page, at least 8 characters", "password", { type: "password", autocomplete: "new-password", required: profile ? null : "" }),
    input(profile && profile.has_pin ? "New PIN on devices. Leave blank to keep it" : "PIN on devices, 4 to 8 digits (optional)", "pin", { type: "password", autocomplete: "off", inputmode: "numeric" }),
    profile && profile.has_pin ? check("Remove the PIN", "clear_pin", false) : null,
    ...pictureFields(profile),
    enabling ? null : playlistChoice(profile),
    check("Is Admin", "admin", profile ? profile.admin : false),
    h("p.muted", null, "An admin has full access to this page and to Watch. Anyone else sees this page without changing it, but can pair a device, add a playlist, and edit or remove the playlists they added."),
    profile ? connectionsBox(profile) : null,
    check("Hide locked content", "hide_locked", profile ? profile.hide_locked : false),
    h("p.muted", null, "Locked categories and titles do not show at all on devices while this profile is open, instead of asking for the parental PIN. It needs Parental Control on with a PIN, in Device Settings. Lock categories under a playlist here, or titles on a device."),
  ], enabling ? "Turn On" : "Save", "Saving...", async (form) => {
    const fields = Object.fromEntries(new FormData(form));
    const body = { id: profile ? profile.id : "", name: fields.name, password: fields.password, pin: fields.pin, clear_pin: fields.clear_pin === "on", hide_locked: fields.hide_locked === "on", admin: fields.admin === "on", ...await pictureChange(form) };
    if (!enabling) body.playlists = [...form.querySelectorAll("input[name=playlist]:checked")].map((box) => box.value);
    return call("POST", enabling ? "profiles/enable" : "profiles/save", body);
  });
}

function clientsCard(clients) {
  return h("section", null, h("h2", null, tf('Sync clients ({count})', { count: clients.length })),
    clients.length === 0 ? h("p.muted", null, "None yet.") : null,
    clients.map((client) => h("div.device", null,
      h("div.grow", null, h("strong", null, client.name),
        client.host
          ? h("div.muted", null, tf('The PC running this Sync Hub. Last seen {last_seen}.', { last_seen: ago(client.last_seen) }))
          : h("div.muted", null, tf('{profile} {paired_at}. Last seen {last_seen}.', { profile: client.profile ? tf("Signed in as {profile}", { profile: client.profile }) : t("Paired"), paired_at: ago(client.paired_at), last_seen: ago(client.last_seen) })),
        client.playing ? h("div.playing", null, `Playing ${client.playing}`) : null),
      // The PC running the hub follows it while the hub runs there, so it cannot be removed (#83).
      draw.admin && !client.host ? h("button", {
        type: "button",
        onclick: () => confirmFirst(
          "Remove this client?",
          client.profile
            ? tf('{name} will no longer get settings from this hub. It keeps its copy, and would need to sign in again to come back.', { name: client.name })
            : tf('{name} will no longer get settings from this hub. It keeps its copy, and would need a new access token to come back.', { name: client.name }),
          "Remove",
          () => act("clients/remove", { id: client.id }),
        ),
      }, "Remove") : null)));
}

/** Set after a restore, so the login form says why everyone has to log in again. */
let restoredNote = false;

/** Sends a backup to restore (#102). It takes everything's place, then everyone logs in again. */
async function restoreBackup(file) {
  const problem = document.getElementById("problem");
  problem.textContent = "";
  if (file.size > MAX_UPLOAD) {
    problem.textContent = t("That file is larger than the hub takes, 100 MB.");
    return;
  }
  const reply = await fetch("api/backup/restore", { method: "POST", headers: { "content-type": "application/gzip" }, body: file }).catch(() => null);
  const answer = reply ? await reply.json().catch(() => ({})) : {};
  if (reply && reply.ok) {
    restoredNote = true;
    return start();
  }
  if (reply && reply.status === 401) return start();
  problem.textContent = t(answer.error || "The hub did not take the backup.");
}

/** Back Up and Restore, for an admin (#102). Nothing is kept on the hub: the backup downloads at once. */
function backupCard() {
  const picker = h("input", { type: "file", accept: ".gz,.tgz,application/gzip", hidden: true });
  picker.addEventListener("change", () => {
    const file = picker.files[0];
    picker.value = "";
    if (!file) return;
    confirmFirst(
      "Restore this backup?",
      tf('Everything this hub keeps is replaced by {file}: its playlists, devices, profiles with their favourites and watch progress, and the admin login. Everyone logged in here logs in again.', { file: file.name }),
      "Restore",
      () => restoreBackup(file),
    );
  });
  return h("section", null, h("h2", null, "Backup"),
    h("p.muted", null, "Download everything this hub keeps in one file: its playlists, settings, paired devices, profiles with their favourites, Recently Viewed, and watch progress, and the admin login. The file name has the date and time. Keep it somewhere safe, since it holds every playlist's login."),
    h("div.row.gap", null,
      h("a.button.primary", { href: "api/backup", download: "" }, "Back Up and Download"),
      h("button", { type: "button", onclick: () => picker.click() }, "Restore from a Backup"),
      picker));
}

/** What paired Android devices can update to, and where releases come from. */
function updatesText(updates) {
  if (!updates.on) {
    return updates.offering
      ? tf('Update {offering} is offered to paired Android devices. Set OPENIPTV_UPDATE_REPO or OPENIPTV_UPDATE_TOKEN for newer ones to come by themselves.', { offering: updates.offering })
      : "Android updates are off. Set OPENIPTV_UPDATE_REPO to the repository with the releases, and OPENIPTV_UPDATE_TOKEN if it is private, so paired Android devices can update from this hub.";
  }
  const offering = updates.offering ? tf('Paired Android devices can update to {offering}.', { offering: updates.offering }) : "No Android build found yet.";
  const from = updates.releases ? tf(' Releases are read from {releases}', { releases: updates.releases }) : "";
  const problem = updates.problem && /[.!?]$/.test(updates.problem) ? updates.problem : `${updates.problem}.`;
  return updates.problem ? tf('{offering} The last check failed: {problem}{from}', { offering, problem, from }) : tf('{offering} New releases are checked every six hours.{from}', { offering, from });
}

/** A round icon and its label beside the header's buttons, whose words show on hover, or on a
 * tap on a touch screen (#74). */
function headerTip(kind, label, text) {
  return h(`span.tip.${kind}`, { tabindex: "0", role: "note", "aria-label": `${label}: ${text}` },
    h("span.tip-icon", { "aria-hidden": "true" }, kind === "info" ? "i" : "↑"),
    h("span.tip-label", null, label),
    h("span.bubble", { "aria-hidden": "true" }, text));
}

/** Information about updates, and Update Available while the hub is behind its releases (#74). */
function updateTips(updates) {
  if (!updates) return [];
  const tips = [headerTip("info", "Information", updatesText(updates))];
  if (updates.hub_behind) {
    tips.push(headerTip("update", "Update Available", tf('This hub is not running the latest build, update to {hub_behind}. In Docker, pull or build the image again, then recreate the container.', { hub_behind: updates.hub_behind })));
  }
  return tips;
}

function draw(status) {
  // False for a profile that is not an admin, which sees the page but changes little (#62).
  draw.admin = status.admin !== false;
  // The paired devices, for the playlist editor's list of who gets a playlist.
  draw.clients = status.clients || [];
  // And the profiles, which take the devices' place there while they are on.
  draw.profiles = status.profiles;
  // And the hub's playlists, for each profile's line and editor.
  draw.playlists = (status.own && status.own.playlists) || [];
  // Leaves a dialog and what someone is selecting alone unless something changed.
  // The clock changes every minute, so it is set in place rather than drawing the page again.
  const clock = document.getElementById("hub-time");
  if (clock) clock.textContent = status.hub.time || "";
  const text = JSON.stringify({ ...status, hub: { ...status.hub, time: null }, token: status.token && status.token.code });
  const unchanged = draw.last === text;
  draw.last = text;
  if (unchanged && !status.token) return;
  const problem = document.getElementById("problem");
  app.replaceChildren(
    h("header", null,
      h("img", { src: "icon.svg", alt: "" }),
      h("h1", null, status.hub.name),
      // On a phone the version and time take one line under the name, and the buttons share the next (#70).
      h("div.meta", null,
        h("span.muted", null, status.hub.version),
        h("span.muted", { id: "hub-time", title: "This hub's time and time zone" }, status.hub.time || "")),
      h("div.actions", null,
        ...updateTips(status.updates),
        watchLink(),
        pageInfo.profile ? h("button", { type: "button", onclick: () => { clearInterval(timer); openMine(); } }, "My Profile") : null,
        h("button", { type: "button", onclick: async () => { await call("POST", "logout"); start(); } }, "Log Out"))),
    h("p.problem", { id: "problem", role: "alert" }, problem ? problem.textContent : ""),
    // replaceChildren would write a null out as text.
    ...(draw.admin ? [] : [h("p.muted", null, "You can pair a device, add a playlist, and edit or remove the playlists you added. Everything else here only an admin can change.")]),
    playlistsCard(status.own),
    profilesCard(status.profiles),
    tokenCard(status.token, status.hub),
    clientsCard(status.clients),
    ...(draw.admin ? [backupCard()] : []),
    h("p.muted", null, "Anyone who logs in here can pair a device, and a paired device receives every playlist's login. Keep this page on your own network, or behind HTTPS."),
  );
}

function refresh() {
  call("GET", "status").then(draw).catch((error) => {
    const problem = document.getElementById("problem");
    if (problem) problem.textContent = t(error.message);
  });
}

async function start() {
  clearInterval(timer);
  draw.last = null;
  document.getElementById("confirm").close();
  document.getElementById("editor").close();
  const info = await (await fetch("api/info")).json();
  pageInfo = info;
  watchOn = Boolean(info.watch);
  if (info.needs_setup) return showSetup();
  if (!info.logged_in) return showLogin();
  if (info.role === "profile") return openMine();
  refresh();
  timer = setInterval(refresh, 1000);
}

// ---- A profile's own page ----

const mine = { view: null, playlist: null, kind: "live" };

/** Watch, the hub's own player, which this login also opens, while it is turned on. */
let watchOn = false;
/** What `api/info` said: whether this login is a profile, which also has its own page. */
let pageInfo = {};
function watchLink() {
  if (!watchOn) return null;
  return h("a.button", { href: "watch/", title: "Watch your playlists in this browser, or install it on a phone" }, "Watch");
}

function logOutButton() {
  return h("button", { type: "button", onclick: async () => { await call("POST", "logout"); start(); } }, "Log Out");
}

async function openMine() {
  try {
    showMine(await call("GET", "me"));
  } catch (error) {
    app.replaceChildren(h("section.narrow", null, h("p.problem", null, error.message), logOutButton()));
  }
}

function showMine(view) {
  mine.view = view;
  if (view.gone) {
    app.replaceChildren(h("section.narrow", null, h("p", null, "This profile is gone."), logOutButton()));
    return;
  }
  if (!view.playlists.some((playlist) => playlist.id === mine.playlist)) mine.playlist = view.playlists.length ? view.playlists[0].id : null;
  drawMine();
}

async function changeMine(path, fields) {
  const problem = document.getElementById("mine-problem");
  problem.textContent = "";
  try {
    showMine(await call("POST", `me/${path}`, { playlist: mine.playlist, ...fields }));
  } catch (error) {
    problem.textContent = t(error.message);
  }
}

function stepButtons(path, fields, index, last) {
  const step = (label, to, enabled) => h("button.small", { type: "button", disabled: enabled ? null : "", onclick: () => changeMine(path, { ...fields, step: to }) }, label);
  return [step("Top", "top", index > 0), step("Up", "up", index > 0), step("Down", "down", index < last)];
}

function favouritesCard(playlist) {
  const list = playlist.favourites;
  return h("section", null, h("h2", null, tf('Favourites ({count})', { count: list.length })),
    list.length === 0 ? h("p.muted", null, "None yet. Mark a favourite on any device and it shows here.") : null,
    h("ul.categories", null, list.map((favourite, index) => h("li.category", null,
      h("span.grow.name", null, favourite.title, favourite.kind ? h("span.muted", null, ` ${favourite.kind}`) : null),
      stepButtons("favourite/move", { id: favourite.id }, index, list.length - 1),
      h("button.small", { type: "button", onclick: () => changeMine("favourite/remove", { id: favourite.id }) }, "Remove")))));
}

function progressCard(playlist) {
  const list = playlist.progress;
  const describe = (entry) => (entry.completed ? "watched" : entry.percent != null ? `${entry.percent}% watched` : "");
  return h("section", null, h("h2", null, tf('Watch Progress ({count})', { count: list.length })),
    list.length === 0 ? h("p.muted", null, "Nothing watched yet on this playlist.") : h("p.muted", null, "Latest first. This is also each section's Recently Viewed."),
    h("ul.categories", null, list.map((entry) => h("li.category", null,
      h("span.grow.name", null, entry.title, h("span.muted", null, ` ${entry.kind}${describe(entry) ? `, ${describe(entry)}` : ""}`)),
      h("button.small", { type: "button", onclick: () => changeMine("progress/clear", { id: entry.id }) }, "Clear")))),
    list.length ? h("button.danger", {
      type: "button",
      onclick: () => confirmFirst("Clear all watch progress?", tf('Everything watched on {name} is forgotten, on every device. Favourites stay.', { name: playlist.name }), "Clear All", () => changeMine("progress/clear", {})),
    }, "Clear All") : null);
}

function mineCategoriesCard(playlist) {
  const current = playlist.sections.find((known) => known.kind === mine.kind) || playlist.sections[0];
  const list = current.categories;
  return h("section", null, h("h2", null, "Categories"),
    h("p.muted", null, playlist.own ? "Your own order. It follows you to every device." : "The hub's order. Move or hide one to make it your own on every device."),
    h("div.row.gap-under", { role: "tablist" }, playlist.sections.map((known) => h(`button${known.kind === current.kind ? ".primary" : ""}`, {
      type: "button",
      role: "tab",
      "aria-selected": known.kind === current.kind ? "true" : "false",
      onclick: () => { mine.kind = known.kind; drawMine(); },
    }, `${known.label} (${known.categories.length})`))),
    list.length === 0 ? h("p.muted", null, "None listed, or the hub has not read them yet.") : null,
    h("ul.categories", null, list.map((category, index) => h(`li.category${category.hidden ? ".off" : ""}`, null,
      h("span.grow.name", null, categoryLabel(category.name, category.hidden)),
      stepButtons("category/move", { kind: current.kind, name: category.name }, index, list.length - 1),
      h(hideButtonTag(category.hidden), { type: "button", onclick: () => changeMine("category/hide", { kind: current.kind, name: category.name, hidden: !category.hidden }) }, category.hidden ? "Show" : "Hide")))),
    playlist.own ? h("button", { type: "button", onclick: () => changeMine("categories/hub", {}) }, "Use the Hub's Order") : null);
}

function accountCard(view) {
  const passwordEditor = () => editor("Change Password", [
    input("Current password", "current", { type: "password", autocomplete: "current-password", required: "" }),
    input("New password, at least 8 characters", "password", { type: "password", autocomplete: "new-password", required: "" }),
  ], "Change", "Saving...", async (form) => {
    showMine(await call("POST", "me/password", Object.fromEntries(new FormData(form))));
    return null;
  });
  const pinEditor = () => editor(view.has_pin ? "Change PIN" : "Set a PIN", [
    h("p.muted", null, "Devices ask for it before opening your profile."),
    input("PIN, 4 to 8 digits", "pin", { type: "password", autocomplete: "off", inputmode: "numeric" }),
    view.has_pin ? check("Remove the PIN", "clear_pin", false) : null,
  ], "Save", "Saving...", async (form) => {
    const fields = Object.fromEntries(new FormData(form));
    showMine(await call("POST", "me/pin", { pin: fields.pin, clear_pin: fields.clear_pin === "on" }));
    return null;
  });
  const pictureEditor = () => editor(view.picture ? "Change Picture" : "Add a Picture", [
    h("p.muted", null, "Shown on every device in place of your initial."),
    ...pictureFields(view),
  ], "Save", "Saving...", async (form) => {
    showMine(await call("POST", "me/picture", await pictureChange(form)));
    return null;
  });
  return h("section", null, h("h2", null, "Your Login"),
    h("div.row.gap", null,
      h("button", { type: "button", onclick: passwordEditor }, "Change Password"),
      h("button", { type: "button", onclick: pinEditor }, view.has_pin ? "Change PIN" : "Set a PIN"),
      h("button", { type: "button", onclick: pictureEditor }, view.picture ? "Change Picture" : "Add a Picture")));
}

function drawMine() {
  const { view } = mine;
  const playlist = view.playlists.find((known) => known.id === mine.playlist);
  const said = document.getElementById("mine-problem");
  const scrolled = window.scrollY;
  // replaceChildren takes nodes only, so the optional and grouped ones are flattened first.
  app.replaceChildren(...[
    h("header", null,
      avatar(view),
      h("h1", null, view.name),
      watchLink(),
      pageInfo.role === "admin" || pageInfo.role === "member" ? h("button", { type: "button", onclick: start }, "Sync Hub") : null,
      logOutButton()),
    h("p.problem", { id: "mine-problem", role: "alert" }, said ? said.textContent : ""),
    view.playlists.length > 1 ? h("div.row.gap-under", { role: "tablist" }, view.playlists.map((known) => h(`button${known.id === mine.playlist ? ".primary" : ""}`, {
      type: "button",
      role: "tab",
      "aria-selected": known.id === mine.playlist ? "true" : "false",
      onclick: () => { mine.playlist = known.id; drawMine(); },
    }, known.name))) : null,
    playlist ? [favouritesCard(playlist), progressCard(playlist), mineCategoriesCard(playlist)] : h("section", null, h("p.muted", null, "The hub has no playlists yet.")),
    accountCard(view),
    h("p.muted", null, "Changes reach a device the next time it checks the hub."),
  ].flat().filter(Boolean));
  window.scrollTo(0, scrolled);
}

loadWords().then(() => {
  // The confirmation dialog's Cancel is in index.html.
  document.getElementById("confirm-no")?.replaceChildren(words("Cancel"));
  start();
});
