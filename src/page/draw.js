// What the two pages of `leash serve` share: the runs (`view.js`) and the form
// of an exposed workflow (`form.js`). It is put before each of them.
// What a run holds was written by models and strangers: it is only ever set as
// text, never as markup, and the pages' policy lets no other script run.
"use strict";

const $ = (id) => document.getElementById(id);

function el(tag, given, ...inside) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(given || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (k === "class") e.className = v;
    else e.setAttribute(k, v === true ? "" : v);
  }
  e.append(...inside.flat().filter((x) => x !== null && x !== undefined && x !== false));
  return e;
}
/// Puts this in place of what is there.
const fill = (e, ...inside) => e.replaceChildren(...inside.flat().filter((x) => x !== null && x !== undefined && x !== false && x !== ""));
/// A value as a person reads it: a list of plain things is a line for each.
function words(v) {
  if (typeof v === "string") return v;
  if (Array.isArray(v) && v.length && v.every((x) => x === null || typeof x !== "object")) return v.join("\n");
  return JSON.stringify(v, null, 2);
}
const many = (n, one) => `${n.toLocaleString("en")} ${one}${n === 1 ? "" : "s"}`;
/// A record as names beside their values.
const facts = (o) => el("dl", null, Object.entries(o || {}).flatMap(([k, v]) => [el("dt", null, k), el("dd", null, words(v))]));
let quiet;
function tell(text) {
  $("told").textContent = text;
  clearTimeout(quiet);
  quiet = setTimeout(() => { $("told").textContent = ""; }, 6000);
}
