// What this device knows, and the sums that follow from it.

import { convert, parts } from "./money.js";

const STORE = "led";

function read() {
  try {
    return JSON.parse(localStorage.getItem(STORE)) || {};
  } catch {
    return {};
  }
}

// kept on the device: who I am, my groups, what still has to be sent
export const saved = Object.assign({ key: null, name: "", groups: {}, queue: [], rates: null, ratesAt: 0, recent: [], hint: 0 }, read());

// gone when the page closes. `out`: the server doesn't know this device (any more)
export const ui = {
  started: false,
  offline: false,
  out: false,
  joining: null,
  find: "",
  found: 0,
  shown: 120,
  column: null,
  back: 0,
  largest: 10,
};

// what the page does when something changed, and to say something
export const on = { draw() {}, say() {} };

export function keep() {
  try {
    localStorage.setItem(STORE, JSON.stringify(saved));
  } catch {
    on.say("This device is out of space");
  }
}

// Become this person: nothing of whoever was here before stays.
export const become = (key) => Object.assign(saved, { key, name: "", groups: {}, queue: [] });

export function id() {
  const abc = "abcdefghijkmnpqrstuvwxyz23456789";
  return [...crypto.getRandomValues(new Uint8Array(14))].map((b) => abc[b & 31]).join("");
}

export const name = (g, m) => g.members.find((x) => x.id === m)?.name || "Someone";
export const you = (g, m) => (m === g.me ? "You" : name(g, m));
export const here = (g) => g.members.filter((m) => !m.gone);
export const list = (g) => Object.values(g.entries);

// what an entry does to each one's balance
export function effect(e) {
  const sign = e.kind === "income" ? -1 : 1;
  const out = {};
  for (const [m, v] of Object.entries(e.owed)) out[m] = -sign * v;
  out[e.by] = (out[e.by] || 0) + sign * e.total;
  return out;
}

export function nets(g) {
  const n = Object.fromEntries(g.members.map((m) => [m.id, 0]));
  for (const e of list(g)) for (const [m, v] of Object.entries(effect(e))) n[m] = (n[m] || 0) + v;
  return n;
}

// What these came to, and my part of it: [group, entry] pairs. Paying each other
// back isn't spending.
export function spent(all) {
  let total = 0;
  let part = 0;
  for (const [g, e] of all) {
    if (e.kind === "payment") continue;
    const sign = e.kind === "income" ? -1 : 1;
    total += sign * e.total;
    part += sign * (e.owed[g.me] || 0);
  }
  return { total, part };
}

// how many `to` one `from` is, by the latest rates here; 0 when that isn't known
export const guess = (from, to) => (from === to ? 1 : (saved.rates && saved.rates[to] / saved.rates[from]) || 0);

// My balance over all groups, in the currency most of them use. The sum is null
// while a rate it needs isn't here: leaving a group out would be a wrong total.
export function overall(groups) {
  const count = {};
  for (const g of groups) count[g.currency] = (count[g.currency] || 0) + 1;
  const currency = Object.keys(count).sort((a, b) => count[b] - count[a])[0];
  let sum = 0;
  let isAbout = false;
  for (const g of groups) {
    const v = nets(g)[g.me] || 0;
    if (!v) continue;
    const rate = guess(g.currency, currency);
    if (!rate) return { sum: null, currency, isAbout: false };
    if (g.currency !== currency) isAbout = true;
    sum += convert(Math.abs(v), rate, g.currency, currency) * Math.sign(v);
  }
  return { sum, currency, isAbout };
}

// What the server will make of an entry, until it says so itself.
export function price(g, e) {
  if (e.currency === g.currency) Object.assign(e, { rate: 1, rate_src: "same" });
  else if (e.rate_src !== "manual") e.rate = guess(e.currency, g.currency);
  e.total = convert(e.amount, e.rate, e.currency, g.currency);
  const order = g.members.map((m) => m.id);
  e.owed = Object.fromEntries(parts(e.split, e.amount, e.total, order) || []);
  return e;
}
