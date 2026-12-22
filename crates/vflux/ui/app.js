// The vflux test page. It shows what the node reports and sends what the tester asks for; it decides
// nothing itself. GSAP moves things; every number shown comes from the node, and every word from ui/lang.
"use strict";

const $ = (id) => document.getElementById(id);
const text = (el, t) => { if (el.textContent !== t) el.textContent = t; };

// ── Words ──────────────────────────────────────────────────────────────────────────────────────

// Every word on this page is in lang/en.json, or the file of another language beside it, by name. A
// {part} in curly brackets is filled in here. In the page itself, data-t names the words of an element.
const LANGUAGES = ["en", "zh-CN"];
const ours = (tag) => LANGUAGES.includes(tag) ? tag : /^zh(-CN|-SG|-Hans.*)?$/i.test(tag) ? "zh-CN" : /^en\b/.test(tag) ? "en" : null;
const language = ours(localStorage.getItem("language") ?? "") ?? navigator.languages.map(ours).find(Boolean) ?? "en";
const read = async (name) => (await fetch(`lang/${name}.json`)).json();
const english = await read("en"), words = language === "en" ? english : await read(language);

const t = (name, parts = {}) => (words[name] ?? english[name] ?? name).replace(/\{(\w+)\}/g, (all, part) => parts[part] ?? all);

// fluxnode and hardware files speak English only. What they are known to say is under "other." in the files.
const OTHERS = Object.entries(english).filter(([name]) => name.startsWith("other.")).map(([name, text]) => {
  const parts = [];
  const pattern = text.replace(/[.*+?^$()|[\]\\]/g, "\\$&").replace(/\{(\w+)\}/g, (_, part) => { parts.push(part); return "(.+?)"; });
  return { name, parts, pattern: new RegExp(`^${pattern}$`) };
});
function translated(text) {
  for (const o of OTHERS) {
    const found = text.match(o.pattern);
    if (found) return t(o.name, Object.fromEntries(o.parts.map((part, i) => [part, found[i + 1]])));
  }
  return text; // fallback: words from elsewhere that are in neither file are shown as they came
}
/** What vflux says: the name of some words and their parts, or plain text from somewhere else. */
const told = (m) => m == null ? null : !m.name ? translated(m.text) : t(m.name, Object.fromEntries(Object.entries(m.parts).map(([part, v]) => [part, told(v)])));

/** Puts words in an element, before anything else that is in it. *Words like these* are strong. */
function fill(el, s) {
  if (el.firstElementChild) {
    const first = el.firstChild.nodeType === Node.TEXT_NODE ? el.firstChild : el.insertBefore(new Text(), el.firstChild);
    first.data = `${s} `;
    return;
  }
  el.replaceChildren(...s.split("*").map((part, i) => {
    if (!(i % 2)) return part;
    const strong = document.createElement("strong");
    strong.textContent = part;
    return strong;
  }));
}
for (const root of [document, $("bay").content]) {
  for (const el of root.querySelectorAll("[data-t]")) fill(el, t(el.dataset.t));
  for (const a of ["aria-label", "placeholder"]) for (const el of root.querySelectorAll(`[data-t-${a}]`)) el.setAttribute(a, t(el.getAttribute(`data-t-${a}`)));
}
document.documentElement.lang = language;
const another = LANGUAGES[(LANGUAGES.indexOf(language) + 1) % LANGUAGES.length];
$("language").lang = another;
text($("language"), t("language.other"));
$("language").onclick = () => { localStorage.setItem("language", another); location.reload(); };

const MODES = ["full-charge", "full-discharge", "match-load", "match-solar", "hold"];
const kw = (v, places = 0) => v == null ? t("no-reading") : `${Math.abs(v).toFixed(places)} kW`;
/** kW with a decimal only where it says something. */
const about = (v) => v == null ? t("no-reading") : `${Number(Math.abs(v).toFixed(Math.abs(v) < 10 ? 1 : 0))} kW`;
const near = (v) => v != null && Math.abs(v) < .05;
const seconds = (s) => s == null ? "" : s >= 120 ? t("time.min", { n: Math.round(s / 60) }) : t("time.s", { n: Math.round(s) });
let state = null; // the last state from the server

// ── Talking to the server ──────────────────────────────────────────────────────────────────────

function showError(message) {
  text($("error"), message ?? "");
  $("error").hidden = !message;
}

/** Asks for something. Returns the reason if it was refused. */
async function ask(action, quietly = false) {
  try {
    const r = await fetch("api/do", {
      method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(action),
    });
    const answer = await r.json();
    if (!r.ok) throw new Error(told(answer.error));
    if (!quietly) showError(null);
    show(answer);
    return null;
  } catch (e) {
    const why = e instanceof TypeError ? t("error.gone") : e.message;
    if (!quietly) showError(why);
    return why;
  }
}

async function poll() {
  try {
    const r = await fetch("api/state");
    show(await r.json());
  } catch {
    banner(t("banner.gone"));
    connected(false);
  }
  setTimeout(poll, 500);
}

/** Reads a number the tester typed. Empty gives `empty`. */
function typed(input, empty) {
  const s = input.value.trim();
  if (s === "") return empty;
  const v = Number(s);
  if (!Number.isFinite(v) || v < 0) {
    input.focus();
    throw new Error(t("error.not-number", { text: s }));
  }
  return v;
}

const attempt = async (f) => { try { await f(); } catch (e) { showError(e.message); } };

// ── Movement ───────────────────────────────────────────────────────────────────────────────────

// The movement shows which way power flows, so it starts on for everyone. The button turns it off,
// and the browser remembers.
let moving = localStorage.getItem("movement") !== "off";
let up = false; // whether the node is answering
const secs = (s) => moving ? s : 0;

const breathe = gsap.fromTo(document.documentElement, { "--live": 1 }, { "--live": .4, duration: 1, ease: "sine.inOut", yoyo: true, repeat: -1, paused: true });
const rays = gsap.to("#rays", { rotation: 360, svgOrigin: "0 0", duration: 24, ease: "none", repeat: -1, paused: true });

function setMoving() {
  $("motion").setAttribute("aria-pressed", String(moving));
  text($("motion"), t(moving ? "movement.on" : "movement.off"));
  for (const x of [breathe, rays]) moving && up ? x.play() : x.pause(moving ? undefined : 0);
  for (const w of Object.values(wires)) if (w.power) flow(w.name, w.kw);
}
$("motion").onclick = () => {
  moving = !moving;
  localStorage.setItem("movement", moving ? "on" : "off");
  setMoving();
};
function connected(yes) {
  if (up !== yes) { up = yes; setMoving(); }
}

/** Moves a number to its new value over a moment. */
const counters = new Map();
function count(el, value, format) {
  const c = counters.get(el) ?? { v: value };
  counters.set(el, c);
  if (value == null || c.v == null) { gsap.killTweensOf(c); c.v = value; return text(el, format(value)); }
  gsap.to(c, { v: value, duration: secs(.4), overwrite: true, onUpdate: () => text(el, format(c.v)) });
  if (!moving || c.v === value) text(el, format(value));
}

// ── The wires ──────────────────────────────────────────────────────────────────────────────────

// Power wires carry dots that move at a speed set by the measured kW, in its direction. Message wires
// carry one dot for each message. Each has a pill on it that says what it carries now.
const SVG = "http://www.w3.org/2000/svg";
const SPACING = 26;
const wires = {};
for (const [name, power] of [["boundary", 1], ["feed", 1], ["others", 1], ["grid", 1], ["dc", 1], ["battery", 1], ["cars", 1], ["sun", 1],
  ["trade", 0], ["site-limits", 0], ["setpoint", 0], ["drive", 0]]) {
  const label = name === "feed" || name === "drive" ? null : t(`wire.${name}`);
  const path = document.createElementNS(SVG, "path"), dots = document.createElementNS(SVG, "g");
  path.setAttribute("class", power ? "power" : "signal");
  $("wires").append(path, dots);
  const w = { name, power, path, dots, label, length: 0, phase: 0, kw: 0, shown: false };
  if (label) {
    w.pill = document.createElement("div");
    w.pill.className = `pill${power ? "" : " message"}`;
    const i = document.createElement("i");
    w.says = document.createElement("span");
    i.textContent = power ? `${label} ` : "";
    text(w.says, power ? "" : label);
    w.pill.append(i, w.says);
    if (name === "others") w.pill.classList.add("side");
    $("pills").append(w.pill);
  }
  wires[name] = w;
}

function dot(w) {
  const c = document.createElementNS(SVG, "circle");
  c.setAttribute("class", `dot ${w.power ? w.name : "message"}`);
  c.setAttribute("r", w.power ? 4 : 5);
  w.dots.append(c);
  return c;
}

const isRemote = () => document.body.classList.contains("loop-remote");
function place() {
  const o = $("levels").getBoundingClientRect();
  const wide = getComputedStyle($("wires")).display !== "none";
  const at = (id) => {
    const r = $(id).getBoundingClientRect();
    return { l: r.left - o.left, r: r.right - o.left, t: r.top - o.top, b: r.bottom - o.top, x: (r.left + r.right) / 2 - o.left };
  };
  const down = (x, y1, y2, pill = (y1 + y2) / 2) => ({ d: `M${x},${y1} V${y2}`, x, y: pill });
  const conv = at("conv"), bus = at("bus"), edge = at("edge"), node = at("node"), supply = at("supply"), others = at("others"), ac = at("ac-bus");
  const gutter = others.l - 28; // the way down past Flux Edge
  const gap = (above) => (above.b + ac.t) / 2;
  const other = isRemote() ? at("watch") : node; // what stands beside the grid converter
  const shape = {
    boundary: down(supply.x, at("level-site").t, supply.t),
    feed: down(supply.x, supply.b, ac.t),
    others: { d: `M${others.l},${others.t + 40} H${gutter} V${ac.t}`, x: gutter, y: gap(isRemote() ? node : edge) },
    grid: down(conv.x, ac.b, conv.t),
    dc: down(conv.x, conv.b, bus.t),
    trade: down(at("trade").x, edge.b, node.t, isRemote() ? undefined : gap(edge)),
    "site-limits": down(at("site-limits").x, edge.b, node.t, isRemote() ? undefined : gap(edge)),
    setpoint: isRemote() && down(other.x, node.b, other.t, gap(node)),
    drive: { d: `M${other.l},${conv.t + 60} H${conv.r}` },
  };
  for (const name of ["battery", "cars", "sun"]) if (!$(name).hidden) shape[name] = down(at(name).x, bus.b, at(name).t);
  for (const w of Object.values(wires)) {
    const s = wide && shape[w.name];
    w.shown = !!s;
    for (const el of [w.path, w.dots]) el.style.display = s ? "" : "none";
    if (w.pill) w.pill.hidden = !s?.y;
    w.length = 0;
    if (!s) continue;
    w.path.setAttribute("d", s.d);
    if (w.pill && s.y) [w.pill.style.left, w.pill.style.top] = [`${s.x}px`, `${s.y}px`];
    w.length = w.path.getTotalLength();
    if (w.power) {
      const n = Math.max(1, Math.floor(w.length / SPACING));
      while (w.dots.childElementCount < n) dot(w);
      while (w.dots.childElementCount > n) w.dots.lastChild.remove();
    }
  }
}
new ResizeObserver(place).observe($("levels"));

gsap.ticker.add((_, ms) => {
  if (!moving || !up) return;
  for (const w of Object.values(wires)) {
    if (!w.power || near(w.kw) || !w.length) continue;
    w.phase += Math.sign(w.kw) * (18 + Math.abs(w.kw)) * ms / 1000;
    const gap = w.length / w.dots.childElementCount;
    [...w.dots.children].forEach((c, i) => {
      const at = (((i * gap + w.phase) % w.length) + w.length) % w.length;
      const p = w.path.getPointAtLength(at);
      c.setAttribute("cx", p.x); c.setAttribute("cy", p.y);
      c.setAttribute("opacity", Math.min(1, at / 10, (w.length - at) / 10));
    });
  }
});
/** Sets how much power a wire carries; more than zero means down the page. */
function flow(name, v) {
  wires[name].kw = v ?? 0;
  wires[name].dots.style.visibility = near(v ?? 0) || !moving ? "hidden" : "visible";
}
function message(name) {
  const w = wires[name];
  if (!moving || !w.length || document.hidden) return;
  const c = dot(w), p = { at: 0 };
  gsap.to(p, {
    at: w.length, duration: .6, ease: "sine.inOut", onComplete: () => c.remove(),
    onUpdate: () => { const q = w.path.getPointAtLength(p.at); c.setAttribute("cx", q.x); c.setAttribute("cy", q.y); },
  });
}
function wire(name, state) {
  const w = wires[name];
  w.path.classList.toggle("off", state === "stopped");
  w.path.classList.toggle("broken", state === "broken");
  w.pill?.classList.toggle("broken", state === "broken");
  if (w.says && !w.power) text(w.says, state ? t(`wire.${state}`) : w.label);
}

// ── Building the parts that repeat ─────────────────────────────────────────────────────────────

const modeButtons = MODES.map((m) => {
  const b = document.createElement("button");
  b.type = "button";
  b.textContent = t(`mode.${m}`);
  b.className = "drive";
  b.onclick = () => attempt(() => send(m));
  $("mode-list").append(b);
  return [m, b];
});

for (let i = 0; i < 10; i++) {
  const l = document.createElementNS(SVG, "line"), a = i * Math.PI / 5;
  for (const [k, v] of [["x1", 23 * Math.cos(a)], ["y1", 23 * Math.sin(a)], ["x2", 32 * Math.cos(a)], ["y2", 32 * Math.sin(a)]]) l.setAttribute(k, v);
  $("rays").append(l);
}

const bays = ["a", "b"].map((connector, i) => {
  const el = $("bay").content.cloneNode(true).firstElementChild;
  const find = (s) => el.querySelector(s);
  const bay = { el, car: find(".car"), says: find(".says"), gets: find(".gets"), kw: find(".kw"), kwh: find(".kwh"), go: find(".go"), leave: find(".leave"), here: null };
  const x = connector.toUpperCase();
  text(find(".which"), t("cars.car", { x }));
  bay.kw.value = [150, 60][i];
  bay.kw.setAttribute("aria-label", t("cars.wants-label", { x }));
  bay.kwh.setAttribute("aria-label", t("cars.up-to-label", { x }));
  for (const b of [bay.go, bay.leave, bay.kw, bay.kwh]) b.classList.add("drive");
  find("form").onsubmit = (e) => {
    e.preventDefault();
    attempt(() => ask({ do: "car-arrives", connector, kw: typed(bay.kw, 0), kwh: typed(bay.kwh, null) }));
  };
  bay.leave.onclick = () => ask({ do: "car-leaves", connector });
  $("bays").append(el);
  return bay;
});

// ── Making things fail ─────────────────────────────────────────────────────────────────────────

let failing = new Set(); // what the tester has asked for, so that quick clicks add up
let failAsks = 0;
const failButtons = [...document.querySelectorAll("[data-fail]")];
for (const b of failButtons) {
  b.classList.add("drive");
  b.onclick = async () => {
    const name = b.dataset.fail;
    if (!failing.delete(name)) failing.add(name);
    failAsks++;
    await ask({ do: "fail", names: [...failing] });
    failAsks--;
  };
}
const linkCut = (s) => s.cut || (!!s.sim?.loop_remote && s.sim.failures.includes("hardware-silent"));
const linkButtons = [...document.querySelectorAll("[data-link]")];
for (const b of linkButtons) b.onclick = () => ask({ do: "link", on: linkCut(state) });

// ── Controls ───────────────────────────────────────────────────────────────────────────────────

const limitInputs = ["import", "export", "charge", "discharge", "stop"].map((n) => [n, $(`in-${n}`)]);
let limitsEdited = false;
for (const [, el] of limitInputs) { el.classList.add("drive"); el.oninput = () => { limitsEdited = true; }; }

async function send(mode) {
  const [most_in, most_out, charge, discharge, stop] = limitInputs.map(([n, el]) => typed(el, n === "stop" ? null : "unlimited"));
  if (!await ask({ do: "command", mode, import: most_in, export: most_out, charge, discharge, stop })) limitsEdited = false;
}
$("limits").onsubmit = (e) => {
  e.preventDefault();
  attempt(() => send(MODES.includes(state.command.mode) ? state.command.mode : "match-solar"));
};
$("limits").querySelector("button").classList.add("drive");
$("clear").classList.add("drive");
$("clear").onclick = () => ask({ do: "clear-faults" });
$("stop-trade").onclick = () => ask({ do: "flux", on: !state.flux.on });
$("stop-site-limits").onclick = () => setSupply({}, !state.site.on);

const supplyInputs = [["import_kw", "in-mic"], ["export_kw", "in-mec"], ["load_max_kw", "in-load-max"], ["solar_max_kw", "in-pv-max"]].map(([key, id]) => [key, $(id)]);
const SUPPLY = ["import_kw", "export_kw", "load_kw", "load_max_kw", "solar_kw", "solar_max_kw"];
let wanted = null; // what the tester has asked for, so that quick clicks add up
let supplyAsks = 0;
const supplyNow = () => wanted ?? state.site;
async function setSupply(change, on = state.site.on) {
  const supply = Object.fromEntries(SUPPLY.map((key) => [key, change[key] ?? supplyNow()[key]]));
  // Lowering the most brings what flows now down with it.
  for (const x of ["load", "solar"]) supply[`${x}_kw`] = Math.min(supply[`${x}_kw`], supply[`${x}_max_kw`]);
  wanted = supply;
  supplyAsks++;
  const why = await ask({ do: "site", on, supply });
  if (!--supplyAsks || why) wanted = null;
  return why;
}
for (const [key, el] of supplyInputs) {
  el.classList.add("drive");
  el.onchange = () => attempt(async () => { if (await setSupply({ [key]: typed(el, 0) })) el.value = state.site[key]; });
  el.onkeydown = (e) => { if (e.key === "Enter") el.blur(); };
}

/** A slider follows the node, except while the tester is moving it. */
function slider(id, out, unit, change) {
  const el = $(id), s = { el, held: false };
  s.show = (v, max) => {
    if (el.max !== String(max)) el.max = max;
    if (!s.held && v != null) el.value = v;
    text($(out), t("of", { now: Math.round(s.held ? el.value : v ?? 0), most: max, unit }));
  };
  el.classList.add("drive");
  el.oninput = () => { s.held = true; text($(out), t("of", { now: el.value, most: el.max, unit })); };
  el.onchange = async () => { await change(Number(el.value)); s.held = false; };
  return s;
}
const load = slider("in-load", "load-out", "kW", (v) => setSupply({ load_kw: v }));
const pv = slider("in-pv", "pv-out", "kW", (v) => setSupply({ solar_kw: v }));
/** A button that goes to the most, and back to what it was when clicked again. */
function toMost(id, x) {
  let before = 0;
  const now = `${x}_kw`, most = `${x}_max_kw`;
  $(id).onclick = () => {
    const at = supplyNow()[now] >= supplyNow()[most];
    if (!at) before = supplyNow()[now];
    return setSupply({ [now]: at ? before : supplyNow()[most] });
  };
}
toMost("max-load", "load");
toMost("max-pv", "solar");
$("no-load").onclick = () => setSupply({ load_kw: 0 });
$("no-pv").onclick = () => setSupply({ solar_kw: 0 });
const sun = slider("in-sun", "sun-out", "kW", (v) => ask({ do: "sun", kw: v }));
const level = slider("in-level", "level-out", "kWh", (v) => ask({ do: "battery-level", kwh: v }));

// ── Hardware ───────────────────────────────────────────────────────────────────────────────────

let picked = null; // hardware chosen but not yet applied
let hardwareShown = "";
const chosen = () => state.hardware?.list.find((h) => h.name === picked);

function showHardware(h) {
  const pick = $("hardware"), errors = $("hardware-errors");
  pick.disabled = !h || state.view_only;
  if (picked && !chosen()?.device) picked = null; // its file has gone, or now has a mistake
  const now = JSON.stringify([h && [h.name, h.changed, h.folder, h.list], picked]);
  if (now === hardwareShown) return;
  hardwareShown = now;
  const option = (value, label, off) => {
    const o = document.createElement("option");
    [o.value, o.textContent, o.disabled] = [value, label, !!off];
    return o;
  };
  // With its ratings changed, the device is no longer the one in the file. That one can be picked again.
  const own = !h ? t("hardware.own.node") : !h.name ? t("hardware.own.file") : h.changed ? t("hardware.own.changed", { name: h.name }) : null;
  pick.replaceChildren(...(own ? [option("", own)] : []), ...(h?.list ?? []).map((x) => option(x.name, x.error ? t("hardware.mistake", { name: x.name }) : x.name, x.error)));
  pick.value = picked ?? (own ? "" : h.name);
  const about = translated(h?.list.find((x) => x.name === (picked ?? h.name))?.description ?? "");
  text($("hardware-note"), picked ? t("hardware.not-yet", { about }) : about);
  $("hardware-note").title = h?.folder ? t("hardware.folder", { folder: h.folder }) : "";
  const bad = (h?.list ?? []).filter((x) => x.error);
  errors.replaceChildren(...bad.map((x) => {
    const li = document.createElement("li");
    li.textContent = `${x.name}.toml: ${told(x.error)}`;
    return li;
  }));
  errors.hidden = !bad.length;
}
$("hardware").onchange = (e) => {
  const v = e.target.value, h = state.hardware;
  picked = v === "" || (v === h.name && !h.changed) ? null : v;
  $("settings-error").hidden = true;
  showHardware(h);
  showSettings(state);
};

// ── Settings ───────────────────────────────────────────────────────────────────────────────────

/** Used by fluxnode if the settings give no watchdog. */
const WATCHDOG_S = 5;
// Each group is folded into one line that says what it holds. `v` gives a setting as it is typed now.
const GROUPS = {
  "grid/hardware": (v) => t(Number(v("grid_export_kw")) ? "sum.grid" : "sum.grid-no-export", { import: v("grid_import_kw"), export: v("grid_export_kw") }),
  "grid/site": (v) => t("sum.max-import", { a: v("max_import_a") }),
  "site-limits/site": (v) => t(Number(v("grid_export_kw")) ? "sum.lost-export" : "sum.lost", { s: v("signal_timeout_s"), a: v("reduced_import_limit_a"), b: v("reduced_export_limit_a") }),
  "trading/site": (v) => t("sum.fallback", { time: seconds(Number(v("command_timeout_s"))) }),
  "watchdog/hardware": (v) => [Number(v("watchdog_s") || WATCHDOG_S) && t("sum.watchdog", { s: v("watchdog_s") || WATCHDOG_S }), v("trip_device_s") && t("sum.trip", { s: v("trip_device_s") })].filter(Boolean).join(t("sum.join")) || t("none"),
  "battery/hardware": (v) => t("sum.battery", { kwh: v("capacity_kwh"), in: v("battery_charge_kw"), out: v("battery_discharge_kw") }),
  "battery/site": (v) => t("sum.reserve", { kwh: v("reserve_kwh") }),
  "cars/hardware": (v) => t(!Number(v("vehicle_output_kw")) ? "sum.no-cars" : v("vehicle_each_kw") ? "sum.cars-each" : "sum.cars", { kw: v("vehicle_output_kw"), each: v("vehicle_each_kw") }),
  "solar/hardware": (v) => Number(v("solar_kw")) ? `${v("solar_kw")} kW` : t("none"),
};
let settingInputs = null;
const summaries = new Map();
const original = (s) => s.value == null ? s.choices[0] ?? "" : String(s.value);
const typedNow = (key) => [...settingInputs].find(([n]) => n.split(".")[1] === key)[1].input.value.trim();

function buildSettings(list) {
  settingInputs = new Map();
  for (const s of list) {
    const home = document.querySelector(`[data-group="${s.group}"]`), sum = GROUPS[s.group];
    let fields = home.querySelector(".fields") ?? home;
    if (sum && !home.firstChild) {
      const hardware = s.group.endsWith("/hardware");
      const d = document.createElement("details"), line = document.createElement("summary"), b = document.createElement("b");
      fields = document.createElement("div");
      fields.className = "fields";
      line.append(`${t(s.group.startsWith("watchdog") ? "group.watchdog" : hardware ? "group.hardware" : "group.site")} `, b);
      d.append(line, fields);
      home.append(d);
      home.classList.toggle("hw", hardware);
      summaries.set(s.group, { line, b, sum });
    }
    const label = document.createElement("label"), input = document.createElement(s.choices.length ? "select" : "input");
    label.className = "row";
    input.name = s.name;
    input.setAttribute("form", "settings-form");
    label.append(t(`setting.${s.name}`));
    if (s.choices.length) {
      for (const value of s.choices) input.add(new Option(t(`choice.${s.name.split(".")[1]}.${value}`), value));
      label.append(input);
    } else {
      input.inputMode = "decimal";
      input.autocomplete = "off";
      const field = document.createElement("span");
      field.className = "field";
      field.append(input, ` ${s.unit}`);
      label.append(field);
    }
    fields.append(label);
    const f = { input, group: s.group, was: null, now: null };
    settingInputs.set(s.name, f);
    input.oninput = markAll;
  }
}
let watchdogAsked = false;
/** Marks the settings that differ from the ones in use, and offers to apply them. */
function markAll() {
  const touched = new Set();
  let n = 0;
  for (const f of settingInputs.values()) {
    const changed = f.input.value.trim() !== f.now;
    f.input.classList.toggle("changed", changed);
    if (changed) { n++; touched.add(f.group); }
  }
  for (const [group, { line, b, sum }] of summaries) { text(b, sum(typedNow)); line.classList.toggle("touched", touched.has(group)); }
  const can = !!state?.own && !state.view_only, dirty = can && (n > 0 || !!picked);
  $("pending").hidden = !dirty;
  text($("pending-text"), `${picked ? `${t("pending.device", { name: picked })} ` : ""}${t(n === 1 ? "pending.one" : "pending.many", { n })}`);
  for (const b of document.querySelectorAll(".apply")) b.disabled = !dirty || applying;
  // With a remote control loop the watchdog has a box of its own.
  const watchdog = document.querySelector('[data-group="watchdog/hardware"]');
  const asked = !isRemote() && typedNow("control_loop") === "remote";
  const home = !isRemote() ? document.querySelector('[data-group="device/hardware"]') : $("watch-settings");
  if (watchdog.parentElement !== home) {
    isRemote() ? home.prepend(watchdog) : home.append(watchdog);
  }
  if (asked && !watchdogAsked) watchdog.querySelector("details").open = true;
  watchdogAsked = asked;
  settingInputs.get("device.trip_device_s").input.closest("label").hidden = !isRemote() && !asked;
}
function showSettings(s) {
  if (!settingInputs) buildSettings(s.settings);
  for (const x of s.settings) {
    const f = settingInputs.get(x.name);
    f.now = s.own ? original(x) : x.in_use == null ? "" : String(x.in_use);
    const [section, key] = x.name.split(".");
    const was = picked && section === "device" ? String(chosen().device[key] ?? x.choices[0] ?? "") : f.now;
    // Keep what the tester has typed, unless the setting itself has changed.
    if (f.was !== was) { f.was = was; f.input.value = was; }
    if (!x.choices.length) f.input.placeholder = x.name === "device.watchdog_s" ? WATCHDOG_S : x.in_use == null || picked ? t("none") : String(x.in_use);
    f.input.disabled = !s.own || s.view_only;
  }
  markAll();
  $("saves").hidden = !s.own;
  text($("settings-note"), t(s.own ? "settings.own" : "settings.joined"));
}
$("undo").onclick = () => {
  picked = null;
  showHardware(state.hardware);
  showSettings(state);
  for (const f of settingInputs.values()) f.input.value = f.was;
  markAll();
  $("settings-error").hidden = true;
};
let applying = false;
$("settings-form").onsubmit = async (e) => {
  e.preventDefault();
  if (applying || $("pending").hidden) return;
  let why = null;
  try {
    const values = {};
    for (const [name, f] of settingInputs) {
      if (f.input.value.trim() !== f.was) values[name] = f.input.tagName === "SELECT" ? f.input.value : typed(f.input, null);
    }
    applying = true;
    markAll();
    why = await ask({ do: "settings", hardware: picked, values }, true);
    if (!why) picked = null;
  } catch (err) { why = err.message; }
  applying = false;
  showHardware(state.hardware);
  showSettings(state);
  text($("settings-error"), why ?? "");
  $("settings-error").hidden = !why;
};

// ── What happens when contact is lost ──────────────────────────────────────────────────────────

/** What has happened and what comes next, or nothing if all is well. */
function outcome(s) {
  const { live: l, identity: id, sim } = s;
  const hung = sim?.failures.includes("node-hung"), silent = sim?.failures.includes("hardware-silent");
  const cars = id.vehicle_kw > 0;
  if (sim?.loop_remote && (hung || silent)) {
    const { watchdog, trip } = guards(s), steps = [];
    if (trip) steps.push([trip, t("outcome.trip"), sim.stopped === 2]);
    if (watchdog) steps.push([watchdog, t(trip ? "outcome.watchdog-later" : "outcome.watchdog"), sim.since_contact >= watchdog]);
    return {
      title: t(hung ? "outcome.hung" : "outcome.cut"), lead: t(hung ? "outcome.lead-hung-remote" : "outcome.lead-cut-remote"),
      steps, end: t(cars ? "outcome.end-stop-cars" : "outcome.end-stop"),
    };
  }
  if (hung || silent) {
    return {
      title: t(hung ? "outcome.hung" : "outcome.silent"), lead: t(hung ? "outcome.lead-hung" : "outcome.lead-silent"),
      steps: [[guards(s).watchdog, t("outcome.converter"), sim.stopped === 1]],
      end: cars ? t("outcome.end-may") : "",
    };
  }
  if (!s.cut) return null;
  const lost = id.signal_timeout_s;
  return {
    title: t("outcome.cut"), lead: t("outcome.lead-cut"),
    steps: [
      [lost, t(id.export_kw ? "outcome.reduced-export" : "outcome.reduced", { a: id.reduced_import_a, b: id.reduced_export_a }), l.site === "lost" || l.site === "no-grid"],
      [lost + id.hold_s, t(id.export_kw ? "outcome.no-grid-export" : "outcome.no-grid"), l.site === "no-grid"],
      [id.command_timeout_s, t("outcome.fallback"), l.control === "offline"],
    ].sort((a, b) => a[0] - b[0]),
    end: cars ? t("outcome.end-cars") : "",
  };
}
function showOutcome(s) {
  const o = outcome(s), box = $("outcome");
  const home = $(isRemote() ? "watch" : "node");
  if (box.parentElement !== home) home.append(box);
  box.hidden = !o;
  if (!o) return;
  text($("outcome-title"), o.title);
  text($("outcome-lead"), o.lead);
  text($("outcome-end"), o.end);
  while ($("outcome-steps").childElementCount > o.steps.length) $("outcome-steps").lastChild.remove();
  o.steps.forEach(([after, what, done], i) => {
    const li = $("outcome-steps").children[i] ?? $("outcome-steps").appendChild(document.createElement("li"));
    text(li, t("outcome.after", { time: seconds(after), what }));
    li.classList.toggle("done", !!done);
  });
}

/** How long this device runs with nothing from the node, where that is known. */
function guards(s) {
  const get = (name, normal = 0) => Number(s.settings.find((x) => x.name === name)?.value ?? normal) || null;
  return { watchdog: get("device.watchdog_s", WATCHDOG_S), trip: get("device.trip_device_s") };
}
function showWatchdog(s) {
  const { watchdog, trip } = guards(s), first = watchdog ?? trip, gone = s.sim?.since_contact;
  text($("watch-title"), t(watchdog || !trip ? "watch.title" : "watch.trip"));
  const left = first == null || gone == null ? null : Math.max(0, first - gone);
  text($("watch-left"), s.sim?.stopped === 2 ? t("watch.stopped") : left == null ? t("watch.unknown") : t("watch.left", { n: Math.ceil(left) }));
  gsap.to("#watch-bar", { scaleX: left == null ? 0 : left / first, duration: secs(.4), ease: "none", overwrite: true });
  const by = s.settings.find((x) => x.name === "device.watchdog_reset_by")?.value ?? "any";
  text($("watch-note"), t(!watchdog ? "watch.setpoint" : by === "any" ? "watch.any" : "watch.change"));
  text($("trip-note"), watchdog && trip && trip < watchdog ? t("watch.too-slow", { s: watchdog }) : "");
}

// ── Showing the state ──────────────────────────────────────────────────────────────────────────

function banner(s) { text($("banner"), s ?? ""); $("banner").hidden = !s; }
const list = (a) => a.length ? a.map((by) => t(`by.${by}`)).join(t("sum.join")) : t("nothing");
const direction = (v, more, less) => v == null ? t("no-reading") : near(v) ? "0 kW" : t(`flow.${v > 0 ? more : less}`, { kw: about(v) });

/** Shows only what this device has, with the control loop where it runs. */
let layout = "";
function fit(s) {
  const id = s.identity;
  if (!id) return;
  const has = { cars: id.vehicle_kw > 0, solar: id.solar_kw > 0, export: id.export_kw > 0, site: !!s.sim?.loop_remote };
  const now = JSON.stringify([has, s.simulator]);
  if (now === layout) return;
  layout = now;
  document.body.classList.toggle("loop-remote", has.site);
  $(has.site ? "level-site" : "level-ac").append($("node"));
  $("watch").hidden = !has.site;
  for (const el of document.querySelectorAll(".export")) el.hidden = !has.export;
  for (const el of document.querySelectorAll(".sim")) el.hidden = !s.simulator;
  $("cars").hidden = !has.cars;
  $("sun").hidden = !has.solar;
  $("level-dc").classList.toggle("two", has.cars !== has.solar);
  $("level-dc").classList.toggle("one", !has.cars && !has.solar);
  place();
}

let looks = 0;
function show(s) {
  const before = state;
  state = s;
  connected(s.connected && !s.restarting);
  text($("about"), s.identity ? t("about", {
    version: s.identity.software ?? t("about.no-version"), at: s.at, kind: t(s.simulator ? "about.virtual" : "about.real"), checksum: s.identity.checksum ?? t("about.no-checksum"),
  }) : "");
  for (const el of document.querySelectorAll(".drive")) el.disabled = s.view_only || !s.connected;
  if (s.connected) fit(s);
  showHardware(s.hardware);
  showSettings(s);
  $("log-box").hidden = !s.log;
  if (s.log) text($("log"), s.log.join("\n"));

  if (s.restarting) return banner(t("banner.restarting"));
  if (!s.connected) return banner(t("banner.no-answer", { why: told(s.problem) }));
  banner(told(s.problem) ?? (s.view_only ? t("banner.view-only") : null));

  const { live: l, identity: id, command: c, sim } = s;
  const offline = l.control === "offline", cut = linkCut(s), hung = !!sim?.failures.includes("node-hung");
  const blind = hung || !!sim?.failures.includes("hardware-silent"); // the node's own readings stand still
  // fallback: when the node has lost touch with the virtual hardware, show what the hardware reports itself.
  const seen = blind ? { ...l, ...{ grid: sim.grid, battery: sim.battery, solar: sim.solar, vehicles: sim.vehicles, amps: null } } : l;

  // The site's supply
  for (const [key, el] of supplyInputs) if (el !== document.activeElement) el.value = s.site[key];
  const { load_max_kw: loadMax, solar_max_kw: pvMax } = s.site;
  load.show(s.site.load_kw, loadMax);
  pv.show(s.site.solar_kw, pvMax);
  $("max-load").setAttribute("aria-pressed", String(loadMax > 0 && s.site.load_kw >= loadMax));
  $("max-pv").setAttribute("aria-pressed", String(pvMax > 0 && s.site.solar_kw >= pvMax));
  $("no-load").setAttribute("aria-pressed", String(!s.site.load_kw));
  $("no-pv").setAttribute("aria-pressed", String(!s.site.solar_kw));

  // The boundary: this device and everything uncontrolled, together
  const down = l.volts === 0, others = down ? 0 : s.site.uncontrolled_kw;
  const crossing = down ? 0 : seen.grid == null ? null : others + seen.grid;
  const out = (crossing ?? 0) < -.05, limit = out ? s.site.export_kw : s.site.import_kw;
  const past = Math.abs(crossing ?? 0) - limit, over = crossing != null && past > .05;
  text($("boundary"), down ? t("grid-down") : direction(crossing, "import", "export"));
  $("boundary").classList.toggle("over", over);
  text($("boundary-note"), down || crossing == null ? "" : t(`supply.${over ? "over" : "below"}-${out ? "export" : "import"}`, { kw: about(past) }));
  $("boundary-note").classList.toggle("over", over);
  $("boundary-bar").classList.toggle("past", over);
  gsap.to("#boundary-bar", { scaleX: over ? 1 : limit ? Math.min(1, Math.abs(crossing ?? 0) / limit) : 0, duration: secs(.4), overwrite: true });
  text($("supply-warning"), told(s.site.warning) ?? "");
  $("supply-warning").hidden = !s.site.warning;

  // Flux Edge: trading
  const sending = (id, on, other) => { text($(id), t(on ? "sending" : other ? "sending.other" : s.cut ? "sending.cut" : "sending.stopped")); $(id).classList.toggle("on", on || !!other); };
  sending("trade-on", s.flux.on, s.flux.taken_over);
  $("stop-trade").setAttribute("aria-pressed", String(!s.flux.on && !s.cut));
  $("stop-trade").disabled ||= s.cut;
  const left = l.since_command == null || id.command_timeout_s == null ? null : Math.max(0, Math.round(id.command_timeout_s - l.since_command));
  text($("trade-note"), s.flux.on ? t("trade.every", { n: Math.round(s.flux.every_s) })
    : s.flux.taken_over ? t("trade.taken-over")
    : hung ? "" : offline || l.since_command == null ? t("trade.in-fallback") : left == null ? t("trade.fallback-follows") : t("trade.fallback-in", { n: left }));
  for (const [m, b] of modeButtons) b.setAttribute("aria-pressed", String(m === c.mode));
  if (!limitsEdited && !limitInputs.some(([, el]) => el === document.activeElement)) {
    for (const [n, el] of limitInputs) el.value = c.mode === "none" || c[n] == null ? "" : String(c[n]);
  }
  if (before?.command && before.command.sequence !== c.sequence) message("trade");

  // Flux Edge: site limits
  sending("site-limits-on", s.site.on, s.site.other);
  $("stop-site-limits").setAttribute("aria-pressed", String(!s.site.on && !s.cut));
  $("stop-site-limits").disabled ||= s.cut;
  const rest = s.site.uncontrolled_kw;
  text($("may-import"), about(s.site.may_import_kw));
  text($("may-import-amps"), t(s.site.on ? "limits.amps-sent" : "limits.amps", { a: Math.floor(s.site.import_amps) }));
  text($("may-import-why"), t(rest >= 0 ? "limits.less-take" : "limits.plus-give", { kw: s.site.import_kw, rest: about(rest) }));
  text($("may-export"), about(s.site.may_export_kw));
  text($("may-export-amps"), t(s.site.on ? "limits.amps-sent" : "limits.amps", { a: Math.floor(s.site.export_amps) }));
  text($("may-export-why"), t(rest >= 0 ? "limits.plus-take" : "limits.less-give", { kw: s.site.export_kw, rest: about(rest) }));
  text($("site-limits-note"), s.site.other ? t("limits.other") : "");
  if (++looks % 2 && (s.site.on || s.site.other)) message("site-limits");

  // The node
  text($("doing"), hung ? t("node.hung") : t(`mode.${l.mode}`));
  text($("doing-note"), hung ? t("node.was-in", { mode: l.mode })
    : offline ? t("node.fallback")
    : l.control === "starting" ? t("node.until")
    : l.mode === c.mode ? t("node.as-asked") : t("node.asked-for", { mode: c.mode }));
  count($("import-limit"), l.import_limit, (v) => kw(v));
  text($("import-by"), list(l.import_limited_by));
  count($("charge-limit"), l.charge_limit, (v) => kw(v));
  text($("charge-by"), list(l.charge_limited_by));
  count($("discharge-limit"), l.discharge_limit, (v) => kw(v));
  text($("discharge-by"), list(l.discharge_limited_by));
  count($("export-limit"), l.export_limit, (v) => kw(v));
  text($("export-by"), list(l.export_limited_by));
  $("fault-bar").hidden = !l.faults;
  text($("fault-text"), (l.faults ?? []).map((f) => t(`fault.${f}`)).join(t("sum.join")));
  $("pace").hidden = hung;
  text($("heard-site"), t(hung ? "not-known" : `heard.${l.site}`));
  text($("heard-trade"), hung ? t("not-known") : offline ? t("quiet.fallback") : l.since_command == null ? t("quiet.never") : t("quiet.ago", { time: seconds(l.since_command) }));

  // Grid converter
  text($("conv-kw"), l.volts === 0 ? t("grid-down") : direction(seen.grid, "import", "export"));
  text($("conv-note"), blind ? t("conv.blind") : (seen.grid ?? 0) < -.05 ? t("conv.of-export", { kw: about(l.export_limit) }) : t("conv.of-import", { kw: about(l.import_limit) }));
  text($("conv-amps"), seen.amps == null ? t("no-reading") : `${Math.round(seen.amps)} A`);
  text($("conv-own"), blind ? t("no-reading") : kw(l.own, 1));

  if (isRemote()) showWatchdog(s);
  showOutcome(s);

  // Battery
  const stored = blind ? sim.stored : l.stored;
  count($("stored"), stored, (v) => v == null ? "—" : v.toFixed(1));
  text($("percent"), stored == null ? t("no-reading") : t("battery.percent", { n: Math.round(100 * stored / id.capacity), capacity: id.capacity }));
  gsap.to("#level", { scaleY: (stored ?? 0) / id.capacity, duration: before ? secs(.5) : 0, overwrite: true });
  $("reserve-line").style.bottom = `${100 * id.reserve / id.capacity}%`;
  text($("reserve-note"), t("battery.reserve", { kwh: id.reserve }));
  const word = seen.battery == null ? "" : Math.abs(seen.battery) < 1 ? "idle" : seen.battery > 0 ? "discharging" : "charging";
  text($("battery-kw"), about(seen.battery));
  $("battery-kw").className = `big ${word}`;
  text($("battery-word"), word && t(`battery.${word}`));
  level.show(stored, id.capacity);

  // Cars
  text($("cars-kw"), about(seen.vehicles));
  const two = sim?.cars.every((x) => x.kw > 0);
  const each = two && id.each_kw < id.vehicle_kw ? ` ${t("cars.each", { kw: id.each_kw })}` : "";
  text($("cars-note"), blind ? t("cars.blind") : l.demand == null ? t("cars.not-reported") : !l.demand ? t("cars.none-wants")
    : t(l.held_back >= 1 ? "cars.held-back" : "cars.all", { want: kw(l.demand), available: kw(l.available) }) + each);
  if (sim) {
    sim.cars.forEach((car, i) => {
      const b = bays[i], here = car.kw > 0;
      if (here !== b.here) {
        if (here) gsap.fromTo(b.car, { x: -320, autoAlpha: 1 }, { x: 0, autoAlpha: 1, duration: b.here == null ? 0 : secs(.9), ease: "power3.out", overwrite: true });
        else gsap.to(b.car, { x: 320, autoAlpha: b.here == null ? 0 : 1, duration: b.here == null ? 0 : secs(.7), ease: "power2.in", overwrite: true, onComplete: () => gsap.set(b.car, { autoAlpha: 0 }) });
        b.here = here;
      }
      text(b.gets, here ? t("cars.getting", { kw: about(sim.each_vehicle[i]) }) : t("cars.no-car"));
      text(b.says, !here ? "" : t(car.kwh === 0 ? "cars.full" : car.kwh == null ? "cars.says" : "cars.says-to-go", { kw: kw(car.kw), kwh: car.kwh?.toFixed(1) }));
      text(b.go, t(here ? "cars.change" : "cars.arrive"));
      b.leave.disabled ||= !here;
    });
    // Solar
    sun.show(sim.sun, id.solar_kw);
    gsap.to("#sun-art", { opacity: sim.sun > 0 ? 1 : .35, duration: secs(.4), overwrite: true });
    if (!failAsks) failing = new Set(sim.failures);
    for (const b of failButtons) b.setAttribute("aria-pressed", String(failing.has(b.dataset.fail)));
    for (const b of linkButtons) b.setAttribute("aria-pressed", String(cut));
  }
  text($("sun-kw"), about(seen.solar));
  text($("sun-note"), !sim ? "" : !sim.sun ? t("sun.none") : (seen.solar ?? 0) >= sim.sun - .1 ? t("sun.all") : t("sun.of", { kw: about(sim.sun) }));

  // The wires
  const toDc = seen.grid == null ? null : seen.grid > 0 ? Math.max(0, seen.grid - (l.own ?? 0)) : seen.grid;
  for (const [name, v, words] of [["boundary", crossing, direction(crossing, "import", "export")], ["feed", crossing], ["others", -others, direction(others, "import", "export")], ["grid", seen.grid, direction(seen.grid, "import", "export")], ["dc", toDc, about(toDc)],
    ["battery", seen.battery == null ? null : -seen.battery, direction(seen.battery, "out", "in")], ["cars", seen.vehicles, about(seen.vehicles)], ["sun", seen.solar == null ? null : -seen.solar, about(seen.solar)]]) {
    flow(name, v);
    if (words != null) text(wires[name].says, words);
  }
  const edgeCut = cut && !isRemote();
  wire("trade", edgeCut ? "broken" : s.flux.on || s.flux.taken_over ? "" : "stopped");
  wire("site-limits", edgeCut ? "broken" : s.site.on || s.site.other ? "" : "stopped");
  wire("setpoint", blind ? "broken" : "");
  wire("drive", blind && !isRemote() ? "broken" : sim?.stopped ? "stopped" : "");
  if (looks % 2 && !blind) message(isRemote() ? "setpoint" : "drive");
}

setMoving();
place();
document.fonts.ready.then(place);
poll();
