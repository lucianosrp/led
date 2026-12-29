// Finding expenses, and currencies. They are all on this device, so there is an answer with every key.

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

// ---- currencies -----------------------------------------------------------------

// A code starts with its country, except the euro's. And nobody says yuan.
const EURO = "EU AT BE BG CY DE EE ES FI FR GR HR IE IT LT LU LV MT NL PT SI SK".split(" ");
const ALSO = { CNY: "RMB renminbi" };

// These codes with their names in the reader's language, and the words that find
// them: those of the name and the country, here and in English.
export function currencies(codes) {
  const namer = (type) => (language) => {
    try {
      return new Intl.DisplayNames(language, { type });
    } catch {
      // the codes alone, then
    }
  };
  const [money, country] = ["currency", "region"].map((type) => [undefined, "en"].map(namer(type)));
  return codes.map((code) => {
    const places = code === "EUR" ? EURO : [code.slice(0, 2)];
    const all = [...money.map((n) => n?.of(code)), ...country.flatMap((n) => places.map((c) => n?.of(c)))];
    return { code, name: all[0] || code, says: words([code, ALSO[code], ...all].join(" ")) };
  });
}

// The ones that have every word of the query, or the start of it. A code that
// starts like it comes first; the rest stay in their order.
export function findCurrencies(all, query) {
  const asked = words(query);
  const isCode = (c) => c.code.toLowerCase().startsWith(asked.join(""));
  const found = all.filter((c) => asked.every((w) => c.says.some((x) => x.startsWith(w))));
  return found.sort((a, b) => isCode(b) - isCode(a));
}
