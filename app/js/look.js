// Small pieces every page is made of: elements, icons, money and days as text.

import { digits } from "./money.js";
import { name } from "./state.js";

export const $ = (s) => document.querySelector(s);

// h("button.go.wide", { onclick }, "Save"): kids may be nested, and false or null
export function h(tag, props, ...kids) {
  const [type, ...cls] = tag.split(".");
  const el = document.createElement(type || "div");
  if (cls.length) el.className = cls.join(" ");
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (k === "value") el.value = v;
    else if (k === "css") Object.assign(el.style, v);
    else el.setAttribute(k, v === true ? "" : v);
  }
  const there = kids.flat(9).filter((k) => k != null && k !== false);
  el.append(...there.map((k) => (k.nodeType ? k : String(k))));
  return el;
}

const PATHS = {
  back: "M15 5l-7 7 7 7",
  next: "M9 5l7 7-7 7",
  close: "M6 6l12 12M18 6L6 18",
  more: "M5 12h.01M12 12h.01M19 12h.01",
  share: "M12 15V4M8 7.5L12 3.5l4 4M6 11H5v9h14v-9h-1",
  plus: "M12 5v14M5 12h14",
  find: "M11 18a7 7 0 100-14 7 7 0 000 14zM20.5 20.5L16 16",
  me: "M12 12a4 4 0 100-8 4 4 0 000 8zM4.5 20a7.5 7.5 0 0115 0",
};

export function svg(name, attributes) {
  const make = (tag, all) => {
    const el = document.createElementNS("http://www.w3.org/2000/svg", tag);
    for (const [k, v] of Object.entries(all)) el.setAttribute(k, v);
    return el;
  };
  const s = make("svg", { viewBox: "0 0 24 24", ...attributes });
  s.append(make("path", { d: PATHS[name] }));
  return s;
}

export const icon = (name, label, onclick) => h("button.icon", { "aria-label": label, title: label, onclick, type: "button" }, svg(name));

// the one large button at the bottom of a page
export function addButton(text, onclick) {
  const plus = { width: 20, height: 20, fill: "none", stroke: "currentColor", "stroke-width": 2.6, "stroke-linecap": "round" };
  return h("div.add", {}, h("button.go", { onclick }, svg("plus", plus), text));
}

// one of a few, side by side: choice([["a", "Text"], ...], "a", k => ...)
export function choice(options, chosen, set) {
  const one = ([k, text]) => h("button", { type: "button", "aria-pressed": String(k === chosen), onclick: () => set(k) }, text);
  return h("div.seg", { role: "group" }, options.map(one));
}

export const field = (label, ...kids) => h("div.field", {}, h("span", {}, label), kids);
export const line = (...kids) => h("div.field.left", {}, kids);
export const card = (...kids) => h("div.card", {}, kids);
export const label = (...kids) => h("div.lab", {}, kids);
export const note = (...kids) => h("p.note", {}, kids);
export const link = (text, onclick) => h("button.link", { type: "button", onclick }, text);

// ---- money --------------------------------------------------------------------

const formats = {};
function format(ccy) {
  const cents = { minimumFractionDigits: digits(ccy), maximumFractionDigits: digits(ccy) };
  try {
    return (formats[ccy] ||= new Intl.NumberFormat(undefined, { style: "currency", currency: ccy, ...cents }));
  } catch {
    // a code this browser has never heard of
    const text = (v) => v.toFixed(digits(ccy));
    const formatToParts = (v) => [
      { type: "currency", value: ccy },
      { type: "integer", value: text(v) },
    ];
    return (formats[ccy] = { format: (v) => ccy + " " + text(v), formatToParts });
  }
}

export const money = (v, ccy) => format(ccy).format(Math.abs(v) / 10 ** digits(ccy));
export const signed = (v, ccy) => (v > 0 ? "+" : v < 0 ? "−" : "") + money(v, ccy);
// the number alone, to edit
export const plain = (v, ccy) => (v / 10 ** digits(ccy)).toFixed(digits(ccy)).replace(/\.0+$/, "");
export const tone = (v) => (v > 0 ? "pos" : v < 0 ? "neg" : "mute");

// large, with its currency and cents smaller
export function big(v, ccy) {
  const el = h("strong");
  let cents = false;
  for (const p of format(ccy).formatToParts(Math.abs(v) / 10 ** digits(ccy))) {
    if (p.type === "decimal") cents = true;
    if (p.type === "currency") el.append(h("small", {}, p.value));
    else if (p.type !== "literal") el.append(cents ? h("i", {}, p.value) : p.value);
  }
  return el;
}

// ---- days ---------------------------------------------------------------------

export const iso = (d) => new Date(d - d.getTimezoneOffset() * 60000).toISOString().slice(0, 10);

// making one of these takes longer than using it a hundred times
const written = { weekday: "short", day: "numeric", month: "long" };
const thisYear = new Intl.DateTimeFormat(undefined, written);
const otherYear = new Intl.DateTimeFormat(undefined, { ...written, year: "numeric" });

export function dayName(day) {
  const now = new Date();
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (day === iso(now)) return "Today";
  if (day === iso(yesterday)) return "Yesterday";
  const d = new Date(day + "T12:00:00");
  return (d.getFullYear() === now.getFullYear() ? thisYear : otherYear).format(d);
}

// ---- faces ---------------------------------------------------------------------

const COLORS = ["#3a6ea5", "#b4562f", "#5f7d2e", "#8a4f9e", "#0f7f86", "#a8485f", "#7a6a1f", "#4b5bb5"];

// the i-th person's first letter, in their colour
export function letter(i, name, small) {
  const first = [...name.trim()][0]?.toUpperCase() || "?";
  return h("span.dot" + (small ? ".s" : ""), { css: { background: COLORS[Math.max(0, i) % COLORS.length] }, "aria-hidden": "true" }, first);
}

export function dot(g, m, small) {
  const i = g.members.findIndex((x) => x.id === m);
  return letter(i, name(g, m), small);
}

// the first that fits a title wins
const EMOJI = [
  [/rent|landlord|flat|apartment|deposit/i, "🏠"],
  [/grocer|supermarket|market|parknshop|wellcome|lidl|aldi|rewe|esselunga|conad/i, "🛒"],
  [/coffee|café|cafe|latte|espresso|breakfast/i, "☕"],
  [/pizza/i, "🍕"],
  [/ramen|noodle|pho\b/i, "🍜"],
  [/sushi|omakase/i, "🍣"],
  [/dim ?sum|dumpling/i, "🥟"],
  [/burger/i, "🍔"],
  [/ice ?cream|gelato/i, "🍦"],
  [/cake|dessert|birthday/i, "🎂"],
  [/dinner|lunch|restaurant|food|brunch|bbq|hot ?pot|dining/i, "🍽️"],
  [/wine/i, "🍷"],
  [/\bsake\b|soju/i, "🍶"],
  [/beer|bar\b|pub\b|drink|cocktail|party/i, "🍻"],
  [/taxi|uber|cab\b|didi|grab|bolt/i, "🚕"],
  [/flight|plane|airline|cathay|ryanair|airport/i, "✈️"],
  [/train|mtr|metro|subway|octopus|rail/i, "🚆"],
  [/bus\b|coach/i, "🚌"],
  [/ferry|boat|cruise/i, "⛴️"],
  [/fuel|petrol|gas station|benzina/i, "⛽"],
  [/car\b|parking|toll/i, "🚗"],
  [/hotel|airbnb|hostel|booking|resort/i, "🏨"],
  [/electric|power|clp\b/i, "💡"],
  [/water/i, "🚰"],
  [/gas\b/i, "🔥"],
  [/internet|wifi|phone|mobile|sim\b/i, "📶"],
  [/netflix|spotify|subscription|disney/i, "📺"],
  [/movie|cinema|film/i, "🎬"],
  [/concert|music|ticket|museum|tour/i, "🎟️"],
  [/gift|present/i, "🎁"],
  [/doctor|pharmacy|medicine|dentist|hospital/i, "💊"],
  [/gym|sport|climb|tennis|padel/i, "🏃"],
  [/ski|snow/i, "⛷️"],
  [/beach|swim|pool/i, "🏖️"],
  [/hike|trail|camp/i, "🥾"],
  [/cloth|shoe|shirt|uniqlo|zara/i, "👕"],
  [/ikea|furniture|sofa|bed\b|vacuum|lamp|home/i, "🛋️"],
  [/clean|laundry|soap/i, "🧺"],
  [/cat\b|dog\b|\bpet|vet\b/i, "🐾"],
  [/insurance|visa|tax|fee/i, "🧾"],
];
const KINDS = { payment: "🤝", income: "💰", expense: "💳" };
const GROUPS = [
  [/flat|home|house|casa|apartment/i, "🏠"],
  [/trip|travel|holiday|weekend|japan|italy|bali|thai|20\d\d/i, "✈️"],
  [/couple|love|us\b/i, "💛"],
];
const fits = (all, text) => all.find(([r]) => r.test(text))?.[1];

export function face(e) {
  if (e.kind === "payment") return KINDS.payment;
  return e.title.match(/^\p{Extended_Pictographic}/u)?.[0] || fits(EMOJI, e.title) || KINDS[e.kind];
}

export const ownFace = (g) => g.name.match(/\p{Extended_Pictographic}/u)?.[0];
export const groupFace = (g) => g.emoji || ownFace(g) || fits(GROUPS, g.name) || "👥";

// how often an entry comes back
export const EVERY = { week: "every week", fortnight: "every 2 weeks", month: "every month", year: "every year" };

// an entry's title without the emoji it starts with, which is shown as its face
export function title(e) {
  const text = e.title.replace(/^\p{Extended_Pictographic}\ufe0f?\s*/u, "") || e.title;
  return text || { payment: "Payment", income: "Money in", expense: "Expense" }[e.kind];
}
