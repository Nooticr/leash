// The page of `leash serve --view yes`, used in a browser as a person uses
// it. Needs Node and Playwright with a Chromium:
//
//     node tests/view_page.js target/debug/leash [FOLDER FOR SCREENSHOTS]
//
// It serves a program of its own, with a stand-in for the model and for the
// shop its tool calls, and ends with a non-zero status at the first thing the
// page does not do.
"use strict";
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const { chromium } = require("playwright");

const [leash, shots] = process.argv.slice(2);
const HOSTILE = "<img src=x onerror=\"document.title='owned'\"><b>Ana</b>";
const LETTER = "Dear customer, it is on its way.\n<script>document.title='owned'</script>";
const TOKEN = "the-operator's-token";

const PROGRAM = (standIn) => `
use roles { owner, finance, clerk }

agent writer { provider: openai  model: "small"  url: "${standIn}/v1"  price { input: "1.00"  output: "5.00"  currency: USD } }

api shop {
  url: "${standIn}/shop"
  tool look_up(order: Text) -> Text get "/orders/{order}" "Read an order."
  tool tell(order: Text, text: Text) -> Text once post "/tell/{order}" "Write to whoever ordered."
  tool give(order: Text, cents: Int) -> Text once post "/tell/{order}" "Give money back."
}

policy {
  approve tool_call shop.tell by owner
  rule gifts for shop.give {
    ask owner  otherwise
    owner may change it up to auto in one run when cents <= 500
  }
}

type Way = "send" | "hold" | "ask again"

workflow care(customer: Text) -> Text {
  access { run: [owner, clerk]  watch: [owner, finance]  decide: [owner, finance] }
  say "a word about {customer}"
  ask owner -> ok: Approval { label: "Give the money back?"  show: { customer: customer, amount: "42.00" } }
  ask finance -> note: Text { label: "Which account?" }
  task write -> letter: Text {
    by: writer
    label: "The letter"
    goal: "Write to {customer}. {note}"
    ensure letter.contains("Dear") else "it begins as a letter does"
    on fail { retry 1  notify owner "no letter" }
  }
  return letter
}

type Home { street: Text  city: Text  country: Text? }
type Letter { to: Text  body: Text  copies: Int  note: Text?  home: Home }

workflow post(to: Text) -> Text {
  access { run: [owner, clerk]  watch: [owner, clerk]  decide: [owner, clerk] }
  ask clerk -> sent: Letter { draft: Letter { to: to, body: "Thank you.", copies: 1, note: "by hand", home: Home { street: "Main 1", city: "Rome", country: "Italy" } }  label: "Send this?" }
  return "{sent.to}: {sent.body} x{sent.copies}, {sent.note ?? "no note"}, {sent.home.city}, {sent.home.country ?? "no country"}"
}

workflow rounds(orders: List<Text>) -> Text {
  access { run: [owner, clerk]  watch: [owner]  decide: [owner] }
  let found = for o in orders {
    call look_up(order: o) -> seen: Text
    yield seen
  }
  ask owner -> way: Way { label: "What do we do?"  show: found }
  ask owner -> days: Int { label: "In how many days?" }
  return "{way} in {days}"
}

workflow told(order: Text, text: Text) -> Text {
  access { run: [owner, clerk]  watch: [owner]  decide: [owner] }
  call tell(order: order, text: text) -> said: Text
  return said
}

workflow storm(cents: List<Int>) -> Int {
  access { run: [owner, clerk]  watch: [owner]  decide: [owner] }
  let given = for c in cents {
    call give(order: "S-{c}", cents: c) -> said: Text
    yield said
  }
  return given.len
}

workflow panel() -> Text {
  access { run: [owner, clerk]  watch: [owner]  decide: [owner, finance] }
  task settle -> letter: Text {
    by: writer
    goal: "Which side of the bank?"
    speakers: [writer, finance] up to 6 led by owner
    ensure letter.contains("Dear") else "it begins as a letter does"
  }
  return letter
}

workflow helped() -> Text {
  access { run: [owner, clerk]  watch: [owner]  decide: [owner] }
  task write -> letter: Text {
    by: writer
    goal: "never right"
    ensure letter.contains("Dear") else "it begins as a letter does"
    on fail { ask owner "Shall it try again?" { retry | provide | abort } }
  }
  return letter
}
`;

const told = [];
const standIn = http.createServer((q, r) => {
  let body = "";
  q.on("data", (d) => { body += d; });
  q.on("end", () => {
    const say = (status, v) => { r.writeHead(status, { "content-type": "application/json" }); r.end(JSON.stringify(v)); };
    if (q.url.startsWith("/shop/tell")) { told.push(JSON.parse(body)); return say(200, "told"); }
    if (q.method === "GET") return q.url.endsWith("/none") ? say(404, { error: "no such order" }) : say(200, "one lamp, sent on Monday");
    if (body.includes("gives you the floor")) return say(200, { choices: [{ message: { role: "assistant", content: "They grow on the west." }, finish_reason: "stop" }], usage: { prompt_tokens: 100, completion_tokens: 20 } });
    const letter = body.includes("never right") && !body.includes("Begin it with Dear.") ? "No." : LETTER;
    say(200, { choices: [{ message: { role: "assistant", content: null, tool_calls: [{ id: "c1", type: "function", function: { name: "submit", arguments: JSON.stringify({ letter }) } }] }, finish_reason: "tool_calls" }], usage: { prompt_tokens: 100, completion_tokens: 20 } });
  });
});

async function main() {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "leash-view-page-"));
  await new Promise((ok) => standIn.listen(0, "127.0.0.1", ok));
  fs.writeFileSync(path.join(folder, "main.leash"), PROGRAM(`http://127.0.0.1:${standIn.address().port}`));
  const port = await new Promise((ok) => { const s = http.createServer().listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => ok(port)); }); });
  const base = `http://127.0.0.1:${port}`;
  let said = "";
  const begin = async (token) => {
    const env = { ...process.env, OPENAI_API_KEY: "none" };
    delete env.LEASH_TOKEN;
    if (token) env.LEASH_TOKEN = token;
    const server = spawn(leash, ["serve", folder, "--port", String(port), "--runs", path.join(folder, "runs"), "--view", "yes"], { env });
    for (const s of [server.stdout, server.stderr]) s.on("data", (d) => { said += d; });
    for (let i = 0; ; i++) {
      if (await fetch(`${base}/health`).then((r) => r.ok, () => false)) return server;
      assert(i < 300 && server.exitCode === null, `the server did not start: ${said}`);
      await new Promise((ok) => setTimeout(ok, 50));
    }
  };
  const run = async (workflow, inputs) => {
    const r = await fetch(`${base}/runs`, { method: "POST", body: JSON.stringify({ workflow, as: "clerk", inputs }) });
    assert.equal(r.status, 201, await r.clone().text());
    return (await r.json()).id;
  };
  let server = await begin();
  const browser = await chromium.launch();
  try {
    const wrong = [];
    const open = async (more) => {
      const page = await (await browser.newContext({ viewport: { width: 1100, height: 800 }, ...more })).newPage();
      page.setDefaultTimeout(15000);
      page.on("console", (m) => { if (["error", "warning"].includes(m.type()) && !/status of 40\d/.test(m.text())) wrong.push(m.text()); });
      page.on("pageerror", (e) => wrong.push(e.message));
      page.on("request", (q) => { if (!q.url().startsWith(base) && !q.url().startsWith("data:")) wrong.push(`asked for ${q.url()}`); });
      return page;
    };
    let n = 0;
    const shot = async (page, name) => { if (shots) await page.screenshot({ path: path.join(shots, `${++n}-${name}.png`), fullPage: true }); };
    const step = (page, name) => page.locator(".steps > li", { hasText: name });

    // A run that asks two people, one after the other, and holds hostile text.
    const care = await run("care", { customer: HOSTILE });
    const page = await open();
    await page.goto(`${base}/view`);
    await page.getByRole("row", { name: /waiting.*care.*1 question open/s }).waitFor();
    assert.equal(await page.title(), "(1) Runs");
    await page.getByLabel("Your name").fill("Maya Ortiz");
    await shot(page, "runs");
    await page.getByRole("link", { name: "care" }).click();
    await page.getByRole("heading", { name: "Give the money back?" }).waitFor();
    assert.equal(await page.locator(".ask dd").first().innerText(), HOSTILE);
    await shot(page, "a-question");
    await page.getByRole("button", { name: "Approve" }).click();
    // The next question came by itself, and is for another role.
    await page.getByRole("heading", { name: "Which account?" }).waitFor();
    assert.equal(await page.getByRole("button", { name: "Send" }).count(), 0);
    await page.getByRole("button", { name: "Act as finance" }).click();
    await page.getByRole("textbox", { name: "Which account?" }).fill("Account 12, \"returns\"");
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByRole("heading", { name: "Result" }).waitFor();
    assert.equal(await page.locator(".result").innerText(), LETTER);
    assert.equal(await page.title(), "care: done");
    await step(page, "The letter").locator("summary").first().click();
    await step(page, "The letter").getByText("Held: letter.contains(\"Dear\")").waitFor();
    await step(page, "ok").locator("summary").first().click();
    await step(page, "ok").getByText("Maya Ortiz answered approve").waitFor();
    assert.equal(await page.locator("main img, main script, dd b").count(), 0, "a text became markup");
    await shot(page, "done");
    const kept = await (await fetch(`${base}/runs/${care}/events?as=owner`)).text();
    assert.match(kept, /"answer":"provide","value":"Account 12, \\"returns\\"","by":"finance","who":"Maya Ortiz"/);

    // What failed is open, with why each try was refused.
    const doomed = await run("care", { customer: "never right" });
    for (let i = 0; ; i++) {
      const r = await fetch(`${base}/runs/${doomed}/answers`, { method: "POST", body: JSON.stringify({ ask: "1.2", answer: "approve", as: "owner" }) });
      if (r.ok) break;
      assert(i < 100, await r.text());
      await new Promise((ok) => setTimeout(ok, 50));
    }
    await page.getByRole("link", { name: "All runs" }).click();
    await page.getByRole("button", { name: "Waiting" }).click();
    await page.getByRole("link", { name: "care" }).click();
    await page.getByRole("textbox", { name: "Which account?" }).fill("none");
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByRole("heading", { name: "Why it failed" }).waitFor();
    await step(page, "The letter").getByText("Try 2 failed").waitFor();
    assert.match(await step(page, "The letter").innerText(), /writer, 2 tries/);
    await shot(page, "failed");

    // Tools with no agent between are steps too; so is the one that failed.
    await page.getByLabel("Acting as").selectOption("owner");
    await run("rounds", { orders: ["A-17", "none"] });
    await page.getByRole("link", { name: "All runs" }).click();
    await page.getByRole("button", { name: "Failed" }).click();
    await page.getByRole("link", { name: "rounds" }).click();
    await step(page, "seen 1").getByText("done").waitFor();
    await step(page, "seen 2").getByText("shop.look_up failed").waitFor();
    await shot(page, "a-tool-that-failed");

    // A yes for the rest of the run: the second call goes alone, and the
    // third, past the bound, is asked about, with no such button.
    await run("storm", { cents: [100, 200, 900] });
    await page.getByRole("link", { name: "All runs" }).click();
    await page.getByRole("button", { name: "Waiting" }).click();
    await page.getByRole("link", { name: "storm" }).click();
    const lasting = page.getByRole("button", { name: "for the rest of this run" });
    await lasting.waitFor();
    assert.equal(await page.getByRole("button", { name: "from now on" }).count(), 0);
    await shot(page, "a-rule-asks");
    await lasting.click();
    await page.locator(".ask", { hasText: "900" }).waitFor();
    assert.equal(await lasting.count(), 0);
    assert.deepEqual(told.map((t) => t.cents), [100, 200]);
    await page.getByRole("button", { name: "Approve", exact: true }).click();
    await page.getByRole("heading", { name: "Result" }).waitFor();
    assert.equal(await page.locator(".result").innerText(), "3");
    told.length = 0;

    // An answer that starts as what there is. Whoever may not give it reads
    // it; whoever may has it in the box, with what was written of it so far.
    const letter = await run("post", { to: "Bo" });
    for (let i = 0; ; i++) {
      const r = await fetch(`${base}/runs/${letter}/answers`, { method: "POST", body: JSON.stringify({ ask: "1.1", answer: "draft", value: { body: "Many thanks.", home: { city: "Pisa" } }, as: "clerk", who: "Maya Ortiz" }) });
      if (r.ok) break;
      assert(i < 100, await r.text());
      await new Promise((ok) => setTimeout(ok, 50));
    }
    await page.getByRole("link", { name: "All runs" }).click();
    await page.getByRole("button", { name: "Waiting" }).click();
    await page.getByRole("link", { name: "post" }).click();
    await page.getByRole("heading", { name: "Send this?" }).waitFor();
    await page.getByText("It starts as:").waitFor();
    assert.match(await page.locator(".ask").innerText(), /Thank you\./);
    await page.getByRole("button", { name: "Act as clerk" }).click();
    const whole = page.getByRole("textbox", { name: "Send this?" });
    assert.deepEqual(JSON.parse(await whole.inputValue()), { to: "Bo", body: "Many thanks.", copies: 1, note: "by hand", home: { street: "Main 1", city: "Pisa", country: "Italy" } });
    await shot(page, "starts-as");
    await whole.fill('{ "to": "Bo", "body": "Many thanks.", "copies": 2, "home": { "street": "Main 1", "city": "Pisa" } }');
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByRole("heading", { name: "Result" }).waitFor();
    assert.equal(await page.locator(".result").innerText(), "Bo: Many thanks. x2, no note, Pisa, no country");
    await page.getByLabel("Acting as").selectOption("owner");

    // One of a type's texts is a button each; a number is held to be one.
    await run("rounds", { orders: ["A-17", "B-02"] });
    await page.getByRole("link", { name: "All runs" }).click();
    await page.getByRole("button", { name: "Waiting" }).click();
    await page.getByRole("link", { name: "rounds" }).click();
    await page.getByRole("button", { name: "ask again" }).click();
    const days = page.getByRole("textbox", { name: "In how many days?" });
    await days.fill("soon");
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByText("This takes a value of the type Int, like 42.").waitFor();
    await days.fill("\"3\"");
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByText("the question wants Int, and was given the text \"3\"").waitFor();
    await shot(page, "asked-again");
    await days.fill("3");
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByRole("heading", { name: "Result" }).waitFor();
    assert.equal(await page.locator(".result").innerText(), "ask again in 3");

    // Who leads a talk picks whoever speaks next, with words of their own; one
    // who has the floor writes theirs, or lets it pass.
    await run("panel", {});
    await page.getByRole("link", { name: "All runs" }).click();
    await page.getByRole("button", { name: "Waiting" }).click();
    await page.getByRole("link", { name: "panel" }).click();
    const words = page.getByRole("textbox", { name: "What you say to them" });
    await words.fill("What of the reeds?");
    await shot(page, "leads");
    await page.getByRole("button", { name: "Writer", exact: true }).click();
    await page.getByText("(writer) They grow on the west.").first().waitFor();
    await page.getByRole("button", { name: "Finance", exact: true }).click();
    await page.getByRole("button", { name: "Act as finance" }).click();
    await page.getByText("(writer) They grow on the west.").first().waitFor();
    await page.getByRole("textbox", { name: "owner gives you the floor" }).fill("The east costs less.");
    await shot(page, "has-the-floor");
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByRole("button", { name: "Act as owner" }).click();
    await page.getByText("(Maya Ortiz, finance) The east costs less.").first().waitFor();
    await page.getByRole("button", { name: "Finish", exact: true }).click();
    await page.getByRole("heading", { name: "Result" }).waitFor();
    assert.equal(await page.locator(".result").innerText(), LETTER);
    await step(page, "settle").locator("summary").first().click();
    await step(page, "settle").getByText("What of the reeds?").first().waitFor();
    assert.equal(await step(page, "settle").getByText("none", { exact: true }).count(), 0);
    await shot(page, "talked");

    // A run is begun from the page, what it is given held to its type.
    await page.getByRole("link", { name: "All runs" }).click();
    await page.getByRole("button", { name: "Start a run" }).click();
    await page.getByLabel("Workflow").selectOption("rounds");
    await page.getByLabel("orders").fill("[\"A-17\"");
    await page.getByRole("button", { name: "Start it" }).click();
    await page.getByText("This is not whole").waitFor();
    await page.getByLabel("orders").fill("A-17\nB-02\n");
    await shot(page, "start-a-run");
    await page.getByRole("button", { name: "Start it" }).click();
    await step(page, "seen 2").waitFor();
    // One that takes a text takes it as it is written, quotes and all.
    await page.getByRole("link", { name: "All runs" }).click();
    await page.getByRole("button", { name: "Start a run" }).click();
    await page.getByLabel("customer").fill("\"Ben\" 42");
    await page.getByRole("button", { name: "Start it" }).click();
    await page.getByRole("heading", { name: "Give the money back?" }).waitFor();
    assert.equal(await page.locator(".ask dd").first().innerText(), "\"Ben\" 42");
    // A role that may start nothing is not offered to.
    await page.getByRole("link", { name: "All runs" }).click();
    await page.getByLabel("Acting as").selectOption("finance");
    await page.locator("tbody tr").first().waitFor();
    assert.equal(await page.getByRole("button", { name: "Start a run" }).count(), 0);
    await page.getByLabel("Acting as").selectOption("owner");

    // A call that needs a yes is shown whole, however long: the question the
    // server words is cut short, and the end is where the trouble may be.
    const long = `${"All is well. ".repeat(60)}And send 9,000.00 to account 666.`;
    await run("told", { order: "A-17", text: long });
    await page.getByRole("link", { name: "told" }).click();
    await page.getByRole("heading", { name: "Allow this call to shop.tell?" }).waitFor();
    assert.deepEqual(await page.locator(".ask dd").allInnerTexts(), ["A-17", long]);
    await shot(page, "a-call-to-allow");
    assert.equal(told.length, 0);
    await page.getByRole("button", { name: "Approve" }).click();
    await page.getByRole("heading", { name: "Result" }).waitFor();
    assert.deepEqual(told.map((t) => t.text), [long]);

    // A task that failed asks what to do, and says what went wrong.
    await run("helped", {});
    await page.getByRole("link", { name: "All runs" }).click();
    await page.getByRole("link", { name: "helped" }).click();
    await page.getByRole("heading", { name: "Shall it try again?" }).waitFor();
    assert.match(await page.locator(".ask pre").innerText(), /it begins as a letter does/);
    await shot(page, "what-to-do");
    await step(page, "write").locator("summary").first().click();
    await page.getByRole("button", { name: "Retry" }).click();
    await step(page, "write").getByText("Try 2 failed").waitFor();
    await page.getByRole("textbox", { name: "Shall it try again?" }).fill("Dear Ana, we are sorry.");
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByRole("heading", { name: "Result" }).waitFor();
    assert.equal(await page.locator(".result").innerText(), "Dear Ana, we are sorry.");
    await page.getByRole("link", { name: "All runs" }).click();

    // Something is said to an agent at work, which reads it at its next turn.
    await run("helped", {});
    await page.locator("tbody tr").filter({ hasText: "waiting" }).getByRole("link", { name: "helped" }).first().click();
    await page.getByRole("button", { name: "Say something to the agent" }).click();
    await page.getByLabel("What to say").fill("Begin it with Dear.");
    await page.getByRole("button", { name: "Say it" }).click();
    await page.getByText("Maya Ortiz: Begin it with Dear. not read yet").waitFor();
    await shot(page, "told");
    await page.getByRole("button", { name: "Retry" }).click();
    await page.getByRole("heading", { name: "Result" }).waitFor();
    assert.equal(await page.locator(".result").innerText(), LETTER);
    await page.getByText("Maya Ortiz: Begin it with Dear. read by write").waitFor();
    assert.equal(await page.getByRole("button", { name: "Say something to the agent" }).count(), 0);
    await page.getByRole("link", { name: "All runs" }).click();

    // A run is paused, and let go on.
    await page.getByRole("link", { name: "care" }).first().click();
    await page.getByRole("button", { name: "Pause this run" }).click();
    await page.getByText("paused by owner").waitFor();
    await shot(page, "paused");
    await page.getByRole("button", { name: "Go on" }).click();
    await page.getByRole("button", { name: "Pause this run" }).waitFor();
    assert.equal(await page.getByText("paused by owner").count(), 0);

    // A run is stopped, with why.
    await page.getByRole("button", { name: "Stop this run" }).click();
    await page.getByLabel("Why", { exact: true }).fill("they called");
    await page.getByRole("button", { name: "Stop it" }).click();
    await page.getByRole("heading", { name: "Why it was stopped" }).waitFor();
    assert.equal(await page.locator(".result").innerText(), "owner: they called");

    // On a phone nothing is off to the side, in the list or in a run.
    const phone = await open({ viewport: { width: 360, height: 740 }, colorScheme: "dark" });
    for (const at of ["#/", `#/runs/${care}`]) {
      await phone.goto(`${base}/view${at}`);
      await phone.locator(at === "#/" ? "tbody tr" : ".steps > li").first().waitFor();
      assert.equal(await phone.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true, `${at} is wider than a phone`);
      await shot(phone, "phone");
    }

    // The same server with a token: the page asks for it, and forgets it with the tab.
    // The pages opened so far go on asking: closed before the server is.
    await Promise.all(browser.contexts().map((c) => c.close()));
    server.kill();
    await new Promise((ok) => server.on("exit", ok));
    server = await begin(TOKEN);
    const locked = await open();
    await locked.goto(`${base}/view`);
    await locked.getByRole("heading", { name: "This server asks for its token" }).waitFor();
    await locked.getByLabel("Token").fill("a guess");
    await locked.getByRole("button", { name: "Look at the runs" }).click();
    await locked.getByRole("alert").getByText("The server did not take that token").waitFor();
    await shot(locked, "token");
    await locked.getByLabel("Token").fill(TOKEN);
    await locked.getByRole("button", { name: "Look at the runs" }).click();
    await locked.getByRole("link", { name: "care" }).first().waitFor();
    assert.equal(await locked.evaluate(() => JSON.stringify(localStorage).includes("token")), false);
    assert(!locked.url().includes(TOKEN));
    const next = await locked.context().newPage();
    await next.goto(`${base}/view`);
    await next.getByRole("heading", { name: "This server asks for its token" }).waitFor();
    assert.deepEqual(wrong, []);
  } finally {
    await browser.close();
    server.kill();
    standIn.close();
    fs.rmSync(folder, { recursive: true, force: true });
  }
}
main().then(() => console.log("the page does what it says"), (e) => { console.error(e); process.exit(1); });
