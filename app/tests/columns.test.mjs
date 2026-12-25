// What a group spent over time.
import test from "node:test";
import assert from "node:assert/strict";
import { columns, levels } from "../js/columns.js";

const entry = (date, total, mine, kind = "expense") => ({ kind, date, total, owed: { a: mine, b: total - mine } });
const group = (...entries) => ({ me: "a", entries: { ...entries } });
const short = (g) => columns(g).map((c) => [c.key, c.total, c.part]);

test("a month each, and none is left out", () => {
  const g = group(entry("2026-02-28", 500, 200), entry("2025-12-31", 1000, 600), entry("2026-02-01", 300, 0));
  assert.deepEqual(short(g), [
    ["2025-12", 1000, 600],
    ["2026-01", 0, 0],
    ["2026-02", 800, 200],
  ]);
});

test("a day each for a short trip", () => {
  const g = group(entry("2024-02-28", 500, 200), entry("2024-03-01", 300, 100));
  assert.deepEqual(
    short(g).map(([key]) => key),
    ["2024-02-28", "2024-02-29", "2024-03-01"],
  );
});

test("a year typed wrong is only far away", () => {
  const all = columns(group(entry("0026-12-25", 100, 50), entry("2026-12-25", 300, 100)));
  assert.equal(all.length, 24001);
  assert.deepEqual([all[0].key, all[1].key, all.at(-1).key], ["0026-12", "0027-01", "2026-12"]);
});

test("money in counts against it, and paying back isn't spending", () => {
  const g = group(entry("2026-05-04", 900, 300), entry("2026-05-04", 200, 100, "income"), entry("2026-05-09", 600, 600, "payment"));
  assert.deepEqual(short(g), [["2026-05-04", 700, 200]]);
  assert.deepEqual(columns(group(entry("2026-05-09", 600, 600, "payment"))), []);
});

test("round numbers over the highest", () => {
  assert.deepEqual(levels(8300), [5000, 10000]);
  assert.deepEqual(levels(210000), [150000, 300000]);
  assert.deepEqual(levels(1), [0.5, 1]);
  for (let v = 1; v < 1e9; v = Math.ceil(v * 1.7)) {
    const [half, top] = levels(v);
    assert.ok(top >= v && top <= 2 * Math.max(v, 1) && top === 2 * half, `${v}: ${top}`);
  }
});
