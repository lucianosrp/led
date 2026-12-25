// What a group spends: a column for each month, or for each day of a short trip.

import { columns, levels } from "./columns.js";
import { $, card, dayName, field, h, icon, iso, money, signed } from "./look.js";
import { digits } from "./money.js";
import { draw, entryRow } from "./pages.js";
import { spent, ui } from "./state.js";

const A_YEAR = 12;
const LARGEST = 10;

const middayOf = (key) => new Date(key + (key.length === 7 ? "-01" : "") + "T12:00:00");
const dateText = (key, how) => middayOf(key).toLocaleDateString(undefined, how);
const columnName = (key) => (key.length === 7 ? dateText(key, { month: "long", year: "numeric" }) : dayName(key));
const shortDay = (date) => {
  const isNow = date.slice(0, 4) === iso(new Date()).slice(0, 4);
  return dateText(date, { day: "numeric", month: "short", ...(!isNow && { year: "numeric" }) });
};

export function spendingPart(g) {
  const all = columns(g);
  if (!all.length) return h("div.empty", {}, "Nothing spent yet.");
  const one = all.find((c) => c.key === ui.column);
  const shown = one ? one.all : all.flatMap((c) => c.all);
  const { total, part } = one || spent(shown.map((e) => [g, e]));

  const amount = (v) => h("b.num.grow.r", {}, v < 0 ? signed(v, g.currency) : money(v, g.currency));
  const values = [field([h("i.key.both"), "The group"], amount(total)), field([h("i.key"), "Your part"], amount(part))];
  const largest = [...shown].sort((a, b) => b.total - a.total || (a.date < b.date ? 1 : -1)).slice(0, ui.largest);
  const more = () => {
    ui.largest += 100;
    draw();
  };
  const since = `Since ${all[0].key.length === 7 ? columnName(all[0].key) : shortDay(all[0].key)}`;
  return h(
    "div",
    {},
    h("h2", {}, one ? columnName(one.key) : since),
    card(values, all.length > 1 && chart(g, all, one)),
    shown.length > 0 && [h("h2", {}, "Largest first"), card(largest.map((e) => entryRow(g, e, shortDay(e.date))))],
    shown.length > largest.length && h("button.go.quiet.wide", { onclick: more }, `Show ${shown.length - largest.length} smaller`),
  );
}

function chart(g, all, one) {
  // a year at a time, the latest first; a trip's days all fit
  const isMonths = all[0].key.length === 7;
  const size = isMonths ? A_YEAR : all.length;
  const pages = Math.ceil(all.length / size);
  ui.back = Math.min(ui.back, pages - 1);
  const end = all.length - ui.back * size;
  const page = all.slice(Math.max(0, end - size), end);
  const lines = levels(Math.max(...page.map((c) => c.total)));
  const percent = (v) => `${(v / lines[1]) * 100}%`;

  // the same one again: all of them
  const pick = (key) => {
    Object.assign(ui, { column: key === ui.column ? null : key, largest: LARGEST });
    draw();
    $(`.chart [data-key="${key}"]`)?.focus({ preventScroll: true });
  };
  const every = Math.ceil(page.length / 12);
  const text = (key, i) => {
    if (!isMonths) return i % every ? "" : Number(key.slice(8));
    const month = dateText(key, { month: "narrow" });
    return key.endsWith("-01") ? [month, h("small", {}, key.slice(0, 4))] : month;
  };
  const column = ({ key, total, part }, i) => {
    const says = `${columnName(key)}: ${money(Math.max(0, total), g.currency)}, your part ${money(Math.max(0, part), g.currency)}`;
    const mine = Math.min(Math.max(0, part), Math.max(0, total));
    const piece = (v, name) => v > 0 && h("i" + name, { css: { height: percent(v) } });
    const bar = h("span.stack", {}, piece(total - mine, ".rest"), piece(mine, ""));
    const press = { "aria-pressed": String(key === one?.key), "aria-label": says, title: says, onclick: () => pick(key) };
    return h("button", { "data-key": key, ...press }, bar, h("span", {}, text(key, i)));
  };
  const compact = new Intl.NumberFormat(undefined, { notation: "compact", maximumFractionDigits: 1 });
  const level = (v, i) =>
    h("div.level", { css: { bottom: `${50 * (i + 1)}%` } }, h("span.num", {}, compact.format(v / 10 ** digits(g.currency))));
  const turn = (by) => () => {
    Object.assign(ui, { back: ui.back + by, column: null });
    draw();
  };
  const buttons = [
    ui.back < pages - 1 ? icon("back", "Earlier", turn(1)) : h("span.icon"),
    h("span.grow", {}, `${columnName(page[0].key)} – ${columnName(page.at(-1).key)}`),
    ui.back > 0 ? icon("next", "Later", turn(-1)) : h("span.icon"),
  ];
  return [
    h("div.chart", { role: "group", "aria-label": "Spent" }, h("div.levels", {}, lines.map(level)), page.map(column)),
    pages > 1 && h("div.turn", {}, buttons),
  ];
}
