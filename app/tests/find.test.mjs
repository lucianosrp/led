// The search, the currencies, and the days of a series.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { nextDay, upcoming } from "../js/days.js";
import { currencies, findCurrencies, finder } from "../js/find.js";

const g = {
  me: "a",
  currency: "HKD",
  members: [
    { id: "a", name: "Ann" },
    { id: "b", name: "Bo Li" },
  ],
};
const entry = (title, amount, date, more) => ({
  kind: "expense",
  title,
  amount,
  total: amount,
  currency: "HKD",
  date,
  by: "a",
  owed: { a: 1 },
  ...more,
});
const all = [
  entry("🏠 Rent", 1870000, "2026-12-01", { repeat: { every: "month", next: "2027-01-01" } }),
  entry("Café Nero", 3250, "2026-11-20", { note: "with Mum" }),
  entry("McDonald's", 12000, "2025-12-31", { by: "b" }),
  entry("東京の寿司", 5800, "2026-04-12", { currency: "JPY", total: 30050 }),
  entry("", 20000, "2026-01-05", { kind: "payment", owed: { b: 20000 } }),
];
const month = (n) => new Date(2000, n - 1, 1).toLocaleDateString(undefined, { month: "long" });
const find = (query) => all.filter(finder(g, query)).map((e) => all.indexOf(e));

test("every word counts, however it is written", () => {
  for (const [query, want] of [
    ["rent", [0]],
    ["RENT 18700", [0]],
    ["18,700", [0]],
    ["18,7", [0]],
    ["18700.00", []],
    ["cafe", [1]],
    ["CAFÉ mum", [1]],
    ["32.5", [1]],
    ["32,50", [1]],
    ["mcdonalds", [2]],
    ["mcdonald's bo", [2]],
    ["寿司", [3]],
    ["5800 jpy", [3]],
    ["300.5", [3]],
    ["bo", [2, 4]],
    ["li payment", [4]],
    [month(12), [0, 2]],
    [`2026 ${month(12)}`, [0]],
    ["2025-12", [2]],
    ["20", [4]],
    ["every month", [0]],
    ["rent cafe", []],
  ])
    assert.deepEqual(find(query), want, query);
});

test("nothing is asked", () => {
  for (const query of ["", "  ", "!?"]) assert.equal(finder(g, query), null);
});

test("a series keeps its day", () => {
  const cases = JSON.parse(readFileSync(new URL("../../core/tests/days.json", import.meta.url), "utf8"));
  for (const [day, every, on, want] of cases) assert.equal(nextDay(day, every, on), want, `${day} ${every} ${on}`);
});

test("the next one isn't in the past", () => {
  assert.equal(upcoming("2026-12-01", "month", "2026-12-26"), "2027-01-01");
  assert.equal(upcoming("2026-08-31", "month", "2026-12-26"), "2026-12-31");
  assert.equal(upcoming("2026-12-19", "week", "2026-12-26"), "2026-12-26", "today is not too late");
  assert.equal(upcoming("2027-02-01", "year", "2026-12-26"), "2028-02-01");
});

test("a currency by its code, its name or its country", () => {
  const known = currencies("USD EUR GBP JPY CNY KRW KPW HKD MOP CHF SEK THB AUD".split(" "));
  const codes = (query) => findCurrencies(known, query).map((c) => c.code);
  for (const [query, want] of [
    ["usd", ["USD"]],
    ["US", ["USD"]],
    ["hk", ["HKD"]],
    ["yen", ["JPY"]],
    ["swi", ["CHF"]],
    ["sw", ["CHF", "SEK"]],
    ["thailand", ["THB"]],
    ["italy", ["EUR"]],
    ["rmb", ["CNY"]],
    ["china", ["CNY", "HKD", "MOP"]],
    ["won south", ["KRW"]],
    // as they were given: the likely one first
    ["won", ["KRW", "KPW"]],
    ["dollar", ["USD", "HKD", "AUD"]],
    // but a code goes before a name
    ["au", ["AUD", "EUR"]],
    ["nothing", []],
  ])
    assert.deepEqual(codes(query), want, query);
});
