// Finding expenses. They are all on this device, so there is an answer with every key.

import { EVERY, plain, title } from "./look.js";

// "Café Nero, HK$1,250" is cafe, nero, hk and 1,250
const words = (s) =>
  s
    .normalize("NFD")
    .replace(/[\p{M}'’]/gu, "")
    .toLowerCase()
    .match(/\p{N}+([.,-]\p{N}+)*|[\p{L}\p{N}]+/gu) || [];

const months = {};
function monthName(day) {
  const m = day.slice(5, 7);
  return (months[m] ||= new Date(2000, m - 1, 1).toLocaleDateString(undefined, { month: "long" }));
}

// What an entry says. One that changes is a new object, so this is never old.
const texts = new WeakMap();
function textOf(g, e) {
  if (!texts.has(e)) {
    const kind = e.kind === "expense" ? "" : e.kind;
    const foreign = e.currency === g.currency ? [] : [e.currency, plain(e.total, g.currency)];
    const all = [title(e), e.note, kind, plain(e.amount, e.currency), ...foreign, monthName(e.date), EVERY[e.repeat?.every]];
    texts.set(e, " " + words(all.join(" ")).join(" "));
  }
  return texts.get(e);
}

// Read them all while nobody waits, so that the first key is as fast as the others.
export const readAll = (all) => all.forEach(([g, e]) => textOf(g, e));

// finder(g, "rent december") tells whether an entry of g has every word, in any
// order. A name is whoever paid or was paid back. Null when nothing is asked.
export function finder(g, query) {
  const tests = words(query).map((w) => {
    const who = new Set(g.members.filter((m) => words(m.name).join(" ").includes(w)).map((m) => m.id));
    // 1,250 is typed for 1250 and 12,5 for 12.5; and 20 isn't in 120, nor in the year
    const isNumber = /^\p{N}/u.test(w);
    const ways = isNumber ? [w, w.replaceAll(",", ""), w.replaceAll(",", ".")].map((x) => " " + x) : [w];
    const isDay = /^(19|20)\d\d(-\d+)*$/.test(w);
    return (e) =>
      ways.some((x) => textOf(g, e).includes(x)) ||
      who.has(e.by) ||
      (e.kind === "payment" && who.has(Object.keys(e.owed)[0])) ||
      (isDay && e.date.startsWith(w));
  });
  return tests.length ? (e) => tests.every((has) => has(e)) : null;
}
