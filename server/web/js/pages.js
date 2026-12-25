// The pages: all my groups, and one group with its expenses and balances.

import { entrySheet } from "./entry.js";
import { groupSheet, newGroup, shareSheet, tricountSheet } from "./group.js";
import {
  $,
  addButton,
  big,
  card,
  choice,
  dayName,
  dot,
  face,
  field,
  groupFace,
  h,
  icon,
  iso,
  money,
  ownFace,
  plain,
  signed,
  title,
  tone,
} from "./look.js";
import { doorPage, installHint, joinPage, meSheet } from "./me.js";
import { convert, parts, settle } from "./money.js";
import { effect, guess, here, list, name, nets, on, saved, ui, you } from "./state.js";

// a list and a group beside it
const wide = matchMedia("(min-width: 1000px)");
const PAGE = 120;

// #/g/ID for a group's expenses, #/g/ID/b for its balances, else all groups
export function route() {
  const [, id, tab] = location.hash.match(/^#\/g\/([\w-]+)(\/b)?/) || [];
  return { g: saved.groups[id], balances: !!tab };
}
export function goTo(g, balances) {
  location.hash = g ? "#/g/" + g.id + (balances ? "/b" : "") : "#/";
}

export function draw() {
  const app = $("#app");
  if (ui.joining) return app.replaceChildren(joinPage());
  if (!saved.key || ui.out) return app.replaceChildren(doorPage());
  const { g, balances } = route();
  document.title = g ? g.name + " · led" : "led";
  // the search keeps its cursor
  const typing = document.activeElement?.id === "find" ? document.activeElement.selectionStart : null;
  if (wide.matches) {
    const main = g ? groupPage(g, balances) : h("div.empty", {}, h("img", { src: "/icon-192.png", alt: "" }), "Choose a group");
    app.replaceChildren(h("div.two", {}, h("aside", {}, homePage(g)), h("main", {}, main)));
  } else app.replaceChildren(g ? groupPage(g, balances) : homePage());
  if (typing !== null) {
    $("#find")?.focus();
    $("#find")?.setSelectionRange(typing, typing);
  }
  // the phone's own bar takes the colour of the page's
  const top = $("main .top") || $(".top");
  $("meta[name=theme-color]").content = top ? getComputedStyle(top).backgroundColor : "#3b4450";
}
on.draw = draw;
wide.addEventListener("change", draw);

const side = (v) => (v > 0 ? ".up" : v < 0 ? ".down" : "");
const row = (left, middle, right) => [left, h("span.grow", {}, middle), right];

function offlineNote() {
  if (!ui.offline) return null;
  const n = saved.queue.length;
  return h("div.state", {}, n ? `Offline. ${n} to send.` : "Offline. Showing what this device has.");
}

// ---- all groups ------------------------------------------------------------------

const last = (g) => list(g).reduce((a, e) => Math.max(a, e.added_at), g.at || 0);

// my balance over all groups, in the currency most of them use
function overall(groups) {
  const count = {};
  for (const g of groups) count[g.currency] = (count[g.currency] || 0) + 1;
  const currency = Object.keys(count).sort((a, b) => count[b] - count[a])[0];
  let sum = 0;
  let isAbout = false;
  for (const g of groups) {
    const v = nets(g)[g.me] || 0;
    if (v && g.currency !== currency) isAbout = true;
    sum += convert(Math.abs(v), guess(g.currency, currency), g.currency, currency) * Math.sign(v);
  }
  return { sum, currency, isAbout };
}

function homePage(open) {
  const groups = Object.values(saved.groups).sort((a, b) => last(b) - last(a));
  const { sum, currency, isAbout } = overall(groups);
  const hero = h(
    "div.hero",
    {},
    h("span", {}, sum > 0 ? "You get back" : sum < 0 ? "You owe" : "All settled"),
    sum !== 0 && big(sum, currency),
    isAbout && h("span", {}, "all groups, about, at today's rates"),
  );
  const one = (g) => {
    const v = nets(g)[g.me] || 0;
    const people = here(g).map((m) => you(g, m.id));
    const onclick = () => {
      ui.shown = PAGE;
      ui.find = "";
      goTo(g);
    };
    return h(
      "button.row" + (open === g ? ".here" : ""),
      { onclick },
      row(
        h("span.face", {}, groupFace(g)),
        [h("div.t.cut", {}, g.name), h("div.small.mute.cut", {}, people.join(", "))],
        h("span.r", {}, h("b.num." + tone(v), {}, v ? signed(v, g.currency) : "settled")),
      ),
    );
  };
  const none = () =>
    h(
      "div.empty",
      {},
      h("img", { src: "/icon-192.png", alt: "" }),
      h("h2", {}, "No groups yet"),
      h("p", {}, "Make one for your flat, a trip or a dinner, then send its link to the others."),
      h("button.link", { onclick: () => tricountSheet() }, "Bring a Tricount here"),
    );
  const bar = h("div.bar", {}, h("span.icon"), h("h1", {}, "led"), icon("me", "You", meSheet));
  return h(
    "div",
    {},
    h("header.top" + side(sum), {}, h("div.in", {}, bar, groups.length > 0 && hero)),
    h("div.page", {}, h("div.in", {}, offlineNote(), groups.length ? card(groups.map(one)) : none(), installHint())),
    addButton("New group", newGroup),
  );
}

// ---- one group -------------------------------------------------------------------

function groupPage(g, balances) {
  const net = nets(g);
  const plan = settle(net);
  const mine = net[g.me] || 0;
  const all = list(g);

  // who I pay, or who pays me
  const my = plan.filter((p) => p.from === g.me || p.to === g.me);
  const payment = (p) => {
    const who = p.to === g.me ? `from ${name(g, p.from)}` : `to ${name(g, p.to)}`;
    return h("span", {}, `${who} ${money(p.amount, g.currency)}`);
  };
  const who = my.length > 0 && h("div.who", {}, my.slice(0, 3).map(payment), my.length > 3 && h("span", {}, `and ${my.length - 3} more`));

  const bar = h(
    "div.bar",
    {},
    icon("back", "All groups", () => goTo()),
    h("h1.cut", {}, (!g.emoji && ownFace(g) ? "" : groupFace(g) + " ") + g.name),
    icon("share", "Invite", () => shareSheet(g)),
    icon("more", "Group settings", () => groupSheet(g)),
  );
  const state = mine > 0 ? "You get back" : mine < 0 ? "You owe" : all.length ? "You're settled" : "Nothing yet";
  const tabs = [
    [false, "Expenses"],
    [true, "Balances"],
  ];
  return h(
    "div",
    {},
    h("header.top" + side(mine), {}, h("div.in", {}, bar, h("div.hero", {}, h("span", {}, state), big(mine, g.currency)), who)),
    h(
      "div.page",
      {},
      h(
        "div.in",
        {},
        offlineNote(),
        tricountNote(g),
        choice(tabs, balances, (v) => goTo(g, v)),
        balances ? balancesPart(g, net, plan) : expensesPart(g, all),
      ),
    ),
    addButton("Add expense", () => entrySheet(g)),
  );
}

function tricountNote(g) {
  if (!g.tricount?.why) return null;
  const since = dayName(iso(new Date(g.tricount.read * 1000)));
  return h("div.state", {}, `Tricount can't be read since ${since}. New expenses there are missing here.`);
}

function expensesPart(g, all) {
  if (!all.length) return noExpenses(g);
  const box = h("div");
  if (all.length > 12) {
    const search = h("input.find", { id: "find", type: "search", "aria-label": "Search expenses", placeholder: "Search", value: ui.find });
    search.addEventListener("input", () => {
      ui.find = search.value;
      draw();
    });
    box.append(search);
  }
  const wanted = ui.find.trim().toLowerCase();
  const text = (e) => [e.title, name(g, e.by), e.note, e.currency, plain(e.amount, e.currency)].join(" ").toLowerCase();
  const rows = all.filter((e) => !wanted || text(e).includes(wanted));
  rows.sort((a, b) => (a.date === b.date ? b.added_at - a.added_at : a.date < b.date ? 1 : -1));
  let day = "";
  let ofDay;
  for (const e of rows.slice(0, ui.shown)) {
    if (e.date !== day) {
      day = e.date;
      ofDay = h("div.card.list");
      box.append(h("h2", {}, dayName(day)), ofDay);
    }
    ofDay.append(entryRow(g, e));
  }
  if (!rows.length) box.append(h("div.empty", {}, "Nothing matches."));
  if (rows.length > ui.shown) {
    const more = () => {
      ui.shown += 300;
      draw();
    };
    box.append(h("button.go.quiet.wide", { onclick: more }, `Show ${rows.length - ui.shown} older`));
  }
  return box;
}

function noExpenses(g) {
  const isAlone = here(g).length < 2;
  const isWaiting = here(g).some((m) => m.id !== g.me && !m.joined);
  const text = isAlone
    ? "Send the link so others can join, or add their names in the settings."
    : isWaiting
      ? "Send the link so the others can see them too."
      : "Add the first one. Everyone in the group sees it.";
  return h(
    "div.empty",
    {},
    h("img", { src: "/icon-192.png", alt: "" }),
    h("h2", {}, isAlone ? "Just you so far" : "No expenses yet"),
    h("p", {}, text),
    (isAlone || isWaiting) && h("button.go.quiet", { onclick: () => shareSheet(g) }, "Invite people"),
  );
}

function entryRow(g, e) {
  const v = effect(e)[g.me] || 0;
  const isMine = g.me in e.owed || e.by === g.me;
  const paid =
    `${you(g, e.by)} ${e.kind === "income" ? "received" : "paid"}` + (e.currency === g.currency ? "" : " " + money(e.amount, e.currency));
  const text = e.kind === "payment" ? `${you(g, e.by)} → ${you(g, Object.keys(e.owed)[0])}` : paid;
  const mine = h("div.small.num." + tone(v), {}, v ? signed(v, g.currency) : isMine ? "even" : "not you");
  return h(
    "button.row" + (e.wait ? ".wait" : ""),
    { onclick: () => entrySheet(g, e) },
    row(
      h("span.face", {}, face(e)),
      [h("div.t.cut", {}, title(e)), h("div.small.mute.cut", {}, text)],
      h("span.r", {}, h("b.num", {}, money(e.total, g.currency)), mine),
    ),
  );
}

function balancesPart(g, net, plan) {
  // what the group spent and my part of it, and my side in each currency it was paid in
  let spent = 0;
  let part = 0;
  const mine = {};
  const order = g.members.map((m) => m.id);
  for (const e of list(g)) {
    const sign = e.kind === "income" ? -1 : 1;
    if (e.kind !== "payment") {
      spent += sign * e.total;
      part += sign * (e.owed[g.me] || 0);
    }
    const owed = Object.fromEntries(parts(e.split, e.amount, e.amount, order) || []);
    mine[e.currency] = (mine[e.currency] || 0) + sign * ((e.by === g.me ? e.amount : 0) - (owed[g.me] || 0));
  }
  const currencies = Object.entries(mine).filter(([, v]) => v);
  const people = g.members.filter((m) => !m.gone || net[m.id]).sort((a, b) => net[b.id] - net[a.id]);

  const payment = (p) => {
    const paid = () => entrySheet(g, null, { kind: "payment", by: p.from, to: p.to, amount: p.amount });
    const who = h("div.t.cut", {}, `${you(g, p.from)} → ${you(g, p.to)}`);
    const button = h("button.chip.plain", { onclick: paid }, "Mark paid");
    return h("div.row", {}, row(dot(g, p.from), [who, h("div.small.num.mute", {}, money(p.amount, g.currency))], button));
  };
  const person = (m) => {
    const v = net[m.id];
    const who = h("span.grow.t.cut", {}, m.id === g.me ? `${m.name} (you)` : m.name);
    return h("div.row", {}, dot(g, m.id), who, h("b.num." + tone(v), {}, v ? signed(v, g.currency) : "settled"));
  };
  const inCurrency = ([c, v]) => {
    const text = h("span.grow.mute.small", {}, v > 0 ? "you get back" : "you owe");
    return h("div.row", {}, h("span.face.num.code", {}, c), text, h("b.num." + tone(v), {}, signed(v, c)));
  };
  const amount = (v) => h("b.num.grow.r", {}, money(v, g.currency));
  return h(
    "div",
    {},
    plan.length > 0 && [h("h2", {}, "To settle up"), card(plan.map(payment))],
    h("h2", {}, "Everyone"),
    card(people.map(person)),
    currencies.length > 1 && net[g.me] !== 0 && [h("h2", {}, "Your balance by currency"), card(currencies.map(inCurrency))],
    spent > 0 && [h("h2", {}, "Spent"), card(field("The group", amount(spent)), field("Your part", amount(part)))],
  );
}
