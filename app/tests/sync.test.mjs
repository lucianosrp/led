// What a device does with its queue when the server answers, refuses, or doesn't.
import test from "node:test";
import assert from "node:assert/strict";

const stored = {};
globalThis.localStorage = { getItem: (k) => stored[k] ?? null, setItem: (k, v) => (stored[k] = v) };
// hidden: nothing is asked again by itself
globalThis.document = { hidden: true };

const { nets, on, overall, saved, ui } = await import("../js/state.js");
const { change, rates, sync } = await import("../js/sync.js");

// the server: what it was asked, and what it says next
let asked = [];
let answers = [];
globalThis.fetch = async (path, { body }) => {
  asked.push(body && JSON.parse(body));
  const next = answers.shift() ?? {};
  if (next instanceof Error) throw next;
  const { status = 200, wait, ...v } = next;
  await wait;
  const answer = { key: "k", name: "Ann", groups: [], gone: [], refused: [], ...v };
  return { ok: status < 300, status, json: async () => answer };
};
const said = [];
on.say = (text) => said.push(text);

const kept = () => JSON.parse(stored.led);
const group = (more) => ({
  id: "g",
  name: "Flat",
  emoji: "",
  currency: "HKD",
  usual: null,
  rev: 3,
  me: "a",
  members: [
    { id: "a", name: "Ann" },
    { id: "b", name: "Bo" },
  ],
  entries: {},
  ...more,
});
const tea = (id, amount = 1000) => {
  const split = { mode: "equal", of: { a: 1, b: 1 } };
  return {
    op: "put_entry",
    group: "g",
    entry: { id, kind: "expense", title: "Tea", note: "", amount, currency: "HKD", date: "2026-01-02", by: "a", split },
  };
};
// the same entry, as the server gives it back
const known = (id, amount = 1000) => ({
  ...tea(id, amount).entry,
  total: amount,
  owed: { a: amount / 2, b: amount / 2 },
  added_by: "a",
  added_at: 1,
});

function begin(groups = { g: group() }) {
  asked = [];
  answers = [];
  said.length = 0;
  Object.assign(saved, { key: "k", name: "Ann", groups, queue: [], rates: { EUR: 1, HKD: 9 } });
  Object.assign(ui, { offline: false, out: false });
}

test("a change shows at once, and waits for a connection", async () => {
  begin();
  answers = [new Error("no network")];
  await change(tea("x"));
  assert.ok(ui.offline && saved.groups.g.entries.x.wait);
  assert.deepEqual(nets(saved.groups.g), { a: 500, b: -500 });
  assert.equal(kept().queue.length, 1, "closing the page loses nothing");

  answers = [{ groups: [{ ...group({ rev: 4 }), entries: [known("x")] }] }];
  await sync();
  assert.deepEqual(asked[1], { since: { g: 3 }, ops: [tea("x")] });
  assert.ok(!ui.offline && !saved.groups.g.entries.x.wait);
  assert.equal(kept().queue.length, 0);
});

test("what is typed while an answer is on its way stays on top of it", async () => {
  begin();
  let arrive;
  answers = [{ wait: new Promise((r) => (arrive = r)), groups: [{ ...group({ rev: 4 }), entries: [known("x")] }] }];
  const first = change(tea("x"));
  change(tea("x", 2000), { op: "put_member", group: "g", member: "c", name: "Cy" });
  arrive();
  await first;
  assert.deepEqual(
    asked.map((a) => a.ops.length),
    [1, 2],
  );
  const g = saved.groups.g;
  assert.deepEqual([g.entries.x.amount, g.members.length, g.rev], [2000, 3, 4]);
});

test("a refusal is said, and that group is asked for again", async () => {
  begin();
  answers = [{ refused: [{ i: 0, why: "Too much" }] }, { groups: [{ ...group({ rev: 5, full: true }), entries: [] }] }];
  await change(tea("x"));
  assert.deepEqual([said, asked[1].since, saved.groups.g.entries], [["Too much"], {}, {}]);
});

test("a group that was refused never was", async () => {
  begin({});
  answers = [{ refused: [{ i: 0, why: "That's a lot of groups" }] }];
  await change({ op: "new_group", group: "n", name: "N", emoji: "", currency: "HKD", me: "a", members: [{ id: "a", name: "Ann" }] });
  assert.deepEqual(saved.groups, {});
});

test("someone the server doesn't know is asked for their link, once, and keeps their changes", async () => {
  begin();
  answers = [{ status: 401 }];
  await change(tea("x"));
  assert.deepEqual([ui.out, asked.length, saved.queue.length], [true, 1, 1]);
});

test("many changes go in several requests", async () => {
  begin();
  saved.queue = Array.from({ length: 450 }, (_, i) => tea("x" + i));
  await sync();
  assert.deepEqual(
    asked.map((a) => a.ops.length),
    [200, 200, 50],
  );
});

test("someone who is gone already can be removed again", async () => {
  begin();
  answers = [new Error("no network"), {}];
  await change(
    { op: "del_member", group: "g", member: "zz" },
    { op: "something_new", group: "g" },
    { op: "put_entry", group: "other", entry: {} },
  );
  assert.equal(saved.queue.length, 3);
  await sync();
  assert.deepEqual([ui.offline, saved.queue.length], [false, 0]);
});

test("the total over all groups waits for the rates it needs, then shows", async () => {
  const entries = (by) => ({ x: { ...known("x"), by } });
  begin({
    g: group({ entries: entries("a") }),
    h: group({ id: "h", entries: entries("a") }),
    i: group({ id: "i", currency: "EUR", entries: entries("b") }),
  });
  const groups = Object.values(saved.groups);
  Object.assign(saved, { rates: null, ratesAt: 0 });
  assert.equal(overall(groups).sum, null, "500 + 500 less an unknown amount isn't 1000");
  const { draw } = on;
  let sum;
  on.draw = () => (sum = overall(groups).sum);
  answers = [{ EUR: 1, HKD: 9 }];
  await rates();
  on.draw = draw;
  assert.equal(sum, 1000 - 4500);
});
