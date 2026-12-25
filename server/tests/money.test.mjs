// node --test tests/
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const box = { module: {} };
vm.runInNewContext(readFileSync(new URL("../web/money.js", import.meta.url), "utf8"), box);
const m = box.module.exports;
const cases = JSON.parse(readFileSync(new URL("./split.json", import.meta.url), "utf8"));
const same = (a, b, c) => assert.equal(JSON.stringify(a), JSON.stringify(b), JSON.stringify(c));

test("the same sums as the server", () => {
  for (const c of cases.allocate) same(m.allocate(c.total, c.weights), c.parts, c);
  for (const c of cases.convert) same(m.convert(c.amount, c.rate, c.from, c.to), c.is, c);
  for (const c of cases.split) same(m.parts(c.split, c.amount, c.total ?? c.amount, c.order), c.parts, c);
});

test("amounts as people type them", () => {
  const t = (s, c, want) => assert.equal(m.toMinor(s, c), want, s);
  t("12", "HKD", 1200); t("12.5", "HKD", 1250); t("12,5", "EUR", 1250); t(",5", "EUR", 50);
  t("1,234.50", "HKD", 123450); t("1.234,50", "EUR", 123450); t("1,234", "HKD", 123400); t("1.234", "EUR", 123400);
  t("1,234,567", "JPY", 1234567); t("3200", "JPY", 3200); t("0.125", "HKD", 13); t("1.234", "KWD", 1234); t("1 234.5", "HKD", 123450);
  t("12.", "HKD", 1200); t("19.99", "HKD", 1999); t("1.15", "HKD", 115);
  for (const s of ["", ".", "abc", "-5", "1e5"]) assert.ok(Number.isNaN(m.toMinor(s, "HKD")), s);
});

test("settling up brings everyone to zero in few payments", () => {
  same(m.settle({ a: 0, b: 0 }), []);
  same(m.settle({ a: 50, b: -50 }), [{ from: "b", to: "a", amount: 50 }]);
  assert.equal(m.settle({ a: 30, b: 70, c: -70, d: -30 }).length, 2);
  for (let i = 0; i < 2000; i++) {
    const n = 2 + i % 9, net = {};
    let sum = 0;
    for (let k = 1; k < n; k++) sum += net["m" + k] = Math.round((Math.random() - .5) * 1e6);
    net.m0 = -sum;
    const pay = m.settle(net);
    assert.ok(pay.length < n);
    for (const p of pay) { assert.ok(p.amount > 0); net[p.from] += p.amount; net[p.to] -= p.amount; }
    assert.ok(Object.values(net).every(v => v === 0));
  }
});
