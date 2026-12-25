// The page's sums, held to the same cases as the server's.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import * as m from "../web/js/money.js";

const cases = JSON.parse(readFileSync(new URL("../../core/tests/split.json", import.meta.url), "utf8"));

test("the same sums as the server", () => {
  for (const c of cases.allocate) assert.deepEqual(m.allocate(c.total, c.weights), c.parts);
  for (const c of cases.convert) assert.equal(m.convert(c.amount, c.rate, c.from, c.to), c.is);
  for (const c of cases.split) assert.deepEqual(m.parts(c.split, c.amount, c.total ?? c.amount, c.order), c.parts);
  const pay = (net) => m.settle(net).map((p) => [p.from, p.to, p.amount]);
  for (const c of cases.settle) assert.deepEqual(pay(c.net), c.pay);
});

test("amounts as people type them", () => {
  const typed = [
    [
      "HKD",
      { 12: 1200, 12.5: 1250, "1,234.50": 123450, "1,234": 123400, 0.125: 13, "1 234.5": 123450, "12.": 1200, 19.99: 1999, 1.15: 115 },
    ],
    ["EUR", { "12,5": 1250, ",5": 50, "1.234,50": 123450, 1.234: 123400 }],
    ["JPY", { "1,234,567": 1234567, 3200: 3200 }],
    ["KWD", { 1.234: 1234 }],
  ];
  for (const [ccy, all] of typed)
    for (const [text, minor] of Object.entries(all)) assert.equal(m.toMinor(text, ccy), minor, `${text} ${ccy}`);
  for (const text of ["", ".", "abc", "-5", "1e5"]) assert.ok(Number.isNaN(m.toMinor(text, "HKD")), text);
});

test("settling up brings everyone to zero in few payments", () => {
  for (let i = 0; i < 2000; i++) {
    const n = 2 + (i % 9);
    const net = {};
    let sum = 0;
    for (let k = 1; k < n; k++) sum += net["m" + k] = Math.round((Math.random() - 0.5) * 1e6);
    net.m0 = -sum;
    const pay = m.settle(net);
    assert.ok(pay.length < n);
    for (const p of pay) {
      assert.ok(p.amount > 0);
      net[p.from] += p.amount;
      net[p.to] -= p.amount;
    }
    assert.ok(Object.values(net).every((v) => v === 0));
  }
});
