// The page of an exposed workflow that says `page: yes`: a form for what it
// takes, what the run says and asks while it goes on, and what it gives. It
// calls the endpoint as any caller does, and sees what any caller sees.

const here = location.pathname.replace(/\/+$/, "");
const key = { // for as long as the tab is open
  get now() { return sessionStorage.getItem("leash.key " + here) || ""; },
  set now(k) { k ? sessionStorage.setItem("leash.key " + here, k) : sessionStorage.removeItem("leash.key " + here); },
};
let card = null, form = null, shown = null, signsIn = false;
/// Every call says that it is this page's: its cookie counts with that alone.
const headers = (more) => ({ "x-leash-page": "yes", ...(key.now && { authorization: `Bearer ${key.now}` }), ...more });

// ---- the endpoint ---------------------------------------------------------------

class Refused extends Error {
  constructor(status, said) { super(said); this.status = status; }
}
async function ask(path, body, more) {
  const all = headers({ accept: "application/json", ...(body && { "content-type": "application/json" }), ...more });
  let r;
  try {
    r = await fetch(path, { method: body ? "POST" : "GET", headers: all, body: body && JSON.stringify(body), cache: "no-store" });
  } catch (e) {
    throw new Refused(0, "The server does not answer. Try again in a moment.");
  }
  const said = await r.json().catch(() => ({}));
  if (r.status === 401) signsIn = Boolean(said.sign_in);
  if (!r.ok) throw new Refused(r.status, said.error || `The server answered ${r.status}.`);
  return said;
}

// ---- a value, asked for by its form ---------------------------------------------

const title = (name) => { const t = String(name).replace(/_/g, " ").trim(); return t.charAt(0).toUpperCase() + t.slice(1); };
const sentence = (t) => (/^\w+:\/\//.test(t) ? t : t ? t.charAt(0).toUpperCase() + t.slice(1) + (/[.!?:]$/.test(t) ? "" : ".") : "");
let ids = 0;

/// `12.5` in euros is `12.50`. What has too many is left for the server to refuse.
function decimals(much, currency) {
  let n = 0;
  try { n = new Intl.NumberFormat("en", { style: "currency", currency }).resolvedOptions().maximumFractionDigits; } catch (e) { return much; }
  const [whole, part = ""] = much.split(".");
  return part.length < n ? `${whole}.${part.padEnd(n, "0")}` : much;
}

/// A file is read as it is chosen, so that it is there when the form is sent.
const isFile = (s) => Boolean(s && s.properties && s.properties.data && s.properties.data.contentEncoding === "base64");
const MOST = 11 * 1024 * 1024;
const KINDS = { "A picture": "image/*", "A recording": "audio/*", "A video": "video/*" };
function chooser(s, many, needed) {
  const what = (s.description || "").split(",")[0];
  const box = el("input", { type: "file", required: needed, multiple: many, accept: KINDS[what] });
  let read = [], turn = 0;
  box.addEventListener("change", () => {
    const mine = ++turn;
    read = [...box.files].map((f) => ({ name: f.name, data: null, size: f.size }));
    [...box.files].forEach((f, i) => {
      if (f.size > MOST) return;
      const r = new FileReader();
      // `data:...;base64,AAAA`: what comes after the comma.
      r.onload = () => { if (mine === turn) read[i].data = r.result.slice(r.result.indexOf(",") + 1); };
      r.readAsDataURL(f);
    });
  });
  const all = () => read.map((f) => {
    if (f.size > MOST) throw new Wrong(`${f.name} is too large: 11 MB at most.`, box);
    if (f.data === null) throw new Wrong(`${f.name} is still being read. Try again in a moment.`, box);
    return { name: f.name, data: f.data };
  });
  return { box, all };
}

/// What cannot be read is said beside its box.
class Wrong extends Error {
  constructor(said, box) { super(said); this.box = box; }
}
/// A box for a value of this form. `read()` gives it, or `undefined` when it
/// was left empty and may be.
function field(name, s, needed, was, inside) {
  const either = (s.anyOf || []).filter((x) => x.type !== "null");
  if (s.anyOf && either.length < s.anyOf.length) {
    const one = either.length === 1 ? either[0] : { anyOf: either };
    return field(name, { ...one, description: s.description || one.description }, false, was, inside);
  }
  const id = `f${++ids}`, about = `${id}-about`;
  const boxed = (box, hint, read) => {
    const said = [sentence(s.description), hint, needed || inside || s.default !== undefined ? "" : "May be left empty."].filter(Boolean).join(" ");
    box.id = id;
    if (said) box.setAttribute("aria-describedby", about);
    return { node: el("div", { class: "field" }, el("label", { for: id }, title(name)), said && el("p", { class: "quiet", id: about }, said), box), box, read: () => read(box) };
  };
  const group = (inside, hint) => {
    const said = [sentence(s.description), hint].filter(Boolean).join(" ");
    return el("fieldset", { class: "field" }, el("legend", null, title(name)), said && el("p", { class: "quiet" }, said), inside);
  };
  if (isFile(s)) {
    const c = chooser(s, false, needed);
    s = { ...s, description: /, sent whole$/.test(s.description) ? "" : s.description };
    return boxed(c.box, "", () => c.all()[0]);
  }
  if (s.type === "array" && isFile(s.items)) {
    const c = chooser(s.items, true, needed);
    return boxed(c.box, "One or more.", () => { const v = c.all(); return v.length || needed ? v : undefined; });
  }
  if (s.enum) {
    const pick = el("select", { required: needed }, s.default === undefined && el("option", { value: "" }, needed ? "Choose one" : "None"), s.enum.map((v) => el("option", { value: v, selected: v === was }, v)));
    return boxed(pick, "", (b) => b.value || undefined);
  }
  if (s.type === "boolean" && (needed || s.default !== undefined)) {
    const box = el("input", { type: "checkbox", id, checked: was === true || was === "true" || was === "yes" });
    return { node: el("div", { class: "field" }, el("p", null, box, " ", el("label", { for: id }, title(name))), s.description && el("p", { class: "quiet" }, sentence(s.description))), read: () => box.checked };
  }
  if (s.type === "boolean") {
    const now = was === undefined ? "" : was === true || was === "true" || was === "yes" ? "yes" : "no";
    const pick = el("select", null, [["", "Not said"], ["yes", "Yes"], ["no", "No"]].map(([v, t]) => el("option", { value: v, selected: v === now }, t)));
    return boxed(pick, "", (b) => (b.value ? b.value === "yes" : undefined));
  }
  if (s.type === "integer" || s.type === "number") {
    const box = el("input", { type: "number", step: s.type === "integer" ? 1 : "any", required: needed, value: was });
    return boxed(box, "", (b) => {
      if (b.value === "") return undefined;
      const n = Number(b.value);
      // Beyond this, a number read by the browser is no longer the one written.
      if (!Number.isFinite(n) || (s.type === "integer" && !Number.isSafeInteger(n))) throw new Wrong("This number is too long.", b);
      return n;
    });
  }
  if (s.type === "string" && /\ban http\(s\) URL/i.test(s.description)) {
    return boxed(el("input", { type: "url", required: needed, value: was, placeholder: "https://" }), "", (b) => b.value.trim() || undefined);
  }
  // A secret is not shown as it is typed, and never filled in from what was.
  if (s.type === "string" && s.format === "password") {
    const box = el("input", { type: "password", autocomplete: "off", required: needed });
    return boxed(box, "It goes to this run alone, and is shown to nobody.", (b) => b.value || undefined);
  }
  if (s.type === "string") {
    // What a draft leaves empty, or what one empties, is what they mean.
    const box = el("textarea", { required: needed && (was === undefined || was === null), rows: 1 });
    if (was !== undefined && was !== null) box.value = String(was);
    return boxed(box, "", (b) => (b.value === "" && !needed ? undefined : b.value));
  }
  if (s.type === "array" && s.items && !s.prefixItems) {
    const has = Array.isArray(was) ? was : was === undefined ? [] : [was];
    if (s.items.enum) {
      const all = s.items.enum.map((v) => el("input", { type: "checkbox", value: v, checked: has.includes(v) }));
      return { node: group(all.map((b) => el("p", null, el("label", null, b, " ", b.value))), "Any of these."), read: () => all.filter((b) => b.checked).map((b) => b.value) };
    }
    if (s.items.type === "string") {
      const box = el("textarea", { rows: 3 });
      box.value = has.join("\n");
      return boxed(box, needed ? "One a line. None: leave it empty." : "One a line.", (b) => { const v = b.value.split("\n").map((l) => l.trim()).filter(Boolean); return v.length || needed ? v : undefined; });
    }
    const rows = [], list = el("div");
    const add = (v) => {
      const one = field(`${title(name)} ${rows.length + 1}`, s.items, true, v);
      const row = el("div", { class: "item" }, one.node, el("button", { type: "button", onclick: () => { rows.splice(rows.indexOf(one), 1); row.remove(); more.focus(); } }, "Remove"));
      rows.push(one);
      list.append(row);
    };
    const more = el("button", { type: "button", onclick: () => { add(); list.lastElementChild.querySelector("input, select, textarea").focus(); } }, "Add one");
    has.forEach(add);
    return { node: group([list, more], ""), read: () => (rows.length || needed ? rows.map((r) => r.read()) : undefined) };
  }
  if (s.type === "object" && s.properties && s.properties.money && s.properties.currency) {
    const much = el("input", { id, inputmode: "decimal", required: needed, placeholder: "18.50", value: was && was.money });
    const of = el("input", { "aria-label": `${title(name)}: currency`, required: needed, placeholder: "EUR", pattern: "[A-Za-z]{3}", maxlength: 3, class: "currency", value: was && was.currency });
    const said = [s.description === "An amount of money with its currency" ? "" : sentence(s.description), needed || inside ? "" : "May be left empty."].filter(Boolean).join(" ");
    return { node: el("div", { class: "field" }, el("label", { for: id }, title(name)), said && el("p", { class: "quiet" }, said), el("div", { class: "row amount" }, much, of)), box: much, read: () => {
      const [m, c] = [much.value.trim().replace(/[ '\u00a0\u202f]/g, ""), of.value.trim().toUpperCase()];
      if (!m && !c) return undefined;
      if (!/^-?\d+([.,]\d+)?$/.test(m)) throw new Wrong(`${title(name)}: an amount is written like 18.50.`, much);
      if (!c) throw new Wrong(`${title(name)}: which currency?`, of);
      return { money: decimals(m.replace(",", "."), c), currency: c };
    } };
  }
  if (s.type === "object" && s.properties) {
    const all = parts(s, was, needed);
    return { node: group(all.map((f) => f.node), needed || inside ? "" : "May be left empty."), read: () => together(all, needed) };
  }
  if (s.type === "object" && s.additionalProperties && s.additionalProperties.type === "string") {
    const box = el("textarea", { rows: 2, placeholder: "name: value" });
    box.value = Object.entries(was || {}).map(([k, v]) => `${k}: ${v}`).join("\n");
    s = { ...s, description: /^Any keys/.test(s.description) ? "" : s.description };
    return boxed(box, needed ? "One a line, as name: value. None: leave it empty." : "One a line, as name: value.", (b) => {
      const all = b.value.split("\n").filter((l) => l.trim()).map((l) => {
        const i = l.indexOf(":");
        if (i < 1) throw new Wrong(`"${l.trim()}" is written as name: value.`, b);
        return [l.slice(0, i).trim(), l.slice(i + 1).trim()];
      });
      return all.length || needed ? Object.fromEntries(all) : undefined;
    });
  }
  // One of several forms, told apart by `is`.
  if (either.length > 1 && either.every((x) => x.properties && x.properties.is && x.properties.is.enum)) {
    const inside = el("div");
    let all = [];
    const pick = el("select", { required: needed, "aria-label": `${title(name)}: which` }, el("option", { value: "" }, needed ? "Choose one" : "None"), either.map((x) => { const v = x.properties.is.enum[0]; return el("option", { value: v, selected: Boolean(was) && was.is === v }, title(v)); }));
    const put = (v) => {
      const x = either.find((x) => x.properties.is.enum[0] === pick.value);
      all = x ? parts({ ...x, properties: Object.fromEntries(Object.entries(x.properties).filter(([k]) => k !== "is")) }, v, true) : [];
      inside.replaceChildren(...all.map((f) => f.node));
    };
    pick.addEventListener("change", () => put());
    put(was);
    return { node: group([pick, inside], ""), read: () => (pick.value ? { is: pick.value, ...together(all, true) } : undefined) };
  }
  // What this page has no boxes for is written as it is sent.
  const box = el("textarea", { required: needed, rows: 3, class: "mono", placeholder: s.type === "array" ? "[...]" : "{...}" });
  if (was !== undefined) box.value = JSON.stringify(was, null, 2);
  return boxed(box, "Written as JSON.", (b) => {
    if (!b.value.trim()) return undefined;
    try { return JSON.parse(b.value); } catch (e) { throw new Wrong(`This is not JSON: ${e.message}.`, b); }
  });
}
/// The boxes of a record, by the name of each. Those of one that may be left
/// out are asked for once something of it is written.
const parts = (s, was, needed) => Object.entries(s.properties).map(([k, v]) => {
  const must = (s.required || []).includes(k);
  // One that must be said and may be none is said to be none.
  const none = must && (v.anyOf || []).some((x) => x.type === "null");
  const inside = must && !needed;
  return { name: k, must, none, ...field(k, v, must && !none && (needed || v.type === "boolean"), was && was[k] !== undefined ? was[k] : v.default, inside) };
});
function together(all, needed) {
  const got = {};
  for (const f of all) { const v = f.read(); if (v !== undefined) got[f.name] = v; }
  if (needed) for (const f of all) if (f.none && got[f.name] === undefined) got[f.name] = null;
  if (!needed && !Object.values(got).some((v) => v !== false && v !== "" && !(Array.isArray(v) && !v.length))) return undefined;
  const missing = all.find((f) => f.must && got[f.name] === undefined);
  if (missing) throw new Wrong(`${title(missing.name)} is missing.`, missing.box);
  return got;
}
/// Reads the boxes, and says beside the box what is wrong with what is there.
function taken(read, bad) {
  try { bad.hidden = true; return { value: read() }; } catch (e) {
    if (!(e instanceof Wrong)) throw e;
    bad.textContent = e.message;
    bad.hidden = false;
    if (e.box) e.box.focus();
    return null;
  }
}

// ---- begin ------------------------------------------------------------------------

async function begin() {
  try {
    card = await ask(here);
  } catch (e) {
    if (e.status === 401) return sign();
    return fill($("main"), el("h1", null, "This page cannot be used now"), el("p", null, e.message), el("button", { onclick: begin }, "Try again"));
  }
  form = null;
  you();
  show();
}
/// Who is signed in, and the way out, above what the page shows.
function you() {
  const bad = el("span", { class: "wrong", role: "alert" });
  const out = async () => {
    try { await ask(`${here}/sign-out`, {}); } catch (e) { bad.textContent = e.message; return; }
    // What was said here is not for who comes next.
    Object.keys(sessionStorage).filter((k) => k.startsWith(`leash.chat ${here} `)).forEach((k) => sessionStorage.removeItem(k));
    history.replaceState(null, "", location.pathname);
    signsIn = true;
    sign(true);
  };
  $("you").hidden = !card.you;
  fill($("you"), card.you && ["Signed in as ", el("strong", null, card.you), " ", el("button", { type: "button", onclick: out }, "Sign out"), " ", bad]);
}
/// Asks who they are, and leaves nothing on the page of who was here.
function sign(left) {
  if (signsIn) {
    if (shown) shown.end();
    [shown, card, form] = [null, null, null];
    $("you").hidden = true;
    fill($("you"));
    const to = encodeURIComponent(location.search + location.hash);
    document.title = "Sign in";
    return fill($("main"), el("h1", null, left === true ? "You are signed out" : "Sign in to go on"),
      el("p", null, left === true ? "You may still be signed in to the account you came with." : "This page is for people it knows. You come back here once you have signed in."),
      el("p", { class: "row" }, el("a", { class: "button main", href: `${here}/sign-in?to=${to}${left === true ? "&anew=yes" : ""}` }, "Sign in")));
  }
  const box = el("input", { type: "password", id: "key", autocomplete: "off", required: true, size: 40 });
  const wrong = key.now && el("p", { class: "wrong", role: "alert" }, "That key was not taken.");
  fill($("main"), el("h1", null, "This page asks for a key"),
    el("p", null, "Whoever runs it gives you one. It is kept until you close this tab."),
    el("form", { onsubmit: (ev) => { ev.preventDefault(); key.now = box.value.trim(); begin(); } }, el("p", null, el("label", { for: "key" }, "Key")), el("p", { class: "row" }, box, el("button", { class: "main" }, "Go on"))), wrong);
  box.focus();
}
function show() {
  if (!card) return;
  if (shown) shown.end();
  shown = null;
  const id = /^#([\w.-]+)$/.exec(location.hash), talk = /^#~([0-9a-f]{32})$/.exec(location.hash);
  if (id && id[1] !== "main") shown = one(id[1]);
  else if (card.chat) shown = conversation(talk && talks.read(talk[1]) ? talk[1] : fresh());
  else filling();
  scrollTo(0, 0);
}
const name = () => card.title || title(card.name);
const fresh = () => [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");
const head = () => [el("h1", null, name()), card.describe && card.describe !== card.title && el("p", null, sentence(card.describe))];

/// The form, as it was left: a run that failed is begun again with little.
function filling() {
  document.title = name();
  if (!form) form = boxes();
  fill($("main"), head(), form);
}
/// `?depth=2` in the address fills a box; nothing is begun by it.
function addressed() {
  const said = {}, given = new URLSearchParams(location.search);
  for (const k of Object.keys(card.input.properties)) {
    const all = given.getAll(k);
    if (all.length) said[k] = card.input.properties[k].type === "array" ? all : all[0];
  }
  return said;
}
/// Begins a run. Sent again after an answer that never came, it is the same.
function beginner() {
  let sent = "", once = "";
  return async (inputs) => {
    const now = JSON.stringify(inputs);
    if (now !== sent || !once) { sent = now; once = fresh(); }
    const run = await ask(here, { inputs }, { "idempotency-key": once });
    once = "";
    return run;
  };
}
function boxes() {
  const all = parts(card.input, addressed(), true);
  const bad = el("p", { class: "wrong", role: "alert", hidden: true });
  const go = el("button", { class: "main" }, "Start");
  const start = beginner();
  return el("form", { onsubmit: async (ev) => {
    ev.preventDefault();
    const got = taken(() => together(all, true), bad);
    if (!got) return;
    go.disabled = true;
    try {
      location.hash = (await start(got.value)).id;
    } catch (e) {
      if (e.status === 401) return sign();
      bad.textContent = e.message;
      bad.hidden = false;
    } finally {
      go.disabled = false;
    }
  } }, all.map((f) => f.node), bad, el("div", { class: "row" }, go));
}

// ---- a conversation (`page: chat`) ----------------------------------------------------

/// What was said on this page, for as long as the tab is open.
const talks = {
  at: (id) => `leash.chat ${here} ${id}`,
  read(id) { try { return JSON.parse(sessionStorage.getItem(this.at(id))); } catch (e) { return null; } },
  keep(id, talk) { try { sessionStorage.setItem(this.at(id), JSON.stringify(talk)); } catch (e) { /* no room: it is on the page */ } },
};
const spoken = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : JSON.stringify(v));

/// Each message begins a run, which is given the conversation's name, or what
/// was said before, or both; what the run says and asks stands under it.
function conversation(id) {
  const c = card.chat, kept = talks.read(id) || { turns: [] };
  const log = el("ol", { class: "talk", "aria-label": "The conversation" });
  const ours = [c.message, c.thread, c.talk && c.talk.name];
  const input = { ...card.input, properties: Object.fromEntries(Object.entries(card.input.properties).filter(([k]) => !ours.includes(k))) };
  const said = addressed(), all = parts(input, said, true), start = beginner();
  let live = null, atEnd = true;

  const bad = el("p", { class: "wrong", role: "alert", hidden: true }), go = el("button", { class: "main" }, "Send");
  const about = card.input.properties[c.message].description;
  const box = el("textarea", { id: "message", rows: 1, required: true, "aria-describedby": about && "message-about", placeholder: c.placeholder, onkeydown: (ev) => {
    if (ev.key !== "Enter" || ev.shiftKey || ev.isComposing) return;
    ev.preventDefault();
    form.requestSubmit();
  } });
  // What the address says is asked once, not of every conversation.
  if (said[c.message] && !conversation.begun) box.value = said[c.message];
  conversation.begun = true;
  const needs = (f) => f.must && !f.none, asked = all.filter(needs), rest = all.filter((f) => !needs(f));
  const form = el("form", { class: "say", onsubmit: (ev) => { ev.preventDefault(); send(); } },
    all.length > 0 && el("div", { class: "with" }, asked.map((f) => f.node), rest.length > 0 && el("details", null, el("summary", null, "More"), rest.map((f) => f.node))),
    el("label", { for: "message" }, title(c.message)), about && el("p", { class: "quiet", id: "message-about" }, sentence(about)),
    el("div", { class: "row" }, box, go), bad);
  const anew = el("a", { class: "button", href: "#", hidden: !kept.turns.length }, "New conversation");
  // What the page says first, and messages to begin with, until one was sent.
  const ideas = c.try && el("div", { class: "row ideas", role: "group", "aria-label": "To begin with", hidden: kept.turns.length > 0 },
    c.try.map((t) => el("button", { type: "button", onclick: () => { box.value = t; send(); } }, t)));
  if (c.hello) log.append(el("li", { class: "hello" }, el("div", { class: "theirs" }, el("span", { class: "text" }, c.hello))));

  /// What was answered before, as the workflow takes it.
  const before = () => kept.turns.filter((t) => t.state === "done").flatMap((t) => (c.talk.by_role
    ? [{ role: "user", text: t.said }, { role: "assistant", text: spoken(t.result) }]
    : [{ user: t.said, assistant: spoken(t.result) }]));
  async function send() {
    const text = box.value.trim();
    if (live) return tell("It is still answering.");
    if (!text) return box.focus();
    const got = taken(() => together(all, true), bad);
    if (!got) return;
    go.disabled = true;
    try {
      const run = await start({ ...got.value, [c.message]: text, ...(c.thread && { [c.thread]: id }), ...(c.talk && { [c.talk.name]: before() }) });
      const turn = { said: text, run: run.id };
      kept.turns.push(turn);
      talks.keep(id, kept);
      history.replaceState(null, "", `#~${id}`);
      box.value = "";
      anew.hidden = false;
      if (ideas) ideas.hidden = true;
      // A file goes with the message it was chosen for.
      all.forEach((f, i) => {
        if (!f.node.querySelector("input[type=file]")) return;
        [all[i]] = parts({ ...input, properties: { [f.name]: input.properties[f.name] } }, {}, true);
        f.node.replaceWith(all[i].node);
      });
      atEnd = true;
      put(turn);
    } catch (e) {
      if (e.status === 401) return sign();
      bad.textContent = e.message;
      bad.hidden = false;
    }
    go.disabled = Boolean(live);
  }
  function put(turn) {
    const place = el("div", { class: "theirs" });
    log.append(el("li", null, el("p", { class: "mine" }, el("span", { class: "unseen" }, "You: "), turn.said), place));
    if (!turn.state) {
      live = one(turn.run, place, (run) => {
        const mine = live;
        Object.assign(turn, { state: run.state, result: run.result, why: run.why || run.error, files: run.files });
        talks.keep(id, kept);
        live = null;
        go.disabled = false;
        // The boxes for a question went with it.
        if (document.activeElement === document.body) box.focus({ preventScroll: true });
        if (run.state === "failed" && !box.value) box.value = turn.said;
        mine.end();
      });
      return;
    }
    (turn.files || []).forEach((f) => files.set(f.href, f));
    fill(place, ended(turn));
  }

  const scrolled = () => { atEnd = innerHeight + scrollY >= document.documentElement.scrollHeight - 48; };
  const grows = new ResizeObserver(() => { if (atEnd && kept.turns.length) scrollTo(0, document.documentElement.scrollHeight); });
  addEventListener("scroll", scrolled, { passive: true });
  grows.observe(log);
  document.title = name();
  fill($("main"), head(), el("p", { class: "row" }, anew), log, ideas, form);
  kept.turns.forEach(put);
  go.disabled = Boolean(live);
  box.focus({ preventScroll: true });
  return { end() { if (live) live.end(); grows.disconnect(); removeEventListener("scroll", scrolled); } };
}
/// What a turn that is over left.
const ended = (run) => [
  run.state === "done" && run.result !== null && run.result !== undefined && el("div", { class: "result" }, drawn(run.result)),
  run.state === "failed" && el("p", { class: "wrong" }, sentence(run.why || "") || "It did not say why."),
  run.state === "cancelled" && el("p", { class: "quiet" }, "Stopped."),
];

// ---- one run ------------------------------------------------------------------------

/// A file the run gives: a button that saves it, and a picture shown. It is
/// asked for with the key, which a plain link would not carry.
const files = new Map();
const isPicture = (name) => /\.(png|jpe?g|gif|webp)$/i.test(name);
async function fetched(f) {
  const r = await fetch(f.href, { headers: headers(), cache: "no-store" });
  if (!r.ok) throw new Error("The file is not there any more.");
  return r.blob();
}
function file(f) {
  // As it was called, without what the engine adds to tell files apart.
  const called = f.name.replace(/-[0-9a-f]{16}(\.\w+)?$/, "$1");
  const bad = el("span", { class: "wrong", role: "alert" }), picture = isPicture(f.name) && el("img", { alt: called, class: "given" });
  const save = async () => {
    try {
      const at = URL.createObjectURL(await fetched(f));
      const a = el("a", { href: at, download: called });
      document.body.append(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(at), 60000);
    } catch (e) { bad.textContent = e.message; }
  };
  if (picture) fetched(f).then((b) => { const r = new FileReader(); r.onload = () => { picture.src = r.result; }; r.readAsDataURL(b); }).catch(() => picture.remove());
  return el("span", { class: "file" }, picture, el("button", { type: "button", onclick: save }, `Save ${called}`), " ", bad);
}

/// A value as a person reads it, whatever it holds.
function drawn(v) {
  if (v === null || v === undefined) return el("span", { class: "quiet" }, "nothing");
  if (typeof v === "string" && files.has(v)) return file(files.get(v));
  if (typeof v === "string") return /^https?:\/\/\S+$/.test(v) ? el("a", { href: v, target: "_blank", rel: "noopener noreferrer" }, v) : el("span", { class: "text" }, v);
  if (typeof v === "boolean") return v ? "yes" : "no";
  if (typeof v !== "object") return String(v);
  if (Array.isArray(v)) return v.length ? el("ul", null, v.map((x) => el("li", null, drawn(x)))) : el("span", { class: "quiet" }, "none");
  const all = Object.entries(v);
  if (all.length === 2 && typeof v.money === "string" && v.currency) return `${v.money} ${v.currency}`;
  return el("dl", null, all.flatMap(([k, x]) => [el("dt", null, title(k)), el("dd", null, drawn(x))]));
}
const again = (text) => el("p", { class: "row" }, el("a", { class: "button", href: "#" }, text));

/// A link of this server's, at the name it is open under here: the browser is
/// known there by that name alone.
const there = (url) => { const at = new URL(url, location.href); return at.origin === location.origin ? at.href : new URL(at.pathname, location.origin).href; };

/// A run by itself on the page, or in its `place` in a conversation, which is
/// told when it is over (`ends`).
function one(id, place, ends) {
  const path = `${here}/runs/${encodeURIComponent(id)}`;
  const how = el("p", { class: "state", role: "status" }), said = el("ul", { class: "said", "aria-live": "polite" });
  const says = el("div"), writing = el("div", { class: "writing" }), questions = el("div"), signs = el("div"), ending = el("div"), stop = stopping();
  const wrong = el("p", { class: "wrong", role: "alert", hidden: true });
  const cards = new Map();
  let was = {}, over = false, timer, turns = 0;
  const heard = new AbortController(), written = new Map();
  fill(place || $("main"), !place && head(), how, wrong, says, said, writing, signs, questions, ending, stop);
  const changed = (what, v) => { const now = JSON.stringify(v); if (was[what] === now) return false; was[what] = now; return true; };

  function draw(run) {
    (run.files || []).forEach((f) => files.set(f.href, f));
    const live = run.state === "running" || run.state === "waiting";
    const links = (run.connects || []).filter((c) => c.url);
    const words = { running: "Working", waiting: run.asks.length ? "It asks you something" : links.length ? "It needs you to sign in" : "Waiting for somebody else", done: "Done", failed: "It could not be done", cancelled: "Stopped" };
    if (!place) document.title = `${words[run.state]}: ${name()}`;
    how.className = `state ${run.state}`;
    if (changed("state", [run.state, run.asks.length, links.length, run.cancelling])) how.textContent = run.cancelling ? "Stopping" : words[run.state];
    run.said.slice(said.childElementCount).forEach((t) => said.append(el("li", null, typeof t === "string" ? t : drawn(t))));
    // Where it stood is of no use beside what it gave.
    const stands = run.state === "done" ? undefined : run.shown;
    if (changed("shown", stands)) fill(says, stands !== undefined && el("div", { class: "result" }, drawn(run.shown)));
    if (changed("links", links)) fill(signs, links.map((c) => el("div", { class: "ask" }, el("h2", { tabindex: "-1" }, `Sign in to ${c.to}`), c.why && el("p", null, c.why),
      el("div", { class: "row" }, el("a", { class: "button main", href: there(c.url), target: "_blank", rel: "noopener noreferrer" }, "Sign in"), el("span", { class: "quiet" }, "This goes on by itself once you have.")))));
    const open = new Set(run.asks.map((q) => `${q.ask} ${q.n}`));
    for (const [k, c] of cards) if (!open.has(k)) { c.remove(); cards.delete(k); }
    for (const q of run.asks) {
      const k = `${q.ask} ${q.n}`;
      if (cards.has(k)) continue;
      const c = question(q);
      cards.set(k, c);
      questions.append(c);
      if (cards.size === 1) c.querySelector("h2").focus({ preventScroll: false });
    }
    stop.hidden = !live || Boolean(run.cancelling);
    // What was written on the way gives its place to the result.
    if (!live) { heard.abort(); writing.replaceChildren(); }
    if (!live && place && changed("end", run.state)) {
      how.hidden = true;
      fill(ending, ended({ ...run, why: run.why || run.error }));
      ends(run);
    } else if (!live && changed("end", run.state)) {
      const text = typeof run.result === "string" ? run.result : JSON.stringify(run.result, null, 2);
      fill(ending, run.state === "done" && run.result !== null && run.result !== undefined && [
        el("div", { class: "result", tabindex: "-1" }, drawn(run.result)),
        navigator.clipboard && el("p", null, el("button", { type: "button", onclick: async () => { try { await navigator.clipboard.writeText(text); tell("Copied."); } catch (e) { tell("The browser did not let it be copied."); } } }, "Copy it"))],
      run.state === "failed" && el("p", { class: "wrong" }, sentence(run.why || run.error) || "It did not say why."),
      run.state === "cancelled" && run.cancelled && run.cancelled.reason && el("p", null, run.cancelled.reason),
      again(run.state === "failed" ? "Change it, and start again" : "Start another"));
    }
    return live;
  }
  /// What the workflow lets its caller read while it is written: a place for
  /// each step, emptied where its words begin anew or are taken back.
  function hear(ev) {
    if (!ev.path) return;
    let at = written.get(ev.path);
    if (!at) {
      if (ev.type !== "token" && ev.type !== "partial") return;
      at = { text: "", box: el("div", { class: "result" }) };
      written.set(ev.path, at);
      writing.append(at.box);
    }
    if (ev.type === "token") {
      at.text = (ev.begins ? "" : at.text) + ev.text;
      fill(at.box, drawn(at.text));
    } else if (ev.type === "taken_back") {
      at.text = "";
      fill(at.box);
    } else if (ev.type === "partial" || (ev.state === "done" && ev.result !== undefined)) {
      fill(at.box, drawn(ev.type === "partial" ? ev.value : ev.result));
    }
  }
  /// Read for as long as the run goes on, and taken up again where the line
  /// broke. What the page needs to know it asks for besides (`look`).
  async function follow() {
    let last = 0, held = "";
    for (let tries = 0; !over && !heard.signal.aborted && tries < 20; tries++) {
      try {
        const all = headers({ accept: "text/event-stream", ...(last && { "last-event-id": String(last) }) });
        const r = await fetch(`${path}/events`, { headers: all, signal: heard.signal, cache: "no-store" });
        if (!r.ok) return;
        const from = r.body.pipeThrough(new TextDecoderStream()).getReader();
        held = "";
        for (;;) {
          const { done, value } = await from.read();
          if (done) break;
          tries = 0;
          held += value;
          const all = held.split("\n\n");
          held = all.pop();
          for (const one of all) {
            const id = /^id: (\d+)$/m.exec(one), data = /^data: (.*)$/m.exec(one);
            if (id) last = Number(id[1]);
            if (!data) continue;
            const ev = JSON.parse(data[1]);
            hear(ev);
            if (["done", "failed", "cancelled", "ask"].includes(ev.type)) look();
            if (["done", "failed", "cancelled"].includes(ev.type)) return;
          }
        }
      } catch (e) { if (heard.signal.aborted) return; }
      await new Promise((ok) => setTimeout(ok, 1000));
    }
  }
  function gone() {
    if (!place) return fill(ending, again("Start one"));
    wrong.hidden = true;
    const run = { state: "failed", why: "This answer is not kept any more" };
    fill(ending, ended(run));
    ends(run);
  }
  /// Asked less often as it goes on, and not while nobody looks.
  async function look() {
    clearTimeout(timer);
    const mine = ++turns;
    if (over || document.hidden) return;
    let live = true;
    try {
      live = draw(await ask(path));
      wrong.hidden = true;
    } catch (e) {
      if (over) return;
      if (e.status === 401) return sign();
      wrong.textContent = e.status === 404 ? "There is no such run here." : e.message;
      wrong.hidden = false;
      if (e.status === 404) { how.textContent = ""; stop.hidden = true; return gone(); }
    }
    if (over || !live || mine !== turns) return;
    timer = setTimeout(look, turns < 30 ? 1000 : turns < 120 ? 2000 : 5000);
  }

  const hasParts = (parts, at) => parts.some((n) => n.startsWith(at));
  const plain = (v) => v !== null && typeof v === "object" && !Array.isArray(v);
  /// What was taken out of a draft is said to be none: what is not said stays.
  function emptied(got, was, parts, at = "") {
    if (!plain(was) || !plain(got) || !hasParts(parts, at)) return got;
    for (const k of Object.keys(was)) {
      if (got[k] === undefined) { if (was[k] !== null) got[k] = null; } else emptied(got[k], was[k], parts, `${at}${k}.`);
    }
    return got;
  }

  function question(q) {
    const c = q.context || {}, bad = el("p", { class: "wrong", role: "alert", hidden: !c.not_taken }, c.not_taken || ""), all = [];
    const send = async (answer, value) => {
      all.forEach((b) => { b.disabled = true; });
      try {
        await ask(`${path}/answers`, { ask: q.ask, n: q.n, answer, value });
        look();
      } catch (e) {
        if (e.status === 401) return sign();
        bad.textContent = e.message;
        bad.hidden = false;
        all.forEach((b) => { b.disabled = false; });
      }
    };
    const button = (text, does, main) => { const b = el("button", { type: does ? "button" : "submit", class: main && "main", onclick: does }, text); all.push(b); return b; };
    const inside = [], row = [];
    let read = null;
    if (q.choices.includes("provide")) {
      const s = q.schema || { type: "string" };
      if (s.enum) {
        row.push(...s.enum.map((v) => button(v, () => send("provide", v), v === c.draft)));
      } else {
        // What it starts as is in the boxes; one that is emptied is sent empty,
        // since what is not said of a draft stays as it was.
        const { default: _, ...of } = s, was = c.draft === null ? undefined : c.draft;
        const f = field("Your answer", of, true, was);
        read = !c.in_parts ? f.read : () => emptied(f.read(), was, c.in_parts);
        inside.push(f.node);
        row.push(button("Send", null, true));
      }
    }
    const others = q.choices.filter((x) => x !== "provide");
    if (c.declines && !others.includes("reject")) others.push("reject");
    const why = others.includes("reject") && !c.declines ? el("input", { "aria-label": "If no, why", placeholder: "if no, why" }) : null;
    if (why) inside.push(el("p", null, why));
    // Who leads a talk: what they say goes with whom they pick.
    const say = c.says ? el("textarea", { "aria-label": "What you say to them", placeholder: "what you say to them (it may stay empty)" }) : null;
    if (say) inside.push(el("p", null, say));
    row.push(...others.map((x) => button(x === "reject" ? (c.optional ? "Rather not say" : c.declines ? "Decline, and stop here" : "No") : x === "approve" ? "Yes" : title(x), () => send(x, (x === "reject" ? why && why.value.trim() : say && say.value.trim()) || undefined), x === "approve")));
    return el("form", { class: "ask", onsubmit: (ev) => {
      ev.preventDefault();
      const got = read && taken(read, bad);
      if (got) send("provide", got.value);
    } }, el("h2", { tabindex: "-1" }, q.message),
    c.show !== null && c.show !== undefined && !(read && JSON.stringify(c.show) === JSON.stringify(c.draft)) && el("div", { class: "result" }, drawn(c.show)),
    q.n > 0 && el("p", { class: "quiet" }, "It is asked again."),
    (c.must || []).map((m) => el("p", { class: "quiet" }, m)),
    inside, bad, el("div", { class: "row" }, row));
  }
  function stopping() {
    const bad = el("span", { class: "wrong", role: "alert" });
    const first = el("button", { type: "button", onclick: () => { first.hidden = true; sure.hidden = false; sure.querySelector("button").focus(); } }, "Stop it");
    const sure = el("div", { class: "row", hidden: true }, el("button", { type: "button", class: "main", onclick: async () => {
      try { await ask(`${path}/cancel`, {}); look(); } catch (e) { bad.textContent = e.message; }
    } }, "Yes, stop it"), el("button", { type: "button", onclick: () => { sure.hidden = true; first.hidden = false; first.focus(); } }, "Let it go on"));
    return el("div", { class: "stopping" }, first, sure, bad);
  }
  document.addEventListener("visibilitychange", look);
  how.textContent = "Beginning";
  look();
  if (card.streams) follow();
  return { end() { over = true; heard.abort(); clearTimeout(timer); document.removeEventListener("visibilitychange", look); } };
}

addEventListener("hashchange", show);
begin();
