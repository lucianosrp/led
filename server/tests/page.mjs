// The page in a real browser, against a real server with a throwaway ledger:
// two people, three devices, a tunnel without a connection.
//
//   cargo build -p led-server && npm install --no-save playwright-core@1
//   node --test server/tests/page.mjs
//
// Uses the Chrome that is installed; CHROME=/path/to/one uses another.
import test, { after } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";

const { chromium } = createRequire(import.meta.url)("playwright-core");
const program = process.env.LED_SERVER || fileURLToPath(new URL("../../target/debug/led-server", import.meta.url));
const home = `http://127.0.0.1:${20000 + (process.pid % 20000)}`;
const data = mkdtempSync(`${tmpdir()}/led-page-`);
const server = spawn(program, ["serve", "--bind", home.slice(7), "--data", data], {
  stdio: "ignore",
  env: { ...process.env, LED_URL: home },
});
const chrome = process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: "chrome" };
const browser = await chromium.launch({ ...chrome, args: ["--no-proxy-server"] });
after(async () => {
  await browser.close();
  server.kill();
  rmSync(data, { recursive: true });
});
for (let i = 0; !(await fetch(home + "/healthz").catch(() => null))?.ok; i++) {
  assert.ok(i < 50, "the server doesn't start");
  await new Promise((r) => setTimeout(r, 100));
}
const mine = execFileSync(program, ["invite", "Ann", "--data", data], { encoding: "utf8", env: { ...process.env, LED_URL: home } }).match(
  /\/u\/[\w-]{22}/,
)[0];

const wrong = [];
const phone = { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, locale: "en-HK", timezoneId: "Asia/Hong_Kong" };
async function open(path, options) {
  const page = await (await browser.newContext({ ...phone, ...options })).newPage();
  page.setDefaultTimeout(6000);
  page.on("pageerror", (e) => wrong.push(String(e)));
  await page.goto(home + path);
  return page;
}
const tap = (page, name) => page.getByRole("button", { name }).first().click();
const saved = (page) => page.evaluate(() => JSON.parse(localStorage.led));
const group = async (page) => Object.values((await saved(page)).groups)[0];
const says = (page, text) => page.locator("#app").getByText(text).first().waitFor();
const hero = async (page) => (await page.locator(".hero").first().innerText()).replace(/\s+/g, " ");
const submit = (page) => page.locator("dialog button[type=submit]").click();
const isShut = (page) => page.locator("dialog").waitFor({ state: "hidden" });
async function until(what, page, check) {
  for (let i = 0; !(await check(await group(page))); i++) {
    assert.ok(i < 100, what);
    await page.waitForTimeout(150);
  }
}
const allSent = (page) => until("everything is sent", page, (g) => Object.values(g.entries).every((e) => !e.wait));
async function add(page, amount, title, more) {
  await tap(page, "Add expense");
  await page.getByLabel("Amount", { exact: true }).fill(amount);
  await page.getByLabel("Title").fill(title);
  await more?.();
  await submit(page);
  await isShut(page);
}

// each step goes on where the one before it stopped
let isBroken = false;
const step = (name, run) =>
  test(name, async (t) => {
    if (isBroken) return t.skip("an earlier step failed");
    isBroken = true;
    await run();
    isBroken = false;
  });

const ann = await open(mine);
let bo;

step("a group, with names that are only ever text", async () => {
  await says(ann, "No groups yet");
  assert.equal(new URL(ann.url()).pathname, "/", "the key leaves the address bar");
  await tap(ann, "New group");
  await submit(ann);
  assert.equal(await ann.locator("dialog .why").innerText(), "Give the group a name");
  await ann.getByLabel("Group name").fill("<img src=x onerror=alert(1)>");
  await ann.locator("dialog select").selectOption("HKD");
  await ann.getByLabel("Another person").first().fill("<b>Bo</b>");
  await submit(ann);
  await says(ann, "No expenses yet");
  assert.equal(await ann.locator("#app img[src=x]").count(), 0);
});

step("settings: other names, and the usual split", async () => {
  await tap(ann, "Group settings");
  await ann.getByLabel("Group name").fill("Our flat");
  await ann.getByLabel("Name", { exact: true }).nth(1).fill("Bo");
  await tap(ann, "By shares");
  await ann.getByLabel("Shares for Ann").fill("67.75");
  await ann.locator("dialog .part").nth(1).fill("32.25");
  await submit(ann);
  await isShut(ann);
  await add(ann, "18,700", "Rent");
  assert.match(await hero(ann), /^You get back .*6,030\.75$/);
});

step("the installed app starts at the personal link", async () => {
  const app = await open(mine);
  await tap(app, /Our flat/);
  await says(app, "Rent");
  assert.match(await hero(app), /6,030\.75$/);
  await app.context().close();
});

step("someone joins by the group's link", async () => {
  await until("the group has its link", ann, (g) => g.token);
  bo = await open("/g/" + (await group(ann)).token, { colorScheme: "dark" });
  await tap(bo, /Bo/);
  await says(bo, "Rent");
  assert.match(await hero(bo), /^You owe .*6,030\.75$/);
});

step("without a connection it all goes on, and is sent later", async () => {
  await bo.evaluate(() => navigator.serviceWorker.ready);
  await bo.context().setOffline(true);
  await add(bo, "240", "Groceries");
  await add(bo, "12.50", "Coffee");
  await says(bo, "Offline. 2 to send.");
  await bo.reload();
  await says(bo, "Coffee");
  assert.equal(await bo.locator(".wait").count(), 2, "still there after closing it");
  await bo.context().setOffline(false);
  await bo.evaluate(() => dispatchEvent(new Event("online")));
  await allSent(bo);
  await says(ann, "Groceries");
});

step("change, delete, and take that back", async () => {
  await tap(ann, /Coffee/);
  assert.equal(await ann.getByLabel("Amount", { exact: true }).inputValue(), "12.50");
  await tap(ann, "Delete");
  await isShut(ann);
  assert.equal(await ann.locator("#app").getByText("Coffee").count(), 0);
  await tap(ann, "Undo");
  await says(ann, "Coffee");
});

step("other splits, and what isn't one", async () => {
  await add(ann, "90", "Museum", async () => {
    await tap(ann, "Amounts");
    await ann.getByLabel("Amount for Ann").fill("30");
    assert.match(await ann.locator("[data-left]").innerText(), /60\.00 left$/);
    await submit(ann);
    assert.equal(await ann.locator("dialog .why").innerText(), "The parts don't add up to the amount");
    await ann.getByLabel("Amount for Bo").fill("60");
  });
  await add(ann, "30", "Taxi", async () => {
    await ann.locator("dialog").getByRole("button", { name: "Shares" }).click();
    await ann.getByLabel("Shares for Bo").fill("2");
    await ann.getByLabel("Shares for Ann").fill("1");
  });
  await allSent(ann);
  const g = await group(ann);
  const owed = (title) => Object.values(Object.values(g.entries).find((e) => e.title === title).owed).sort((a, b) => a - b);
  assert.deepEqual(
    [owed("Museum"), owed("Taxi")],
    [
      [3000, 6000],
      [1000, 2000],
    ],
  );
});

step("what the bank charged counts, to the cent", async () => {
  await add(ann, "10000", "Sake", async () => {
    await ann.locator("dialog .ccy select").selectOption("JPY");
    await ann.locator("#charged").fill("512.34");
  });
  await allSent(ann);
  const sake = Object.values((await group(ann)).entries).find((e) => e.title === "Sake");
  assert.deepEqual([sake.total, sake.rate_src], [51234, "manual"]);
});

step("settling up", async () => {
  await tap(ann, "Balances");
  await tap(ann, "Mark paid");
  await submit(ann);
  await isShut(ann);
  assert.match(await hero(ann), /^You're settled/);
  await allSent(ann);
});

step("back closes the form, not the group", async () => {
  await tap(ann, "Add expense");
  await ann.goBack();
  await isShut(ann);
  assert.match(ann.url(), /#\/g\//);
});

step("a desk: both columns, and keys", async () => {
  const desk = await open(mine, { viewport: { width: 1280, height: 800 }, isMobile: false, hasTouch: false });
  await desk.locator("aside .row").first().click();
  await desk.locator("main").getByText("Rent").waitFor();
  await desk.keyboard.press("n");
  await desk.locator("dialog").waitFor();
  await desk.keyboard.press("Escape");
  await isShut(desk);
  await desk.context().close();
});

step("leaving asks first", async () => {
  await tap(bo, "Group settings");
  await tap(bo, "Leave the group");
  await tap(bo, "Tap again to leave");
  await says(bo, "No groups yet");
});

step("nothing went wrong in the page", () => assert.deepEqual(wrong, []));
