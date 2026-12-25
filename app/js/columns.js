// What a group spent over time, and the scale to draw it on.

import { list, spent } from "./state.js";

const padded = (n, size = 2) => String(n).padStart(size, "0");
function nextColumn(key) {
  if (key.length === 10) return new Date(Date.parse(key) + 864e5).toISOString().slice(0, 10);
  const [y, m] = key.split("-").map(Number);
  return m === 12 ? `${padded(y + 1, 4)}-01` : `${padded(y, 4)}-${padded(m + 1)}`;
}

// [{ key, all: [entry...], total, part }...] without gaps, the oldest first. The key
// is "2026-12", or "2026-12-25" when everything happened within a month.
export function columns(g) {
  const all = list(g)
    .filter((e) => e.kind !== "payment")
    .sort((a, b) => (a.date < b.date ? -1 : 1));
  if (!all.length) return [];
  const [first, last] = [all[0].date, all.at(-1).date];
  const isShort = Date.parse(last) - Date.parse(first) < 31 * 864e5;
  const cut = (day) => (isShort ? day : day.slice(0, 7));
  const by = new Map();
  for (let key = cut(first); key <= cut(last); key = nextColumn(key)) by.set(key, []);
  for (const e of all) by.get(cut(e.date)).push(e);
  return [...by].map(([key, all]) => ({ key, all, ...spent(all.map((e) => [g, e])) }));
}

// Round numbers for the padded lines over the ground: 5K and 10K for a highest of 8,300.
export function levels(highest) {
  const half = Math.max(highest, 1) / 2;
  const unit = 10 ** Math.floor(Math.log10(half));
  const step = [1, 1.5, 2, 2.5, 3, 4, 5, 6, 8, 10].find((n) => n * unit >= half) * unit;
  return [step, 2 * step];
}
