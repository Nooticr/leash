// The page of `leash serve --view yes`. It has no way in of its own: it calls
// the owner's routes, with the token the person gives, as the role they pick.

const root = location.pathname.replace(/\/view$/, "");
const kept = { // the token for as long as the tab is open, the rest for next time
  get token() { return sessionStorage.getItem("leash.token") || ""; },
  set token(t) { t ? sessionStorage.setItem("leash.token", t) : sessionStorage.removeItem("leash.token"); },
  get: (k) => localStorage.getItem("leash." + k) || "",
  set: (k, v) => localStorage.setItem("leash." + k, v),
};
const at = { member: "", tenant: "", roles: [], workflows: [], role: "", shown: null };

// ---- what is drawn ------------------------------------------------------------

const state = (s) => el("span", { class: "state " + s }, s);

// What a run is, and of what: account("ana").
const named = (r) => (r.workflow || "") + (r.of === undefined ? "" : `(${JSON.stringify(r.of).slice(0, 60)})`);
function long(ms) {
  if (ms === null || ms === undefined || ms < 0) return "";
  if (ms < 1000) return `${ms} ms`;
  const s = ms / 1000;
  if (s < 60) return `${s.toFixed(1)} s`;
  if (s < 3600) return `${Math.floor(s / 60)} min ${Math.round(s % 60)} s`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`;
  return many(Math.floor(s / 86400), "day");
}
function when(ms) {
  if (!ms) return "";
  const d = new Date(ms), ago = Date.now() - ms;
  const said = ago < 60e3 ? "just now" : ago < 86400e3 ? long(Math.floor(ago / 60e3) * 60e3).replace(/ 0 s$| 0 min$/, "") + " ago"
    : d.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
  return el("time", { datetime: d.toISOString(), title: d.toLocaleString() }, said);
}
function money(cost) {
  const all = Object.entries((cost && cost.money) || {});
  return all.map(([cur, n]) => `${n.replace(/(\.\d\d\d*?)0+$/, "$1")} ${cur}`).join(" + ");
}
/// What a person wrote, as a value of this type: 42 and ["a", "b"] are what
/// they look like, a list of texts may be one a line, and an address or a day
/// is a text, which nobody should have to put in quotes. Throws, with words
/// for the person, when it cannot be one.
function read(type, text) {
  if (/^Text\b/.test(type)) return text;
  try { return JSON.parse(text); } catch (e) {
    const like = { Int: "42", Number: "4.2", Bool: "true or false", List: "[1, 2]", Map: '{"a": 1}' }[(/^\w+/.exec(type) || [])[0]];
    if (/^\s*[[{]/.test(text)) throw new Error(`This is not whole: ${e.message}.`);
    if (/^List<Text>/.test(type)) return text.split("\n").map((l) => l.trim()).filter(Boolean);
    if (like) throw new Error(`This takes a value of the type ${type}, like ${like}.`);
    return text.trim();
  }
}

// ---- the server ---------------------------------------------------------------

class Refused extends Error {
  constructor(status, said) { super(said); this.status = status; }
}
const base = () => root + (at.member ? `/members/${encodeURIComponent(at.member)}` : "")
  + (at.tenant ? `/tenants/${encodeURIComponent(at.tenant)}` : "");

async function ask(path, body, more) {
  const headers = { accept: "application/json" };
  if (kept.token) headers.authorization = `Bearer ${kept.token}`;
  if (body) headers["content-type"] = "application/json";
  let r;
  try {
    r = await fetch(path, { method: body ? "POST" : "GET", headers, body: body && JSON.stringify(body), cache: "no-store", ...more });
  } catch (e) {
    if (e.name === "AbortError") throw e;
    throw new Refused(0, "The server does not answer. This page tries again by itself.");
  }
  if (more && more.whole) return r;
  const said = await r.json().catch(() => ({}));
  if (!r.ok) throw new Refused(r.status, said.error || `The server answered ${r.status}.`);
  return said;
}
const as = () => `as=${encodeURIComponent(at.role)}`;

// ---- who is looking -------------------------------------------------------------

function pick(select, all, chosen, name) {
  select.replaceChildren(...all.map((v) => el("option", { value: v, selected: v === chosen }, name ? name(v) : v)));
  select.value = chosen;
}
async function begin() {
  // A tenant's own token says whose it is, and opens nothing else.
  const its = /^lt1\.([^.]+)\./.exec(kept.token);
  at.member = "";
  at.tenant = its ? its[1] : "";
  try {
    if (document.body.dataset.server === "workspace") {
      // A tenant's token does not open the list of members: the link says which.
      const named = new URLSearchParams(location.search).get("member");
      const names = its ? [named].filter(Boolean) : (await ask(`${root}/members`)).members.map((m) => m.name);
      if (!names.length) throw new Refused(400, "This server has several members, and a tenant's token does not list them. Ask whoever gave you the token for the member's name, and add it to the address of this page: /view?member=NAME");
      at.member = names.includes(kept.get("member")) ? kept.get("member") : names[0];
      pick($("member"), names, at.member);
      $("member-of").hidden = names.length < 2;
    }
    if (!its) {
      const ids = (await ask(`${base()}/tenants`)).tenants.map((t) => t.id);
      if (!ids.includes("default")) ids.unshift("default");
      const was = kept.get("tenant");
      const now = ids.includes(was) ? was : "default";
      pick($("tenant"), ids, now);
      $("tenant-of").hidden = ids.length < 2;
      at.tenant = now === "default" ? "" : now;
    }
    const program = await ask(`${base()}/workflows`);
    at.roles = program.roles;
    at.workflows = program.workflows;
    at.role = at.roles.includes(kept.get("role")) ? kept.get("role") : at.roles[0] || "";
    pick($("role"), at.roles, at.role);
    $("name").value = kept.get("name");
    $("who").hidden = false;
    show();
  } catch (e) {
    if (e.status === 401 || e.status === 403) return sign(e.message);
    $("main").replaceChildren(el("h1", null, "Nothing to show yet"), el("p", null, e.message),
      el("button", { onclick: begin }, "Try again"));
  }
}
function sign(why) {
  leave();
  $("who").hidden = true;
  const token = el("input", { type: "password", id: "token", autocomplete: "off", required: true, size: 48 });
  const go = (ev) => { ev.preventDefault(); kept.token = token.value.trim(); begin(); };
  $("main").replaceChildren(el("h1", null, "This server asks for its token"),
    el("p", null, "It is the server's ", el("code", null, "LEASH_TOKEN"), ", or a tenant's own token. Whoever holds it acts for the owner, so give it on your own machine only. It is kept until you close this tab."),
    el("form", { onsubmit: go }, el("p", null, el("label", { for: "token" }, "Token")), el("p", { class: "row" }, token, el("button", { class: "main" }, "Look at the runs"))),
    kept.token && el("p", { class: "wrong", role: "alert" }, `The server did not take that token: ${why}.`));
  token.focus();
}

// ---- the runs -------------------------------------------------------------------

function leave() {
  if (at.shown) at.shown.end();
  at.shown = null;
}
function show() {
  leave();
  if (!at.role && $("who").hidden) return;
  const id = /^#\/runs\/([^/?]+)$/.exec(location.hash);
  at.shown = id ? one(decodeURIComponent(id[1])) : all();
  $("main").focus({ preventScroll: true });
  scrollTo(0, 0);
}
/// Does this again and again while the page is looked at.
function every(ms, what) {
  let timer, over = false, turns = 0;
  const turn = async () => {
    clearTimeout(timer);
    if (over) return;
    const mine = ++turns;
    const began = performance.now();
    if (!document.hidden) await what();
    // Asked for again meanwhile: the later one goes on, and only that one.
    if (over || mine !== turns) return;
    // A server with much to read is not kept busy by a page left open.
    timer = setTimeout(turn, Math.max(ms, 10 * (performance.now() - began)));
  };
  const back = () => { if (!document.hidden) turn(); };
  document.addEventListener("visibilitychange", back);
  turn();
  return { now: turn, end() { over = true; clearTimeout(timer); document.removeEventListener("visibilitychange", back); } };
}
function trouble(e, where) {
  if (e.status === 401) return sign(e.message);
  where.textContent = e.message;
  where.hidden = false;
}

function all() {
  const states = ["all", "waiting", "running", "paused", "failed", "done", "cancelled"];
  let wanted = "all", last = 50, before = "", had = [];
  const wrong = el("p", { class: "wrong", role: "alert", hidden: true });
  const rows = el("tbody");
  const none = el("p", { class: "quiet", hidden: true });
  const more = el("button", { hidden: true, onclick: () => { last *= 4; beat.now(); } }, "Show earlier runs");
  const tabs = states.map((s) => el("button", { "aria-pressed": String(s === wanted), onclick: () => {
    wanted = s;
    last = 50;
    tabs.forEach((t, i) => t.setAttribute("aria-pressed", String(states[i] === s)));
    // Those already here at once, and what the server has as it comes.
    rows.replaceChildren(...had.filter((r) => s === "all" || r.state === s).map(row));
    before = "";
    none.hidden = true;
    beat.now();
  } }, s[0].toUpperCase() + s.slice(1)));
  fill($("main"), el("h1", null, "Runs"), starting(), el("div", { class: "row", role: "group", "aria-label": "Which runs" }, tabs), wrong,
    el("table", null, el("thead", null, el("tr", null, el("th", null, "State"), el("th", null, "Run"), el("th", null, "Began"), el("th", { class: "n" }, "Took"), el("th", { class: "n" }, "Cost"))), rows),
    none, more);
  const row = (r) => el("tr", null,
    el("td", null, state(r.state)),
    el("td", null, el("a", { href: `#/runs/${encodeURIComponent(r.id)}` }, named(r) || "a run"), " ", el("span", { class: "mono" }, r.id),
      r.waiting_on > 0 && el("div", { class: "asks" }, many(r.waiting_on, "question") + " open")),
    el("td", null, when(r.started_at)),
    el("td", { class: "n", "data-is": "took" }, r.ended_at ? long(r.ended_at - r.started_at) : ""),
    el("td", { class: "n", "data-is": "cost" }, money(r.cost)));
  const beat = every(3000, async () => {
    const mine = wanted;
    try {
      const { runs } = await ask(`${base()}/runs?${as()}&last=${last}${mine === "all" ? "" : `&state=${mine}`}`);
      if (mine !== wanted) return;
      wrong.hidden = true;
      const now = JSON.stringify(runs) + Math.floor(Date.now() / 60e3);
      if (now === before) return;
      before = now;
      runs.sort((a, b) => (b.started_at || 0) - (a.started_at || 0));
      had = runs;
      rows.replaceChildren(...runs.map(row));
      none.hidden = runs.length > 0;
      none.textContent = mine === "all" ? `No run that ${at.role} may watch.` : `No run is ${mine}.`;
      more.hidden = runs.length < last;
      const asks = runs.filter((r) => r.waiting_on > 0).length;
      document.title = (asks ? `(${asks}) ` : "") + "Runs";
    } catch (e) { trouble(e, wrong); }
  });
  return beat;
}

/// A run is begun here too, by a role that may: the workflow, and a box for
/// each of its inputs.
function starting() {
  const mine = at.workflows.filter((w) => !w.access || !w.access.run.length || w.access.run.includes(at.role));
  if (!mine.length) return null;
  const which = el("select", { id: "workflow" }, mine.map((w) => el("option", { value: w.name }, w.name)));
  const inputs = el("div"), bad = el("p", { class: "wrong", role: "alert", hidden: true });
  const go = el("button", { class: "main" }, "Start it");
  const boxes = () => {
    const w = mine.find((x) => x.name === which.value);
    inputs.replaceChildren(...w.inputs.map((i) => el("p", null, el("label", null, i.name, " ",
      el("span", { class: "quiet" }, [/^List<Text>/.test(i.type) ? "one a line" : /^Text\b/.test(i.type) ? "" : i.type, i.required ? "" : "may be left empty"].filter(Boolean).join(", ")),
      /^Secret\b/.test(i.type) ? el("input", { type: "password", autocomplete: "off", name: i.name, required: i.required })
        : el("textarea", { name: i.name, required: i.required, rows: 1 })))));
    return w;
  };
  which.addEventListener("change", boxes);
  boxes();
  const form = el("form", { class: "ask start", hidden: true, onsubmit: async (ev) => {
    ev.preventDefault();
    const w = mine.find((x) => x.name === which.value), given = {};
    go.disabled = true;
    try {
      for (const i of w.inputs) {
        const text = form.elements.namedItem(i.name).value;
        if (text !== "" || i.required) given[i.name] = read(i.type, text);
      }
      const { id } = await ask(`${base()}/runs`, { workflow: w.name, as: at.role, inputs: given });
      location.hash = `#/runs/${encodeURIComponent(id)}`;
    } catch (e) {
      bad.textContent = e.message;
      bad.hidden = false;
    }
    go.disabled = false;
  } }, el("p", null, el("label", { for: "workflow" }, "Workflow "), which), inputs, bad,
    el("div", { class: "row" }, go, el("button", { type: "button", onclick: () => { form.hidden = true; open.hidden = false; open.focus(); } }, "Not now")));
  const open = el("button", { onclick: () => { form.hidden = false; open.hidden = true; which.focus(); } }, "Start a run");
  return el("div", { class: "starting" }, open, form);
}

// ---- one run --------------------------------------------------------------------

function one(id) {
  const path = `${base()}/runs/${encodeURIComponent(id)}`;
  const wrong = el("p", { class: "wrong", role: "alert", hidden: true });
  const head = el("div"), questions = el("div"), ending = el("div"), told = el("div"), given = el("div");
  const steps = el("ul", { class: "steps" });
  const book = el("details", null, el("summary", null, "Every line of its journal"));
  $("main").replaceChildren(el("p", null, el("a", { href: "#/" }, "All runs")), wrong, head, questions, ending, told, given,
    el("h2", null, "Steps"), steps, el("h2", null, "Journal"), book);
  const events = [], cards = new Map(), rows = new Map();
  let run = null, over = false, feed = null, soon = null, drawn = {};

  const changed = (what, value) => {
    const now = JSON.stringify(value);
    if (drawn[what] === now) return false;
    drawn[what] = now;
    return true;
  };
  function draw() {
    const live = ["running", "waiting", "starting", "paused"].includes(run.state);
    const start = events.find((e) => e.kind === "run.started");
    document.title = `${run.workflow || "Run"}: ${run.state}`;
    if (changed("head", [run.state, run.cost, run.ended_at, run.cancelling, run.wakes_at, run.waits_for, run.waits_lock, run.paused, run.newest, run.at_work, run.told, run.goes_on, run.shown, start && start.data.by])) {
      const tokens = run.cost ? run.cost.input_tokens + run.cost.output_tokens : 0;
      fill(head, el("h1", null, named(run) || id), el("div", { class: "facts" },
        state(run.state), el("span", { class: "mono" }, id),
        el("span", null, `began ${new Date(run.started_at).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "medium" })}${start && start.data.by ? ` by ${start.data.by}` : ""}`),
        run.ended_at && el("span", null, "took ", long(run.ended_at - run.started_at)),
        money(run.cost) && el("span", null, money(run.cost)), tokens > 0 && el("span", null, many(tokens, "token")),
        run.goes_on && el("span", null, "goes on as ", el("a", { href: `#/runs/${encodeURIComponent(run.goes_on)}` }, run.goes_on)),
        run.newest === false && el("span", null, "on an earlier version of the program"),
        (run.waits_for || []).map((w) => el("span", null, `waits to hear ${w.signal}`)),
        (run.waits_lock || []).map((w) => el("span", null, `waits for the lock ${w.lock || words(w.locks)}`)),
        run.paused && el("span", null, `paused by ${run.paused.by}${run.paused.reason ? `: ${run.paused.reason}` : ""}${run.paused.of === "run" ? "" : run.paused.of === "workflow" ? " (every run of this workflow)" : " (every run of the program)"}`),
        run.wakes_at && !run.paused && el("span", null, `goes on by ${new Date(run.wakes_at).toLocaleString()} at the latest`)),
      live && (run.cancelling ? el("p", { class: "quiet" }, "It has been told to stop.") : el("div", { class: "row" }, pausing(), (run.at_work || []).length > 0 && speaking(), stopping())),
      run.shown !== null && run.shown !== undefined && el("div", { class: "told" }, el("h2", null, live ? "What it shows" : "What it last showed"), el("pre", null, words(run.shown))),
      (run.told || []).length > 0 && el("div", { class: "told" }, el("h2", null, "What it was told"), el("ul", null, run.told.map((w) => el("li", null,
        `${w.who || w.by}: ${w.text} `, el("span", { class: "quiet" }, w.read.length ? `read by ${words(w.read.map((r) => r.step))}` : live ? "not read yet" : "never read"))))));
    }
    for (const q of run.pending || []) {
      const key = `${q.id}#${q.n}`;
      if (!cards.has(key)) { cards.set(key, card(q)); questions.append(cards.get(key).section); }
      cards.get(key).again();
    }
    for (const [key, c] of cards) {
      if (!(run.pending || []).some((q) => `${q.id}#${q.n}` === key)) { c.section.remove(); cards.delete(key); }
    }
    if (changed("ending", [run.state, run.output, run.reason, run.cancelled])) {
      fill(ending, (run.state === "done" ? [el("h2", null, "Result"), el("div", { class: "result" }, words(run.output) ?? "nothing")]
        : run.state === "failed" ? [el("h2", null, "Why it failed"), el("div", { class: "result" }, words(run.reason) ?? "")]
        : run.state === "cancelled" ? [el("h2", null, "Why it was stopped"), el("div", { class: "result" }, run.cancelled ? `${run.cancelled.by}: ${run.cancelled.reason || "no reason given"}` : "")] : []));
    }
    const said = events.filter((e) => e.kind === "said").map((e) => e.data.text);
    if (changed("told", said)) told.replaceChildren(...(said.length ? [el("h2", null, "What it said"), ...said.map((t) => el("p", null, t))] : []));
    if (start && Object.keys(start.data.inputs || {}).length && changed("given", start.data.inputs)) given.replaceChildren(el("h2", null, "What it was given"), facts(start.data.inputs));
    const from = run.started_at, to = run.ended_at || Date.now();
    for (const s of [...(run.steps || []), ...calls()]) {
      if (!s.path || s.addr === "1") continue;
      if (!rows.has(s.addr)) { rows.set(s.addr, row(s.addr)); steps.append(rows.get(s.addr).li); }
      rows.get(s.addr).set(s, from, to);
    }
    // In the order of the program, whichever began first.
    const order = [...rows.keys()].sort((a, b) => a.localeCompare(b, "en", { numeric: true }));
    if (changed("order", order)) steps.replaceChildren(...order.map((a) => rows.get(a).li));
    if (book.open) lines();
  }
  /// The steps that call a tool with no agent between: the server's account of
  /// a run lists the tasks, questions and workflows, and the journal the rest.
  function calls() {
    const known = new Set((run.steps || []).map((s) => s.addr)), found = new Map();
    for (const e of events) {
      if (known.has(e.addr) || !e.kind.startsWith("tool.")) continue;
      const s = found.get(e.addr) || { addr: e.addr, path: e.path, started_at: e.ts, agent: e.data.tool, state: "running" };
      s.state = e.kind === "tool.called" ? "running" : e.kind === "tool.returned" && e.data.ok ? "done" : "failed";
      s.ended_at = s.state === "running" ? null : e.ts;
      if (s.state === "running" && run.ended_at) { s.state = "cancelled"; s.ended_at = run.ended_at; }
      found.set(e.addr, s);
    }
    return found.values();
  }
  async function look() {
    try {
      const now = await ask(`${path}?${as()}`);
      if (over) return;
      run = now;
      wrong.hidden = true;
      draw();
    } catch (e) { if (!over) trouble(e, wrong); }
  }
  // A run writes several lines at a time: it is looked at once for them all.
  const lookSoon = () => { if (!soon) soon = setTimeout(() => { soon = null; look(); }, 250); };

  async function follow() {
    while (!over && !document.hidden) {
      feed = new AbortController();
      try {
        const r = await ask(`${path}/events?${as()}&after=${events.length}`, null, { whole: true, signal: feed.signal });
        if (!r.ok) throw new Refused(r.status, (await r.json().catch(() => ({}))).error || "");
        const read = r.body.pipeThrough(new TextDecoderStream()).getReader();
        for (let rest = ""; ;) {
          const { value, done } = await read.read();
          if (done || over) break;
          const parts = (rest + value).split("\n\n");
          rest = parts.pop();
          for (const p of parts) {
            const got = {};
            for (const l of p.split("\n")) { const i = l.indexOf(":"); if (i > 0) got[l.slice(0, i)] = l.slice(i + 1).trim(); }
            if (got.id && got.data && !got.event) { events.push(JSON.parse(got.data)); lookSoon(); }
          }
        }
        await look();
        if (run && ["done", "failed", "cancelled"].includes(run.state)) return;
      } catch (e) {
        if (over || e.name === "AbortError") return;
        trouble(e, wrong);
        if (e.status === 401 || e.status === 403 || e.status === 404) return;
      }
      await new Promise((ok) => setTimeout(ok, 2000));
    }
  }
  // A feed holds a connection: none is held for a page nobody looks at.
  const seen = () => { if (document.hidden) { if (feed) feed.abort(); } else { look(); follow(); } };
  document.addEventListener("visibilitychange", seen);
  look();
  follow();
  // While a model or a tool is waited for, nothing comes but the time.
  (function tick() {
    if (over) return;
    if (run && !document.hidden && (run.steps || []).some((s) => s.busy)) draw();
    setTimeout(tick, 2000);
  })();

  // What holds every run of a workflow, or of the program, is let go of by
  // whoever said it, from the command line: not from the page of one run.
  function pausing() {
    const held = run.paused, bad = el("span", { class: "wrong", role: "alert" });
    if (held && held.of !== "run") return null;
    return el("div", null, el("button", { onclick: async () => {
      try { await ask(`${path}/${held ? "resume" : "pause"}`, { as: at.role }); tell(held ? "The run goes on." : "The run is paused after what is under way."); look(); } catch (e) { bad.textContent = e.message; }
    } }, held ? "Go on" : "Pause this run"), bad);
  }

  // A word to the agents at work: read before their next turn.
  function speaking() {
    const text = el("input", { "aria-label": "What to say", placeholder: "what it should know" });
    const names = [...new Set(run.at_work.map((t) => t.step))];
    const to = el("select", { "aria-label": "To whom" }, el("option", { value: "" }, "every agent at work"), names.map((n) => el("option", { value: n }, n)));
    const bad = el("span", { class: "wrong", role: "alert" });
    const say = el("form", { class: "row", hidden: true, onsubmit: async (ev) => {
      ev.preventDefault();
      try { await ask(`${path}/tell`, { as: at.role, who: $("name").value.trim() || undefined, text: text.value, step: to.value || undefined }); tell("It is read before the next turn."); look(); } catch (e) { bad.textContent = e.message; }
    } }, text, names.length > 1 && to, el("button", { class: "main" }, "Say it"), el("button", { type: "button", onclick: () => { say.hidden = true; open.hidden = false; open.focus(); } }, "Never mind"), bad);
    const open = el("button", { onclick: () => { open.hidden = true; say.hidden = false; text.focus(); } }, names.length > 1 ? "Say something to the agents" : "Say something to the agent");
    return el("div", null, open, say);
  }

  function stopping() {
    const why = el("input", { "aria-label": "Why", placeholder: "why (kept in the journal)" });
    const bad = el("span", { class: "wrong", role: "alert" });
    const sure = el("form", { class: "row", hidden: true, onsubmit: async (ev) => {
      ev.preventDefault();
      try { await ask(`${path}/cancel`, { as: at.role, reason: why.value }); tell("The run was told to stop."); look(); } catch (e) { bad.textContent = e.message; }
    } }, why, el("button", { class: "main" }, "Stop it"), el("button", { type: "button", onclick: () => { sure.hidden = true; open.hidden = false; open.focus(); } }, "Let it go on"), bad);
    const open = el("button", { onclick: () => { open.hidden = true; sure.hidden = false; why.focus(); } }, "Stop this run");
    return el("div", null, open, sure);
  }

  /// What is written of an answer, laid over what stands there: a record field
  /// by field, and one inside it. `parts`: the names of its fields (`a.b`).
  const hasParts = (parts, at) => parts.some((n) => n.startsWith(at));
  const plain = (v) => v !== null && typeof v === "object" && !Array.isArray(v);
  function laid(was, over, parts, at = "") {
    if (!plain(was) || !plain(over) || !hasParts(parts, at)) return over;
    const all = { ...was };
    for (const [k, v] of Object.entries(over)) all[k] = laid(was[k], v, parts, `${at}${k}.`);
    return all;
  }
  /// What was taken out of a draft is said to be none: what is not said stays.
  function emptied(got, was, parts, at = "") {
    if (!plain(was) || !plain(got) || !hasParts(parts, at)) return got;
    for (const k of Object.keys(was)) {
      if (got[k] === undefined) { if (was[k] !== null) got[k] = null; } else emptied(got[k], was[k], parts, `${at}${k}.`);
    }
    return got;
  }

  function card(q) {
    const c = q.context || {}, bad = el("p", { class: "wrong", role: "alert", hidden: true });
    // What only says how to ask is left out; what this page does not know of
    // is shown as it is, never dropped: a person says yes to what they see.
    const drawn = ["show", "tool", "args", "task", "step", "untrusted", "last_error", "options", "text", "wants", "declines", "optional", "not_taken", "must", "edits", "timeout_ms", "backup", "call", "rule", "arm", "queued", "duty", "kind", "refused", "always", "says", "draft", "in_parts"];
    const others = Object.entries(c).filter(([k, v]) => !drawn.includes(k) && v !== null);
    const shown = (v) => (typeof v === "object" && !Array.isArray(v) ? facts(v) : el("pre", null, words(v)));
    const wants = `This takes a value of the type ${c.wants}`;
    // Why it is asked again: the journal's line may come after the question.
    let said = false;
    const again = () => {
      const last = events.filter((e) => e.kind === "ask.answered" && e.data.id === q.id && e.data.answer === "provide").pop();
      if (said || !(q.n > 0) || !last || !c.wants) return;
      said = true;
      bad.textContent = `The last answer, ${JSON.stringify(last.data.value)}, was not taken: ${c.not_taken || wants}`;
      bad.hidden = false;
    };
    const buttons = [];
    // Why the answer is no: kept with it, and what an agent hears that goes
    // on after one.
    const whyNot = el("input", { "aria-label": "If no, why", placeholder: c.refused ? "if no, why (the agent reads it, and goes on)" : "if no, why (kept with the answer)" });
    const send = async (answer, value, always) => {
      buttons.forEach((b) => { b.disabled = true; });
      try {
        await ask(`${path}/answers`, { ask: q.id, n: q.n, answer, value, always, reason: (answer === "reject" && !always && whyNot.value.trim()) || undefined, as: at.role, who: $("name").value.trim() || undefined });
        tell(`Answered: ${value === undefined ? answer : answer === "provide" ? words(value) : `${answer}: ${words(value)}`}`);
        look();
      } catch (e) {
        bad.textContent = e.message;
        bad.hidden = false;
        buttons.forEach((b) => { b.disabled = false; });
      }
    };
    const button = (text, does, main) => { const b = el("button", { type: "button", class: main && "main", onclick: does }, text); buttons.push(b); return b; };
    const how = [];
    if (!q.roles.includes(at.role)) {
      how.push(el("p", null, `This is for ${q.roles.join(" or ")}, and you are acting as ${at.role}.`),
        el("div", { class: "row" }, q.roles.filter((x) => at.roles.includes(x)).map((x) => button(`Act as ${x}`, () => act(x)))));
    } else {
      const asked = q.choices.filter((x) => x !== "provide"), row = [];
      if (q.choices.includes("provide")) {
        if (c.options) {
          row.push(...c.options.map((o) => button(o, () => send("provide", o), o === c.draft)));
        } else {
          const box = el("textarea", { "aria-label": q.message });
          // What somebody wrote of it so far, or what the question starts as.
          const kept = q.draft && q.draft.value, was = kept === undefined || kept === null ? c.draft : c.in_parts ? laid(c.draft, kept, c.in_parts) : kept;
          if (was !== undefined && was !== null) box.value = typeof was === "string" && (c.text || /^Text\??$/.test(c.wants || "")) ? was : JSON.stringify(was, null, 2);
          const give = () => {
            try {
              const got = read(c.text ? "Text" : c.wants || "", box.value);
              return send("provide", c.in_parts ? emptied(got, was, c.in_parts) : got);
            } catch (e) {
              bad.textContent = e.message;
              bad.hidden = false;
            }
          };
          how.push(c.last_error && el("p", null, "Let it try again, or write the result here yourself: it is held to the same checks."), box, !c.text && c.wants && el("p", { class: "quiet" }, `${wants}.`));
          row.push(button("Send", give, true));
        }
      }
      // Who leads a talk: what they say goes with whom they pick.
      const say = c.says && el("textarea", { "aria-label": "What you say to them", placeholder: "what you say to them (it may stay empty)" });
      if (say) how.push(say);
      if (c.declines && !asked.includes("reject")) asked.push("reject");
      if (asked.includes("reject")) how.push(el("p", null, whyNot));
      how.push(el("div", { class: "row" }, row, asked.map((x) => button(x === "reject" && c.declines ? (c.optional ? "Go on without an answer" : "Decline to answer, and stop the run") : x[0].toUpperCase() + x.slice(1), () => send(x, (say && say.value.trim()) || undefined), x === "approve")),
        c.always && asked.includes("approve") && button("Approve, and let calls like it go for the rest of this run", () => send("approve", undefined, "run")),
        c.always === true && asked.includes("approve") && button("Approve, and let calls like it go from now on, in every run", () => send("approve", undefined, true))));
    }
    const boxed = q.roles.includes(at.role) && q.choices.includes("provide") && !c.options;
    const kind = c.tool ? `Allow this call to ${c.tool}?` : q.message;
    const section = el("section", { class: "ask" }, el("h3", null, kind),
      el("p", { class: "quiet" }, `asked of ${q.roles.join(" or ")} at ${new Date(q.at).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })}${c.task || c.step ? `, for the step ${c.task || c.step}` : ""}`),
      c.show !== null && c.show !== undefined && !(boxed && JSON.stringify(c.show) === JSON.stringify(c.draft)) && shown(c.show),
      // What it starts as, where there is no box here that has it.
      c.draft !== null && c.draft !== undefined && !boxed && JSON.stringify(c.show) !== JSON.stringify(c.draft) && [el("p", null, el("b", null, "It starts as:")), shown(c.draft)],
      (c.must || []).map((m) => el("p", { class: "quiet" }, m)),
      // What is said yes to, whole: the question itself cuts it short.
      c.tool && [el("p", null, el("b", null, "The call, with all it would send:")), facts(c.args), el("p", { class: "quiet" }, q.message)],
      c.untrusted && el("p", null, "It was written from text that came from outside."),
      c.last_error && [el("p", null, el("b", null, "What went wrong:")), el("pre", null, words(c.last_error))],
      others.length > 0 && facts(Object.fromEntries(others)), how, bad);
    return { section, again };
  }

  function row(addr) {
    const name = el("span", { class: "name" }), how = el("span"), took = el("span", { class: "took" }), bar = el("i");
    const inside = el("div", { class: "inside" });
    const d = el("details", { ontoggle: () => fillIn() }, el("summary", null, name, how, el("span", { class: "bar", "aria-hidden": "true" }, bar), took), inside);
    let step = null, had = "", was = "";
    const fillIn = () => {
      if (!d.open) return;
      const its = events.filter((e) => e.addr === addr);
      const now = `${its.length} ${JSON.stringify(step.output)}`;
      if (now === had) return;
      had = now;
      inside.replaceChildren(...its.map(line));
    };
    return { li: el("li", null, d), set(s, from, to) {
      step = s;
      // `seen[0]` is the first item of a loop. A step with a `label` goes by it.
      const parts = s.path.split("/").slice(1).map((x) => x.replace(/\[(\d+)\]/g, (_, n) => ` ${Number(n) + 1}`));
      if (s.label) parts[parts.length - 1] = s.label;
      name.title = s.label ? s.path : "";
      // Since when a model or a tool is waited for: one that hangs is seen.
      const waits = s.busy && s.state === "running" && to - s.busy.since > 3000 && `waiting ${long(to - s.busy.since)} for ${s.busy.tool || s.busy.model}`;
      fill(name, parts.join(" / "), el("span", { class: "by" }, [s.agent, s.attempts > 1 && `${s.attempts} tries`, waits].filter(Boolean).map((x, i) => (i ? ", " : " ") + x).join("")));
      how.replaceChildren(state(s.state));
      // What went wrong is what a person came for.
      if (s.state === "failed" && was !== "failed") d.open = true;
      was = s.state;
      const end = s.ended_at || (s.state === "running" ? to : null);
      took.textContent = end ? long(end - s.started_at) : "";
      const all = Math.max(1, to - from);
      bar.style.left = `${Math.min(99, 100 * (s.started_at - from) / all)}%`;
      bar.style.width = `${Math.max(0, 100 * ((end || s.started_at) - s.started_at) / all)}%`;
      fillIn();
    } };
  }
  /// What one line of the journal says, in words where it has some.
  function line(e) {
    const d = e.data || {};
    const time = el("span", { class: "at" }, new Date(e.ts).toLocaleTimeString());
    const p = (...x) => el("div", { class: "line" }, time, ...x);
    switch (e.kind) {
      case "task.started": return p(el("b", null, `Try ${d.attempt}`), ` asked of ${d.agent}${d.model ? ` (${d.model})` : ""}`, el("pre", null, d.goal), d.system && el("details", null, el("summary", null, "Its standing words"), el("pre", null, d.system)));
      case "turn.asked": return p("Asked ", el("b", null, d.agent), (d.repo || d.model) && ` (${d.repo ? d.repo.split("/").pop() : d.model})`, d.what === "hear" ? ` what ${d.file} says` : d.what === "pick" ? ` which of ${d.candidates} is best` : d.what === "judge" ? " for its verdict" : "");
      case "agent.turn": return p(`The model answered in ${long(d.ms)}, having read ${many(d.input_tokens || 0, "token")} and written ${many(d.output_tokens || 0, "token")}`, d.text && el("pre", null, d.text));
      case "ensure.passed": return p("Held: ", el("code", null, d.ensure));
      case "ensure.failed": return p(el("b", { class: "wrong" }, "Refused: "), el("code", null, d.ensure), d.why && ` ${d.why}`, d.output !== undefined && el("pre", null, words(d.output)));
      case "task.attempt_failed": return p(el("b", { class: "wrong" }, `Try ${d.attempt} failed`), el("pre", null, words(d.reason)));
      case "task.handed": if (d.person) return p(el("b", null, d.who || d.from), d.unanswered ? ` had not answered after ${d.unanswered}` : d.passes ? " let it pass" : d.ends ? " ended the talk" : d.back ? " said" : [" gave the floor to ", el("b", null, d.to)], d.why && el("pre", null, words(d.why)));
        return p(d.back ? "Said its words; back to " : "Handed over to ", el("b", null, d.to), d.why && el("pre", null, words(d.why)));
      case "task.failed": case "workflow.failed": return p(el("b", { class: "wrong" }, "Failed"), el("pre", null, words(d.reason)));
      case "task.done": return p(el("b", null, "Handed in"), el("pre", null, words(d.output)));
      case "tools.together": return p("Called together: ", el("b", null, (d.tools || []).join(", ")));
      case "tool.called": return p("Called ", el("b", null, d.tool), el("pre", null, words(d.args)));
      case "tool.returned": return p(el("b", { class: d.ok === false && "wrong" }, d.tool), d.ok === false ? " failed" : " answered", el("pre", null, words(d.result ?? d.content ?? d.error ?? "")));
      case "tool.denied": return p(el("b", { class: "wrong" }, `${d.tool} was not called`), el("pre", null, words(d.why || d.contract || d)));
      case "notify.sent": return p(`Told ${d.to}: ${words(d.message)}`);
      case "workflow.started": case "workflow.done": return p(e.kind === "workflow.done" ? "Ended" : "Began");
      case "said": return p(d.text);
      case "ask.waiting": return p(`Asked ${(d.roles || []).join(" or ")}: ${d.message}`);
      case "ask.answered": return p(el("b", null, `${d.who || d.role || d.by || "Someone"} answered ${d.answer}`), d.value !== undefined && d.value !== null && el("pre", null, words(d.value)));
      default: return el("details", { class: "line" }, el("summary", null, time, e.kind.replace(/[._]/g, " ")), el("pre", null, words(d)));
    }
  }
  function lines() {
    let list = book.querySelector("div");
    if (!list) { list = el("div"); book.append(list); }
    for (const e of events.slice(list.childElementCount)) {
      list.append(el("details", null, el("summary", null, el("span", { class: "line" }, el("span", { class: "at" }, new Date(e.ts).toLocaleTimeString()), el("code", null, e.kind), " ", el("span", { class: "quiet" }, e.path)))));
      const mine = list.lastElementChild;
      mine.addEventListener("toggle", () => { if (mine.childElementCount === 1) mine.append(el("pre", null, words(e.data))); });
    }
  }
  book.addEventListener("toggle", () => { if (book.open) lines(); });
  return { look, end() { over = true; clearTimeout(soon); if (feed) feed.abort(); document.removeEventListener("visibilitychange", seen); } };
}

// ---- begin ----------------------------------------------------------------------

$("who").addEventListener("submit", (e) => e.preventDefault());
const act = (role) => { at.role = role; $("role").value = role; kept.set("role", role); show(); };
$("role").addEventListener("change", (e) => act(e.target.value));
$("name").addEventListener("change", (e) => kept.set("name", e.target.value.trim()));
$("tenant").addEventListener("change", (e) => { kept.set("tenant", e.target.value); location.hash = "#/"; begin(); });
$("member").addEventListener("change", (e) => { kept.set("member", e.target.value); location.hash = "#/"; begin(); });
addEventListener("hashchange", show);
begin();
