// The page of a workflow exposed with `page: yes`, used in a browser as a
// person uses it. Needs Node and Playwright with a Chromium:
//
//     node tests/form_page.js target/debug/leash [FOLDER FOR SCREENSHOTS]
//
// It serves a program of its own, and ends with a non-zero status at the first
// thing the page does not do.
"use strict";
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const fs = require("node:fs");
const http = require("node:http");
const net = require("node:net");
const os = require("node:os");
const path = require("node:path");
const { chromium } = require("playwright");

const [leash, shots] = process.argv.slice(2);
const KEY = "a-members-key";
const HOSTILE = "<img src=x onerror=\"document.title='owned'\">";

const PROGRAM = `
use roles { owner, client, clerk }

type Kind = "market" | "science" | "history"
type Source { url: Url  trust: Int }
type Address { street: Text  city: Text  country: Text? }
enum Way { Post(to: Text)  Mail(address: Text, copies: Int)  Nothing }
type Report { title: Text  points: List<Text>  sources: List<Source>  cost: Money  page: Url  way: Way  kinds: List<Kind>  notes: Map<Text, Text>  limit: Money?  near: Address? }
type State { round: Int  of: Int }

workflow research(
  /// What to look into, in a sentence or two
  topic: Text,
  kind: Kind,
  depth: Int = 2,            /// how many rounds, from 1 to 5
  fast: Bool = false,
  words: List<Text> = ["one", "two"],
  sources: List<Source> = [],
  kinds: List<Kind> = [],
  way: Way,
  limit: Money?,
  near: Address?,
  notes: Map<Text, Text> = {},
) -> Report {
  label: "Deep research"
  expose "/tools/research" as client { describe: "Reads the web for you"  open: yes  page: yes }
  access { run: [owner, client]  decide: [owner, client] }
  shows State
  ensure depth >= 1 && depth <= 5 else "a depth from 1 to 5"
  say "Beginning on {topic} with {words.len} word(s)"
  show State { round: 1  of: depth }
  ask client -> focus: Text { label: "Which years?" }
  ask client -> to: Address { label: "Where do we send it?" }
  ask client -> pick: Kind { label: "Is it about this?" }
  ask client -> days: Int { label: "In how many days?" }
  ask client -> ok: Approval { label: "Shall we go on?"  show: { focus: focus, to: to, days: days, pick: pick } }
  wait 1s
  return Report { title: "On {topic}", points: ["First, {focus}", "Fast: {fast}"], sources: sources, cost: 12.50 EUR, page: "https://example.com/report", way: way, kinds: kinds, notes: notes, limit: limit, near: near }
}

workflow quick(name: Text) -> Text {
  expose "/hello" as client { key: HELLO_KEY  page: yes }
  access { run: [owner, client]  decide: [owner, clerk] }
  if name == "slow" { wait 60s }
  if name == "clerk" { ask clerk -> ok: Approval { label: "Let them in?" } }
  return "Hello {name},\\nand welcome."
}

agent writer { provider: openai  model: "m"  url: "http://127.0.0.1:MODEL/v1" }
type Plan { title: Text  steps: List<Text> }
workflow tells(of: Text) -> Text {
  expose "/tells" as client { key: HELLO_KEY  page: yes  streams: [answer, plan] }
  access { run: [owner, client]  decide: [owner, client] }
  agent: writer
  on fail { retry 1 then notify owner "x" then abort }
  task plan -> p: Plan { goal: "A plan"  ensure p.steps.len > 1 }
  task answer -> a: Text { prompt: "Tell of {of}"  ensure !a.contains("not know") else "Say what you know" }
  return a
}

/// Remembers by the name of the conversation
session told by thread { window 5 turns }
workflow guide(question: Text, /// what you want to know
  thread: Text, place: Text = "Lyon", map: File?) -> Text {
  label: "City guide"
  expose "/guide" as client {
    open: yes
    page: chat {
      hello: "Good morning. Ask me about a town."
      try: ["Where to sleep?", "What is open on Sunday?"]
      placeholder: "Your question"
    }
  }
  access { run: [owner, client]  decide: [owner, client] }
  if question == "fail" { fail "we do not speak of that" }
  if question == "ask" {
    ask client -> which: Text { label: "Which street?" }
    return "Then {which}"
  }
  recall told(thread) -> before
  let n = before.map(t => t.user).join(", ")
  remember told(thread) { user: question  assistant: "yes" }
  let with = if map.exists { " with a map" } else { "" }
  return "{question} in {place}{with}, after: {n}"
}
type Side = "user" | "assistant"
type Line { role: Side  text: Text }
workflow echo(said: Text, before: List<Line> = []) -> Text {
  expose "/echo" as client { open: yes  page: chat }
  access { run: [owner, client]  decide: [owner, client] }
  let all = before.map(l => "{l.role}: {l.text}").join(" / ")
  return "[{all}] {said}"
}

type Kept { photo: Image  papers: List<File>  signed: Document }
workflow papers(photo: Image, papers: List<File> = [], other: File?) -> Kept {
  expose "/papers" as client { key: HELLO_KEY  page: yes }
  access { run: [owner, client]  decide: [owner, client] }
  ask client -> signed: Document { label: "The signed page?"  show: { photo: photo } }
  return Kept { photo: photo, papers: papers, signed: signed }
}
`;

/// A model that writes a piece each time the test lets it.
const pieces = { go: null, wait: () => new Promise((ok) => { pieces.go = ok; }) };
const model = http.createServer((req, res) => {
  let body = "";
  req.on("data", (d) => { body += d; }).on("end", async () => {
    const asked = JSON.parse(body), plan = (asked.tools || []).some((t) => t.function.name === "submit");
    const words = plan ? ['{"title": "Tides", "steps": ["Mo', 'on", "Sun"]}'] : /Say what you know/.test(body) ? [`The moon ${HOSTILE}`, "\npulls."] : ["I do", " not know"];
    res.writeHead(200, { "content-type": "text/event-stream" });
    const send = (delta) => res.write(`data: ${JSON.stringify({ choices: [{ index: 0, delta }] })}\n\n`);
    for (const w of words) {
      send(plan ? { tool_calls: [{ index: 0, id: "1", type: "function", function: { ...(w === words[0] && { name: "submit" }), arguments: w } }] } : { content: w });
      await pieces.wait();
    }
    res.end("data: [DONE]\n\n");
  });
});
const go = async () => { while (!pieces.go) await new Promise((ok) => setTimeout(ok, 10)); const next = pieces.go; pieces.go = null; next(); };

const freePort = () => new Promise((ok) => { const s = net.createServer().listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => ok(port)); }); });
let taken = 0;
const shot = async (page, name) => { if (shots) await page.screenshot({ path: path.join(shots, `form-${String(++taken).padStart(2, "0")}-${name}.png`), fullPage: true }); };

async function main() {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "leash-form-"));
  await new Promise((ok) => model.listen(0, "127.0.0.1", ok));
  fs.writeFileSync(path.join(folder, "main.leash"), PROGRAM.replace("MODEL", model.address().port));
  const port = await freePort();
  const base = `http://localhost:${port}`;
  const server = spawn(leash, ["serve", folder, "--port", String(port), "--runs", path.join(folder, "runs")], { env: { ...process.env, HELLO_KEY: KEY, LEASH_TOKEN: "", LEASH_PUBLIC_URL: "" }, stdio: ["ignore", "ignore", "inherit"] });
  for (let i = 0; ; i++) {
    try { await fetch(`${base}/health`); break; } catch (e) { assert(i < 200, "the server never listened"); await new Promise((ok) => setTimeout(ok, 50)); }
  }
  const browser = await chromium.launch();
  const wrong = [];
  const open = async (given) => {
    const page = await (await browser.newContext(given)).newPage();
    page.setDefaultTimeout(15000);
    page.on("pageerror", (e) => wrong.push(`${e}`));
    page.on("console", (m) => { if (m.type() === "error" && !/status of (400|401|403|404|429)|ERR_FAILED/.test(m.text())) wrong.push(m.text()); });
    return page;
  };
  const runs = () => fs.readdirSync(path.join(folder, "runs")).filter((f) => f.endsWith(".jsonl")).length;
  try {
    const page = await open({ viewport: { width: 900, height: 900 } });
    // The address fills boxes, and begins nothing.
    await page.goto(`${base}/tools/research?topic=${encodeURIComponent(HOSTILE)}&depth=9&kinds=market&kinds=history`);
    await page.getByRole("heading", { name: "Deep research" }).waitFor();
    assert.equal(await page.title(), "Deep research");
    const box = (name) => page.getByLabel(name, { exact: true });
    assert.equal(await box("Topic").inputValue(), HOSTILE);
    assert.equal(await box("Depth").inputValue(), "9");
    assert.equal(await box("Words").inputValue(), "one\ntwo");
    assert.equal(await box("market").isChecked() && await box("history").isChecked() && !(await box("science").isChecked()), true);
    await page.getByText("What to look into, in a sentence or two.").waitFor();
    await page.getByText("How many rounds, from 1 to 5.").waitFor();
    assert.equal(runs(), 0);
    await shot(page, "empty");

    // What must be said is asked for before anything is sent.
    const start = page.getByRole("button", { name: "Start" });
    await start.click();
    assert.equal(await box("Kind").evaluate((e) => e === document.activeElement || e.matches(":invalid")), true);
    await box("Kind").selectOption("science");
    await page.getByLabel("Way: which").selectOption("Mail");
    await box("Copies").fill("2");
    await page.locator("fieldset", { hasText: "Way" }).getByLabel("Address").fill("ana@example.com");
    await box("Limit").fill("12,5");
    await start.click();
    await page.getByRole("alert").getByText("Limit: which currency?").waitFor();
    await page.getByLabel("Limit: currency").fill("eur");
    await box("Notes").fill("no colon here");
    await start.click();
    await page.getByRole("alert").getByText("is written as name: value").waitFor();
    await box("Notes").fill("who: Ana\nurl: https://a.example/x");
    // Half an address is not one.
    await box("City").fill("Lyon");
    await start.click();
    await page.getByRole("alert").getByText("Street is missing.").waitFor();
    await box("Street").fill("1 Main Street");
    await page.getByRole("button", { name: "Add one" }).click();
    await box("Url").fill("https://example.com/a");
    await box("Trust").fill("4");
    await page.getByRole("button", { name: "Add one" }).click();
    await page.getByRole("button", { name: "Remove" }).last().click();
    await box("Words").fill("one\n\n  three \n");
    await box("Fast").check();
    assert.equal(runs(), 0);
    await start.click();

    // The run says no: why, and the form as it was left.
    await page.getByText("It could not be done").waitFor();
    await page.getByText("A depth from 1 to 5.", { exact: true }).waitFor();
    await shot(page, "failed");
    await page.getByRole("link", { name: "Change it, and start again" }).click();
    assert.equal(await box("Limit").inputValue(), "12,5");
    assert.equal(await box("Url").inputValue(), "https://example.com/a");
    await box("Depth").fill("3");

    // An answer that never came: sent again, it is one run and not two.
    const before = runs();
    let lost = 0;
    await page.route("**/tools/research", async (route) => {
      if (route.request().method() !== "POST" || lost++ > 0) return route.continue();
      await route.fetch();
      return route.abort();
    });
    await start.click();
    await page.getByRole("alert").getByText("The server does not answer").waitFor();
    await start.click();
    await page.getByRole("heading", { name: "Which years?" }).waitFor();
    assert.equal(runs(), before + 1);
    await page.unroute("**/tools/research");
    await page.getByText(`Beginning on ${HOSTILE} with 2 word(s)`).waitFor();
    await page.locator(".result", { hasText: "Round" }).waitFor();
    await shot(page, "asks");

    // It is the same run after the page is loaded again.
    await page.reload();
    await box("Your answer").fill("1860 to 1900");
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByRole("heading", { name: "Where do we send it?" }).waitFor();
    await box("Street").fill("2 Main Street");
    await box("City").fill("Lyon");
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByRole("button", { name: "history" }).click();
    await box("Your answer").fill("12");
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByRole("heading", { name: "Shall we go on?" }).waitFor();
    const shown = await page.locator(".ask .result").innerText();
    for (const t of ["1860 to 1900", "2 Main Street", "Lyon", "12", "history"]) assert(shown.includes(t), `${t} is not in ${shown}`);
    await shot(page, "approve");
    await page.getByRole("button", { name: "Yes", exact: true }).click();
    await page.getByText("Done", { exact: true }).waitFor();
    const gave = await page.locator(".result").innerText();
    for (const t of [`On ${HOSTILE}`, "First, 1860 to 1900", "Fast: true", "https://example.com/a", "12.50 EUR", "ana@example.com", "market", "Ana", "1 Main Street"]) assert(gave.includes(t), `${t} is not in ${gave}`);
    assert.equal(await page.locator(".result img").count(), 0);
    assert.equal(await page.locator(".result a").first().getAttribute("rel"), "noopener noreferrer");
    await shot(page, "done");
    await page.getByRole("link", { name: "Start another" }).click();
    await start.waitFor();
    await page.goto(`${base}/tools/research#nothing-like-it`);
    await page.reload();
    await page.getByText("There is no such run here.").waitFor();

    // On a phone nothing is off to the side.
    const phone = await open({ viewport: { width: 340, height: 700 }, colorScheme: "dark" });
    await phone.goto(`${base}/tools/research`);
    await phone.getByRole("button", { name: "Start" }).waitFor();
    assert.equal(await phone.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true, "wider than a phone");
    await shot(phone, "phone");

    // One with a key asks for it, and forgets it with the tab.
    const locked = await open();
    await locked.goto(`${base}/hello`);
    await locked.getByLabel("Key").fill("a guess");
    await locked.getByRole("button", { name: "Go on" }).click();
    await locked.getByRole("alert").getByText("That key was not taken.").waitFor();
    await locked.getByLabel("Key").fill(KEY);
    await locked.getByRole("button", { name: "Go on" }).click();
    await locked.getByRole("heading", { name: "Hello" }).waitFor();
    await locked.getByLabel("Name").fill("Ana");
    await locked.getByRole("button", { name: "Start" }).click();
    await locked.getByText("Done", { exact: true }).waitFor();
    assert.equal(await locked.locator(".result").innerText(), "Hello Ana,\nand welcome.");
    assert(!locked.url().includes(KEY));
    assert.equal(await locked.evaluate(() => localStorage.length), 0);
    // What is asked of somebody else is not this person's to answer.
    await locked.getByRole("link", { name: "Start another" }).click();
    await locked.getByLabel("Name").fill("clerk");
    await locked.getByRole("button", { name: "Start" }).click();
    await locked.getByText("Waiting for somebody else").waitFor();
    assert.equal(await locked.getByText("Let them in?").count(), 0);
    // And one that goes on is stopped, once that is said twice.
    await locked.getByRole("button", { name: "Stop it", exact: true }).click();
    await locked.getByRole("button", { name: "Let it go on" }).click();
    await locked.getByRole("button", { name: "Stop it", exact: true }).click();
    await locked.getByRole("button", { name: "Yes, stop it" }).click();
    await locked.getByText("Stopped", { exact: true }).waitFor();
    await shot(locked, "stopped");

    // Files: chosen in a box, sent whole, and saved from what the run gives.
    await locked.goto(`${base}/papers`);
    await locked.getByLabel("Key").fill(KEY);
    await locked.getByRole("button", { name: "Go on" }).click();
    const choose = (name, all) => locked.getByLabel(name, { exact: true }).setInputFiles(all);
    const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==", "base64");
    await locked.getByRole("button", { name: "Start" }).waitFor();
    await choose("Photo", { name: "big.png", mimeType: "image/png", buffer: Buffer.alloc(12 * 1024 * 1024) });
    await locked.getByRole("button", { name: "Start" }).click();
    await locked.getByRole("alert").getByText("big.png is too large").waitFor();
    await choose("Photo", { name: "not one.png", mimeType: "image/png", buffer: Buffer.from("words") });
    await locked.getByRole("button", { name: "Start" }).click();
    await locked.getByRole("alert").getByText("a picture is wanted").waitFor();
    await choose("Photo", { name: "my photo.png", mimeType: "image/png", buffer: PNG });
    await choose("Papers", [{ name: "a.txt", mimeType: "text/plain", buffer: Buffer.from("first") }, { name: "b.txt", mimeType: "text/plain", buffer: Buffer.from("second") }]);
    await shot(locked, "files");
    await locked.getByRole("button", { name: "Start" }).click();
    await locked.getByRole("heading", { name: "The signed page?" }).waitFor();
    const seen = () => locked.waitForFunction(() => { const i = document.querySelector("img.given"); return i && i.complete && i.naturalWidth === 1; });
    await seen();
    await choose("Your answer", { name: "signed.pdf", mimeType: "application/pdf", buffer: Buffer.from("%PDF-1.4 signed") });
    await locked.getByRole("button", { name: "Send" }).click();
    await locked.getByText("Done", { exact: true }).waitFor();
    await seen();
    await shot(locked, "given");
    assert.equal(await locked.getByRole("button", { name: /^Save / }).count(), 4);
    const [saved] = await Promise.all([locked.waitForEvent("download"), locked.getByRole("button", { name: "Save b.txt" }).click()]);
    assert.equal(saved.suggestedFilename(), "b.txt");
    assert.equal(fs.readFileSync(await saved.path(), "utf8"), "second");

    // An answer read while it is written; one that is refused is taken back.
    await locked.goto(`${base}/tells`);
    await locked.getByLabel("Key").fill(KEY);
    await locked.getByRole("button", { name: "Go on" }).click();
    await locked.getByLabel("Of").fill("tides");
    await locked.getByRole("button", { name: "Start" }).click();
    const writing = locked.locator(".writing");
    await writing.getByText("Mo", { exact: true }).waitFor();
    await writing.getByText("Tides", { exact: true }).waitFor();
    await go();
    await writing.getByText("Sun", { exact: true }).waitFor();
    await go();
    await writing.getByText("I do", { exact: true }).waitFor();
    await go();
    await writing.getByText("I do not know").waitFor();
    await go();
    await writing.getByText("The moon <img").waitFor();
    assert.equal(await writing.getByText("I do not know").count(), 0);
    assert.equal(await writing.locator("img").count(), 0);
    await shot(locked, "writing");
    await go();
    await writing.getByText("pulls.").waitFor();
    await go();
    await locked.getByText("Done", { exact: true }).waitFor();
    assert.equal(await writing.locator("*").count(), 0);
    await locked.locator(".result").getByText("pulls.").waitFor();

    // A conversation: each message is a run, which is told whose it is.
    const chat = await open({ viewport: { width: 800, height: 700 } });
    await chat.goto(`${base}/guide?question=${encodeURIComponent("Where to eat?")}`);
    await chat.getByRole("heading", { name: "City guide" }).waitFor();
    const say = chat.getByLabel("Question", { exact: true }), answers = chat.locator(".talk > li .result");
    await chat.getByText("Good morning. Ask me about a town.").waitFor();
    assert.equal(await say.getAttribute("placeholder"), "Your question");
    assert.equal(await chat.locator(".ideas button").count(), 2);
    await shot(chat, "chat-opens");
    assert.equal(await say.inputValue(), "Where to eat?");
    assert.equal(await chat.getByText("Thread").count(), 0);
    await chat.getByText("What you want to know.").waitFor();
    await say.press("Enter");
    await chat.getByText("Where to eat? in Lyon, after: ", { exact: true }).waitFor();
    assert.equal(await say.inputValue(), "");
    assert.equal(await say.evaluate((e) => e === document.activeElement), true);
    await chat.getByText("More").click();
    await chat.getByLabel("Place").fill("Nice");
    await chat.getByLabel("Map").setInputFiles({ name: "m.txt", mimeType: "text/plain", buffer: Buffer.from("x") });
    await say.fill(`one\ntwo ${HOSTILE}`);
    await chat.getByRole("button", { name: "Send" }).click();
    await chat.getByText("in Nice with a map, after: Where to eat?").waitFor();
    assert.equal(await chat.locator(".mine").nth(1).textContent(), `You: one\ntwo ${HOSTILE}`);
    assert.equal(await chat.locator(".talk img").count(), 0);
    // A question of the run is answered where it stands; the file went once.
    await say.fill("ask");
    await say.press("Enter");
    await chat.getByRole("heading", { name: "Which street?" }).waitFor();
    assert.equal(await chat.getByRole("button", { name: "Send" }).last().isDisabled(), true);
    await shot(chat, "chat-asks");
    // Loaded again meanwhile, it is the same conversation.
    await chat.reload();
    await chat.getByLabel("Your answer").fill("Rue Neuve");
    await chat.locator(".ask").getByRole("button", { name: "Send" }).click();
    await chat.getByText("Then Rue Neuve").waitFor();
    assert.equal(await answers.count(), 3);
    // What failed says why, and can be said again.
    await say.fill("fail");
    await say.press("Enter");
    await chat.getByText("We do not speak of that.").waitFor();
    assert.equal(await say.inputValue(), "fail");
    await say.fill("And then?");
    await say.press("Enter");
    await chat.getByText("And then? in Lyon, after: Where to eat?, one").waitFor();
    assert.equal(await chat.evaluate(() => innerHeight + scrollY >= document.documentElement.scrollHeight - 2), true, "the end is in view");
    await shot(chat, "chat");
    // Another conversation knows nothing of this one.
    await chat.getByRole("link", { name: "New conversation" }).click();
    await chat.locator(".mine").first().waitFor({ state: "detached" });
    assert.equal(await say.inputValue(), "");
    await say.fill("Hello");
    await say.press("Enter");
    await chat.getByText("Hello in Lyon, after: ", { exact: true }).waitFor();
    assert.equal(await answers.count(), 1);
    // One of the messages the page offers to begin with.
    assert.equal(await chat.locator(".ideas").isVisible(), false);
    await chat.getByRole("link", { name: "New conversation" }).click();
    await chat.getByRole("button", { name: "Where to sleep?" }).click();
    await chat.getByText("Where to sleep? in Lyon, after: ", { exact: true }).waitFor();
    assert.equal(await chat.locator(".ideas").isVisible(), false);
    // One that takes what was said is given it, and not what failed.
    await chat.goto(`${base}/echo`);
    const more = chat.getByLabel("Said", { exact: true });
    for (const [i, t] of ["a", "b"].entries()) { await more.fill(t); await more.press("Enter"); await answers.nth(i).waitFor(); }
    assert.equal(await answers.nth(1).innerText(), "[user: a / assistant: [] a] b");
    const small = await open({ viewport: { width: 340, height: 600 }, colorScheme: "dark" });
    await small.goto(`${base}/guide`);
    for (const t of ["Tell me of the old town and what there is to see on a rainy day", "And for children?"]) { await small.getByLabel("Question", { exact: true }).fill(t); await small.getByLabel("Question", { exact: true }).press("Enter"); await small.getByText(`${t} in Lyon`).waitFor(); }
    assert.equal(await small.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true, "wider than a phone");
    await shot(small, "chat-phone");

    const next = await locked.context().newPage();
    await next.goto(`${base}/hello`);
    await next.getByRole("heading", { name: "This page asks for a key" }).waitFor();
    assert.deepEqual(wrong, []);
  } catch (e) {
    for (const c of browser.contexts()) for (const p of c.pages()) console.error((await p.locator("body").innerText()).slice(-1200), await shot(p, "wrong") || "");
    throw e;
  } finally {
    await browser.close();
    server.kill();
    model.close();
    model.closeAllConnections();
    fs.rmSync(folder, { recursive: true, force: true });
  }
}
main().then(() => console.log("the form does what it says"), (e) => { console.error(e); process.exit(1); });
