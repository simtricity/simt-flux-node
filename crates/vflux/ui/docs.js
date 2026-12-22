// Fills in the "Now" columns of the pages that list registers from the running node. It only reads. Everything it
// needs to make sense of a value is in the page itself: type, unit, special values and lists.
"use strict";

const note = document.getElementById("live-note");
const rows = [...document.querySelectorAll(".registers tr[id]")].map((row) => {
  const [address, , type] = [...row.cells].map((c) => c.textContent.trim());
  const [, kind, scale, unit] = type.match(/^([ui]\d\d)(?:, (?:([\d.]+) )?(.+))?$/);
  return {
    row, kind, address: Number(address), scale: scale ?? "1", unit: (unit ?? "").replace(" per phase", ""),
    special: new Map((row.dataset.special ?? "").split("|").filter(Boolean).map((s) => [Number(s.slice(0, s.indexOf(":"))), s.slice(s.indexOf(":") + 1)])),
    values: [...row.querySelectorAll("[data-v]")], bits: [...row.querySelectorAll("[data-b]")], shown: null,
  };
});
const faults = [...document.querySelectorAll("[data-fault]")];

const MISSING = { u16: 65535, i16: 32768, u32: 4294967295 };

function say(r, raw) {
  if ("optional" in r.row.dataset && raw === MISSING[r.kind]) return "not available";
  if (r.special.has(raw)) return r.special.get(raw);
  if (r.row.id === "faults" && faults.length) return faults.filter((f) => raw >>> f.dataset.fault & 1).map((f) => f.cells[1].textContent).join(", ") || "none";
  if (r.values.length) return r.values.find((v) => Number(v.dataset.v) === raw)?.textContent.replace(/^\d+ /, "").split(":")[0];
  if (r.bits.length) return r.bits.filter((b) => raw >>> b.dataset.b & 1).map((b) => b.textContent.replace(/^\d+ /, "").split(". ")[0]).join("; ") || "none";
  if (!r.unit) return null;
  const places = (r.scale.split(".")[1] ?? "").length, n = r.kind === "i16" && raw > 32767 ? raw - 65536 : raw;
  return `${(n * Number(r.scale)).toFixed(places)} ${r.unit}`;
}

function show(words) {
  for (const r of rows) {
    const high = words.get(r.address);
    const raw = high == null ? null : r.kind === "u32" ? high * 65536 + words.get(r.address + 1) : high;
    if (raw === r.shown) continue;
    r.shown = raw;
    const cell = r.row.cells[4], meaning = raw == null ? null : say(r, raw), small = document.createElement("small");
    cell.textContent = raw == null ? "" : meaning ?? String(raw);
    if (meaning != null) { small.textContent = `register: ${raw}`; cell.append(small); }
    for (const v of r.values) v.classList.toggle("on", Number(v.dataset.v) === raw);
    for (const b of r.bits) b.classList.toggle("on", raw != null && (raw >> b.dataset.b & 1) === 1);
    if (r.row.id === "faults") for (const f of faults) f.classList.toggle("on", raw != null && (raw >>> f.dataset.fault & 1) === 1);
  }
}

async function poll() {
  if (!document.hidden) {
    let answer = null;
    try { answer = await (await fetch("api/registers")).json(); } catch { /* the page works without it */ }
    const live = !!answer?.blocks;
    document.body.classList.toggle("has-live", live);
    const t = live ? `The Now column shows the node running at ${answer.at}, ${answer.simulator ? "with virtual hardware" : "on real hardware"}. Change something on the test page and watch it here. This page only reads.`
      : "No node is answering, so the live values are not shown. Everything else on this page still applies.";
    if (note.textContent !== t) note.textContent = t;
    note.hidden = false;
    show(new Map((answer?.blocks ?? []).flatMap(([start, words]) => words.map((w, i) => [start + i, w]))));
  }
  setTimeout(poll, 1000);
}
if (note && location.protocol !== "file:") poll();

// A link to a register inside a foldout opens it.
function unfold() {
  const fold = document.getElementById(location.hash.slice(1))?.closest("details");
  if (fold && !fold.open) { fold.open = true; document.getElementById(location.hash.slice(1)).scrollIntoView(); }
}
addEventListener("hashchange", unfold);
unfold();

// Marks the section being read in the list of contents.
const links = new Map([...document.querySelectorAll("#contents a")].map((a) => [a.hash.slice(1), a]));
const sections = [...links.keys()].map((id) => document.getElementById(id));
function mark() {
  const last = innerHeight + scrollY >= document.documentElement.scrollHeight - 4;
  const now = last ? sections.at(-1) : sections.findLast((s) => s.getBoundingClientRect().top < 120) ?? sections[0];
  for (const [id, a] of links) id === now.id ? a.setAttribute("aria-current", "true") : a.removeAttribute("aria-current");
}
addEventListener("scroll", mark, { passive: true });
mark();
