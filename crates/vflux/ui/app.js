// The vflux test page. It shows what the node reports and sends what the tester asks for; it decides
// nothing itself. GSAP moves things; every number shown comes from the node.
"use strict";

const $ = (id) => document.getElementById(id);
const text = (el, t) => { if (el.textContent !== t) el.textContent = t; };
const MODES = ["full-charge", "full-discharge", "match-load", "match-solar", "hold"];
const kw = (v, places = 0) => v == null ? "no reading" : `${Math.abs(v).toFixed(places)} kW`;
/** kW with a decimal only where it says something. */
const about = (v) => v == null ? "no reading" : `${Number(Math.abs(v).toFixed(Math.abs(v) < 10 ? 1 : 0))} kW`;
const near = (v) => v != null && Math.abs(v) < .05;
const seconds = (s) => s == null ? "" : s >= 120 ? `${Math.round(s / 60)} min` : `${Math.round(s)} s`;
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
    if (!r.ok) throw new Error(answer.error);
    if (!quietly) showError(null);
    show(answer);
    return null;
  } catch (e) {
    const why = e instanceof TypeError ? "vflux is not running" : e.message;
    if (!quietly) showError(why);
    return why;
  }
}

async function poll() {
  try {
    const r = await fetch("api/state");
    show(await r.json());
  } catch {
    banner("vflux is not running. Start it again, and this page will carry on.");
    connected(false);
  }
  setTimeout(poll, 500);
}

/** Reads a number the tester typed. Empty gives `empty`. */
function typed(input, empty) {
  const t = input.value.trim();
  if (t === "") return empty;
  const v = Number(t);
  if (!Number.isFinite(v) || v < 0) {
    input.focus();
    throw new Error(`"${t}" is not a number of zero or more`);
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
  text($("motion"), moving ? "Movement on" : "Movement off");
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
for (const [name, power, label] of [["boundary", 1, "boundary"], ["feed", 1, null], ["others", 1, "uncontrolled"], ["grid", 1, "this device"], ["dc", 1, "to DC"], ["battery", 1, "battery"], ["cars", 1, "cars"], ["sun", 1, "solar"],
  ["trade", 0, "mode and limits"], ["site-limits", 0, "limits, every second"], ["setpoint", 0, "power setpoint, every second"], ["drive", 0, null]]) {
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
  if (w.says && !w.power) text(w.says, state === "broken" ? "nothing gets through" : state === "stopped" ? "stopped" : w.label);
}

// ── Building the parts that repeat ─────────────────────────────────────────────────────────────

const modeButtons = MODES.map((m) => {
  const b = document.createElement("button");
  b.type = "button";
  b.textContent = m;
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
  text(find(".which"), `Car ${connector.toUpperCase()}`);
  bay.kw.value = [150, 60][i];
  bay.kw.setAttribute("aria-label", `Car ${connector.toUpperCase()} wants, kW`);
  bay.kwh.setAttribute("aria-label", `Car ${connector.toUpperCase()} up to, kWh`);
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
    text($(out), `${Math.round(s.held ? el.value : v ?? 0)} of ${max} ${unit}`);
  };
  el.classList.add("drive");
  el.oninput = () => { s.held = true; text($(out), `${el.value} of ${el.max} ${unit}`); };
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
  const own = !h ? "set by the running node" : !h.name ? "from your settings file" : h.changed ? `${h.name}, changed` : null;
  pick.replaceChildren(...(own ? [option("", own)] : []), ...(h?.list ?? []).map((x) => option(x.name, x.error ? `${x.name} (has a mistake)` : x.name, x.error)));
  pick.value = picked ?? (own ? "" : h.name);
  const about = h?.list.find((x) => x.name === (picked ?? h.name))?.description ?? "";
  text($("hardware-note"), picked ? `${about}. Not in use until you apply it.` : about);
  $("hardware-note").title = h?.folder ? `Hardware files are in ${h.folder}` : "";
  const bad = (h?.list ?? []).filter((x) => x.error);
  errors.replaceChildren(...bad.map((x) => {
    const li = document.createElement("li");
    li.textContent = `${x.name}.toml: ${x.error}`;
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
  "grid/hardware": (v) => `${v("grid_import_kw")} kW import, ${Number(v("grid_export_kw")) ? `${v("grid_export_kw")} kW export` : "no export"}`,
  "grid/site": (v) => `import up to ${v("max_import_a")} A`,
  "site-limits/site": (v) => `lost after ${v("signal_timeout_s")} s, then ${v("reduced_import_limit_a")} A import${Number(v("grid_export_kw")) ? `, ${v("reduced_export_limit_a")} A export` : ""}`,
  "trading/site": (v) => `fallback after ${seconds(Number(v("command_timeout_s")))}`,
  "watchdog/hardware": (v) => [Number(v("watchdog_s") || WATCHDOG_S) && `${v("watchdog_s") || WATCHDOG_S} s`, v("trip_device_s") && `trip device ${v("trip_device_s")} s`].filter(Boolean).join(", ") || "none",
  "battery/hardware": (v) => `${v("capacity_kwh")} kWh, ${v("battery_charge_kw")} in, ${v("battery_discharge_kw")} kW out`,
  "battery/site": (v) => `reserve ${v("reserve_kwh")} kWh`,
  "cars/hardware": (v) => Number(v("vehicle_output_kw")) ? `${v("vehicle_output_kw")} kW${v("vehicle_each_kw") ? `, ${v("vehicle_each_kw")} kW each for two` : ""}` : "no chargers",
  "solar/hardware": (v) => Number(v("solar_kw")) ? `${v("solar_kw")} kW` : "none",
};
let settingInputs = null;
const summaries = new Map();
const original = (s) => s.value == null ? s.choices[0]?.[0] ?? "" : String(s.value);
const typedNow = (key) => [...settingInputs].find(([n]) => n.split(".")[1] === key)[1].input.value.trim();

function buildSettings(list) {
  settingInputs = new Map();
  for (const s of list) {
    const home = document.querySelector(`[data-group="${s.group}"]`), sum = GROUPS[s.group];
    let fields = home.querySelector(".fields") ?? home;
    if (sum && !home.firstChild) {
      const hardware = s.group.endsWith("/hardware");
      const d = document.createElement("details"), t = document.createElement("summary"), b = document.createElement("b");
      fields = document.createElement("div");
      fields.className = "fields";
      t.append(s.group.startsWith("watchdog") ? "Watchdog: " : hardware ? "Hardware: " : "This site: ", b);
      d.append(t, fields);
      home.append(d);
      home.classList.toggle("hw", hardware);
      summaries.set(s.group, { t, b, sum });
    }
    const label = document.createElement("label"), input = document.createElement(s.choices.length ? "select" : "input");
    label.className = "row";
    input.name = s.name;
    input.setAttribute("form", "settings-form");
    label.append(s.label);
    if (s.choices.length) {
      for (const [value, words] of s.choices) input.add(new Option(words, value));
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
  for (const [group, { t, b, sum }] of summaries) { text(b, sum(typedNow)); t.classList.toggle("touched", touched.has(group)); }
  const can = !!state?.own && !state.view_only, dirty = can && (n > 0 || !!picked);
  $("pending").hidden = !dirty;
  text($("pending-text"), `${picked ? `Change to ${picked}. ` : ""}${n} setting${n === 1 ? "" : "s"} changed, not in use yet.`);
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
    const was = picked && section === "device" ? String(chosen().device[key] ?? x.choices[0]?.[0] ?? "") : f.now;
    // Keep what the tester has typed, unless the setting itself has changed.
    if (f.was !== was) { f.was = was; f.input.value = was; }
    if (!x.choices.length) f.input.placeholder = x.name === "device.watchdog_s" ? WATCHDOG_S : x.in_use == null || picked ? "none" : String(x.in_use);
    f.input.disabled = !s.own || s.view_only;
  }
  markAll();
  $("saves").hidden = !s.own;
  text($("settings-note"), s.own
    ? "Picking a device fills in every hardware setting below. Settings take effect when applied: the node restarts, and the cars, sun and battery level are put back. No file of yours is changed."
    : "This node was already running, so its settings can only be read here.");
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
    if (trip) steps.push([trip, "the trip device acts", sim.stopped === 2]);
    if (watchdog) steps.push([watchdog, trip ? "the watchdog would have stopped it" : "the watchdog stops the device", sim.since_contact >= watchdog]);
    return {
      title: hung ? "Flux Node hung." : "Link between site and device cut.",
      lead: hung ? "The node must also stop reading. If any part of it went on polling, the watchdog would never notice." : "Nothing reaches the device, though the node is still running.",
      steps, end: `The battery then does nothing until contact returns${cars ? ", and cars stop charging" : ""}.`,
    };
  }
  if (hung || silent) {
    return {
      title: hung ? "Flux Node hung." : "Hardware silent.",
      lead: hung ? "The hardware hears nothing from the node." : "The node and the hardware cannot hear each other.",
      steps: [[guards(s).watchdog, "the hardware stops its grid converter by itself", sim.stopped === 1]],
      end: cars ? "Cars may go on charging from the battery." : "",
    };
  }
  if (!s.cut) return null;
  const lost = id.signal_timeout_s;
  return {
    title: "Link between site and device cut.", lead: "The node carries on without it.",
    steps: [
      [lost, `it holds the reduced limit, ${id.reduced_import_a} A import${id.export_kw ? ` and ${id.reduced_export_a} A export` : ""}`, l.site === "lost" || l.site === "no-grid"],
      [lost + id.hold_s, `it takes no grid power${id.export_kw ? ", and exports none" : ""}`, l.site === "no-grid"],
      [id.command_timeout_s, "it changes to its fallback, match-solar", l.control === "offline"],
    ].sort((a, b) => a[0] - b[0]),
    end: cars ? "Cars go on charging, from the battery alone once there is no grid power." : "",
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
    text(li, `After ${seconds(after)}, ${what}.`);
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
  text($("watch-title"), watchdog || !trip ? "Watchdog" : "Trip device");
  const left = first == null || gone == null ? null : Math.max(0, first - gone);
  text($("watch-left"), s.sim?.stopped === 2 ? "Device stopped" : left == null ? "Times not known here" : `${Math.ceil(left)} s left`);
  gsap.to("#watch-bar", { scaleX: left == null ? 0 : left / first, duration: secs(.4), ease: "none", overwrite: true });
  const by = s.settings.find((x) => x.name === "device.watchdog_reset_by")?.value ?? "any";
  text($("watch-note"), !watchdog ? "Every setpoint starts it again. If it runs out, the device stops."
    : `${by === "any" ? "Any Modbus read" : "Only a new value"} starts it again. If it runs out, the device goes to standby: no charge, no discharge.`);
  text($("trip-note"), watchdog && trip && trip < watchdog ? `${watchdog} s is too slow for the site limits, so this device has a separate trip device as well.` : "");
}

// ── Showing the state ──────────────────────────────────────────────────────────────────────────

function banner(t) { text($("banner"), t ?? ""); $("banner").hidden = !t; }
const list = (a) => a.length ? a.join(", ") : "nothing";
const direction = (v, more, less) => v == null ? "no reading" : near(v) ? "0 kW" : `${about(v)} ${v > 0 ? more : less}`;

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
  text($("about"), s.identity ? `Flux Node ${s.identity.software ?? "(version not reported)"} at ${s.at} · ${s.simulator ? "virtual" : "real"} hardware · settings ${s.identity.checksum ?? "not reported"}` : "");
  for (const el of document.querySelectorAll(".drive")) el.disabled = s.view_only || !s.connected;
  if (s.connected) fit(s);
  showHardware(s.hardware);
  showSettings(s);
  $("log-box").hidden = !s.log;
  if (s.log) text($("log"), s.log.join("\n"));

  if (s.restarting) return banner("Restarting the node with the new settings…");
  if (!s.connected) return banner(`The node is not answering: ${s.problem}`);
  banner(s.problem ?? (s.view_only ? "View only: this page sends nothing to the node." : null));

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
  text($("boundary"), down ? "Grid down" : direction(crossing, "import", "export"));
  $("boundary").classList.toggle("over", over);
  text($("boundary-note"), down || crossing == null ? "" : over ? `${about(past)} over the ${out ? "export" : "import"} limit` : `${about(past)} below the ${out ? "export" : "import"} limit`);
  $("boundary-note").classList.toggle("over", over);
  $("boundary-bar").classList.toggle("past", over);
  gsap.to("#boundary-bar", { scaleX: over ? 1 : limit ? Math.min(1, Math.abs(crossing ?? 0) / limit) : 0, duration: secs(.4), overwrite: true });
  text($("supply-warning"), s.site.warning ?? "");
  $("supply-warning").hidden = !s.site.warning;

  // Flux Edge: trading
  const sending = (id, on, other) => { text($(id), on ? "Sending" : other ? "Sent by another client" : s.cut ? "Cut off" : "Stopped"); $(id).classList.toggle("on", on || !!other); };
  sending("trade-on", s.flux.on, s.flux.taken_over);
  $("stop-trade").setAttribute("aria-pressed", String(!s.flux.on && !s.cut));
  $("stop-trade").disabled ||= s.cut;
  const left = l.since_command == null || id.command_timeout_s == null ? null : Math.max(0, Math.round(id.command_timeout_s - l.since_command));
  text($("trade-note"), s.flux.on ? `Repeated every ${Math.round(s.flux.every_s)} s.`
    : s.flux.taken_over ? "Another client sent a command, so this page has stopped sending."
    : hung ? "" : offline || l.since_command == null ? "The node is using its fallback." : left == null ? "Its fallback follows." : `The node uses its fallback in ${left} s.`);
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
  text($("may-import-amps"), `${Math.floor(s.site.import_amps)} A per phase${s.site.on ? ", sent every second" : ""}`);
  text($("may-import-why"), `${s.site.import_kw} kW less 2 %, ${rest >= 0 ? "less" : "plus"} the ${about(rest)} that uncontrolled flows ${rest >= 0 ? "take" : "give"}`);
  text($("may-export"), about(s.site.may_export_kw));
  text($("may-export-amps"), `${Math.floor(s.site.export_amps)} A per phase${s.site.on ? ", sent every second" : ""}`);
  text($("may-export-why"), `${s.site.export_kw} kW less 2 %, ${rest >= 0 ? "plus" : "less"} the ${about(rest)} that uncontrolled flows ${rest >= 0 ? "take" : "give"}`);
  text($("site-limits-note"), s.site.other ? "Another client is sending these limits, so the sum above is not in use." : "");
  if (++looks % 2 && (s.site.on || s.site.other)) message("site-limits");

  // The node
  text($("doing"), hung ? "Hung" : l.mode);
  text($("doing-note"), hung ? `It was in ${l.mode}. Everything it reports stands still.`
    : offline ? "Flux Edge is quiet, so this is the fallback"
    : l.control === "starting" ? "until Flux Edge sends a command"
    : l.mode === c.mode ? "as Flux Edge asked" : `Flux Edge asked for ${c.mode}`);
  count($("import-limit"), l.import_limit, (v) => kw(v));
  text($("import-by"), list(l.import_limited_by));
  count($("charge-limit"), l.charge_limit, (v) => kw(v));
  text($("charge-by"), list(l.charge_limited_by));
  count($("discharge-limit"), l.discharge_limit, (v) => kw(v));
  text($("discharge-by"), list(l.discharge_limited_by));
  count($("export-limit"), l.export_limit, (v) => kw(v));
  text($("export-by"), list(l.export_limited_by));
  $("fault-bar").hidden = !l.faults;
  text($("fault-text"), (l.faults ?? "").replaceAll("_", " "));
  $("pace").hidden = hung;
  text($("heard-site"), hung ? "not known" : { never: "never heard, no grid power", healthy: "healthy", lost: "lost, reduced limit", "no-grid": "lost, no grid power", recovering: "back, being checked" }[l.site]);
  text($("heard-trade"), hung ? "not known" : offline ? "lost, fallback" : l.since_command == null ? "never heard" : `${seconds(l.since_command)} ago`);

  // Grid converter
  text($("conv-kw"), l.volts === 0 ? "Grid down" : direction(seen.grid, "import", "export"));
  text($("conv-note"), blind ? "as the hardware reports it. The node cannot see this" : (seen.grid ?? 0) < -.05 ? `of ${about(l.export_limit)} export allowed now` : `of ${about(l.import_limit)} import allowed now`);
  text($("conv-amps"), seen.amps == null ? "no reading" : `${Math.round(seen.amps)} A`);
  text($("conv-own"), blind ? "no reading" : kw(l.own, 1));

  if (isRemote()) showWatchdog(s);
  showOutcome(s);

  // Battery
  const stored = blind ? sim.stored : l.stored;
  count($("stored"), stored, (v) => v == null ? "—" : v.toFixed(1));
  text($("percent"), stored == null ? "no reading" : `${Math.round(100 * stored / id.capacity)} % of ${id.capacity} kWh`);
  gsap.to("#level", { scaleY: (stored ?? 0) / id.capacity, duration: before ? secs(.5) : 0, overwrite: true });
  $("reserve-line").style.bottom = `${100 * id.reserve / id.capacity}%`;
  text($("reserve-note"), `reserve ${id.reserve} kWh`);
  const word = seen.battery == null ? "" : Math.abs(seen.battery) < 1 ? "idle" : seen.battery > 0 ? "discharging" : "charging";
  text($("battery-kw"), about(seen.battery));
  $("battery-kw").className = `big ${word}`;
  text($("battery-word"), word);
  level.show(stored, id.capacity);

  // Cars
  text($("cars-kw"), about(seen.vehicles));
  const two = sim?.cars.every((x) => x.kw > 0);
  text($("cars-note"), blind ? "as the hardware reports it" : l.demand == null ? "This device does not report what they want." : !l.demand ? "None of them wants power."
    : (l.held_back >= 1 ? `They want ${kw(l.demand)}. Only ${kw(l.available)} is available, so they charge more slowly.` : `They want ${kw(l.demand)}, and get it. ${kw(l.available)} is available.`)
      + (two && id.each_kw < id.vehicle_kw ? ` With two cars, each can have up to ${id.each_kw} kW.` : ""));
  if (sim) {
    sim.cars.forEach((car, i) => {
      const b = bays[i], here = car.kw > 0;
      if (here !== b.here) {
        if (here) gsap.fromTo(b.car, { x: -320, autoAlpha: 1 }, { x: 0, autoAlpha: 1, duration: b.here == null ? 0 : secs(.9), ease: "power3.out", overwrite: true });
        else gsap.to(b.car, { x: 320, autoAlpha: b.here == null ? 0 : 1, duration: b.here == null ? 0 : secs(.7), ease: "power2.in", overwrite: true, onComplete: () => gsap.set(b.car, { autoAlpha: 0 }) });
        b.here = here;
      }
      text(b.gets, here ? `getting ${about(sim.each_vehicle[i])}` : "no car");
      text(b.says, !here ? "" : car.kwh === 0 ? `Full. It wanted ${kw(car.kw)}.` : `Wants ${kw(car.kw)}${car.kwh == null ? "." : `. ${car.kwh.toFixed(1)} kWh to go.`}`);
      text(b.go, here ? "Change" : "Arrive");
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
  text($("sun-note"), !sim ? "" : !sim.sun ? "no sun" : (seen.solar ?? 0) >= sim.sun - .1 ? "all of it used" : `of ${about(sim.sun)} available`);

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
