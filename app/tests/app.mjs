// The app from the first group to the last goodbye: two people, three devices,
// a tunnel without a connection. What it needs is in browser.mjs.
//
//   node --test app/tests/app.mjs
import test, { after } from "node:test";
import assert from "node:assert/strict";
import { invite, open, stop, wrong } from "./browser.mjs";

after(stop);
const mine = invite("Ann");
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
async function currency(page, typed) {
  await page
    .locator("#sheet")
    .getByRole("button", { name: /^Currency: / })
    .click();
  await page.keyboard.type(typed);
  await page.keyboard.press("Enter");
  await page.locator(".over").waitFor({ state: "detached" });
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
  await currency(ann, "hong kong");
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

step("the list of currencies has a search, and leaves the form as it was", async () => {
  const code = () => ann.locator("#sheet .ccy").innerText();
  const list = ann.locator(".over");
  const rows = () => list.locator(".row").allInnerTexts();
  await tap(ann, "Add expense");
  await ann.getByLabel("Amount", { exact: true }).fill("12");
  await ann.getByLabel("Title").fill("Tram");
  assert.match(await code(), /^HKD/);
  await ann.locator("#sheet .ccy").click();
  assert.equal(await ann.evaluate(() => document.activeElement.ariaLabel), "Find a currency", "ready to type");
  assert.match((await rows())[0], /^HKD\s+Hong Kong Dollar\s+✓$/, "the one it is now comes first");
  await ann.keyboard.type("zzz");
  assert.deepEqual(await rows(), []);
  await list.getByText("No currency like that.").waitFor();
  await ann.keyboard.press("Enter");
  assert.equal(await list.count(), 1, "there is nothing to take");
  await ann.goBack();
  await list.waitFor({ state: "detached" });
  assert.match(await code(), /^HKD/);
  await ann.locator("#sheet .ccy").click();
  await list.getByLabel("Find a currency").fill("yen");
  await list.getByRole("button", { name: /^JPY/ }).click();
  await list.waitFor({ state: "detached" });
  assert.match(await code(), /^JPY/);
  assert.equal(await ann.getByLabel("Amount", { exact: true }).inputValue(), "12");
  assert.equal(await ann.getByLabel("Title").inputValue(), "Tram");
  await ann.keyboard.press("Escape");
  await isShut(ann);
});

step("what the bank charged counts, to the cent", async () => {
  await add(ann, "10000", "Sake", async () => {
    await currency(ann, "japan");
    await ann.locator("#charged").fill("512.34");
  });
  await allSent(ann);
  const sake = Object.values((await group(ann)).entries).find((e) => e.title === "Sake");
  assert.deepEqual([sake.total, sake.rate_src], [51234, "manual"]);
});

step("the rent comes back by itself", async () => {
  await tap(ann, /Rent/);
  await ann.getByLabel("Repeat").selectOption("month");
  const next = await ann.locator("dialog").getByText("It adds itself again").innerText();
  assert.match(next, /Next: \w+, \d+ \w+/);
  await submit(ann);
  await isShut(ann);
  await says(ann, /You paid · every month/);
  await allSent(ann);
  const rent = Object.values((await group(ann)).entries).find((e) => e.title === "Rent");
  assert.equal(rent.repeat.on, Number(rent.date.slice(8)));
  // another change leaves it as it is
  await tap(ann, /Rent/);
  await ann.getByLabel("Title").fill("Rent and heating");
  await submit(ann);
  await isShut(ann);
  await allSent(ann);
  assert.deepEqual((await group(ann)).entries[rent.id].repeat, rent.repeat);
  await tap(ann, /Rent/);
  await ann.getByLabel("Repeat").selectOption("");
  await ann.getByLabel("Title").fill("Rent");
  await submit(ann);
  await isShut(ann);
  await until("it doesn't come back any more", ann, (g) => !g.entries[rent.id].wait && !g.entries[rent.id].repeat);
});

step("the search answers with every key, and back leaves it", async () => {
  const inDollars = () => currency(ann, "hkd");
  for (let i = 0; i < 8; i++) await add(ann, String(40 + i), "Café No " + i, inDollars);
  await tap(ann, "Search");
  assert.equal(await ann.evaluate(() => document.activeElement.id), "find", "ready to type");
  await ann.keyboard.type("cafe 45");
  assert.equal(await ann.locator("#app .row").count(), 1);
  assert.match(await ann.locator("h2").first().innerText(), /1 found\s+HK\$45\.00, your part HK\$30\.49/);
  await tap(ann, /Café No 5/);
  await ann.getByLabel("Amount", { exact: true }).fill("55");
  await submit(ann);
  await isShut(ann);
  await says(ann, "Nothing matches.");
  await ann.locator("#find").fill("bo");
  assert.ok((await ann.locator("#app .row").count()) > 1, "what Bo paid");
  await ann.reload();
  await ann.locator("#find").fill("museum");
  await says(ann, "Museum");
  await tap(ann, "Back");
  await says(ann, "Add expense");
  await tap(ann, "All groups");
  await tap(ann, "Search");
  await ann.locator("#find").fill("taxi");
  await says(ann, /Taxi/);
  await ann.goBack();
  await tap(ann, /Our flat/);
});

step("what each day came to", async () => {
  await tap(ann, "Spending");
  await says(ann, /^Since \d/);
  const values = async () => (await ann.locator("#app .field").allInnerTexts()).map((t) => t.replace(/\s+/g, " "));
  const all = await values();
  assert.match(all[0], /^The group HK\$/);
  const rent = Object.values((await group(ann)).entries).find((e) => e.title === "Rent");
  // everything so far is of one day, which draws nothing to compare
  assert.equal(await ann.locator(".chart").count(), 0);
  await tap(ann, /Rent/);
  await ann.getByLabel("Date").fill("2025-12-25");
  await submit(ann);
  await isShut(ann);
  assert.ok((await ann.locator(".chart button").count()) >= 12, "a year at a time");
  while (!(await ann.getByRole("button", { name: /^December 2025/ }).count())) await tap(ann, "Earlier");
  await tap(ann, /^December 2025/);
  assert.deepEqual(await values(), ["The group HK$18,700.00", "Your part HK$12,669.25"]);
  assert.equal(await ann.locator("#app .row").count(), 1);
  // the same one again shows all of them
  await tap(ann, /^December 2025/);
  assert.deepEqual(await values(), all);
  await tap(ann, /Rent/);
  await ann.getByLabel("Date").fill(rent.date);
  await submit(ann);
  await isShut(ann);
  await allSent(ann);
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
  await desk.keyboard.press("/");
  await desk.keyboard.type("museum");
  await desk.locator("main").getByText("1 found").waitFor();
  assert.equal(await desk.locator("aside .row").count(), 1, "the groups stay beside it");
  await desk.context().close();
});

step("leaving asks first", async () => {
  await tap(bo, "Group settings");
  await tap(bo, "Leave the group");
  await tap(bo, "Tap again to leave");
  await says(bo, "No groups yet");
});

step("nothing went wrong in the app", () => assert.deepEqual(wrong, []));
