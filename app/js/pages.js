// The pages: all my groups, one group with its expenses and balances, and the search.

import { entrySheet } from "./entry.js";
import { finder, readAll } from "./find.js";
import { groupSheet, newGroup, shareSheet, tricountSheet } from "./group.js";
import {
  $,
  EVERY,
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
  link,
  money,
  ownFace,
  signed,
  svg,
  title,
  tone,
} from "./look.js";
import { doorPage, installHint, joinPage, meSheet } from "./me.js";
import { parts, settle } from "./money.js";
import { effect, here, list, name, nets, on, overall, saved, spent, ui, you } from "./state.js";

// a list and a group beside it
const wide = matchMedia("(min-width: 1000px)");
const PAGE = 120;
// more than fit on a phone, and few enough to draw between two keys
const FOUND = 40;

// #/g/ID for a group's expenses, #/g/ID/b for its balances, #/g/ID/find and #/find
// to search it or everything, else all groups
export function route() {
  const [, id, tab] = location.hash.match(/^#\/(?:g\/([\w-]+)\/?)?(b|find)?$/) || [];
  return { g: saved.groups[id], balances: tab === "b", finding: tab === "find" };
}
const path = (g, tab) => "#/" + [g && "g/" + g.id, tab].filter(Boolean).join("/");
export function goTo(g, balances) {
  location.hash = path(g, balances && "b");
}
// All in the same tap: an iPhone shows its keyboard for nothing else.
export function goFind(g, query = "") {
  if (route().finding && !query) return $("#find").focus();
  Object.assign(ui, { find: query, found: FOUND });
  history.pushState({ find: 1 }, "", path(g, "find"));
  scrollTo(0, 0);
  draw();
  $("#find").focus();
}

export function draw() {
  const app = $("#app");
  if (ui.joining) return app.replaceChildren(joinPage());
  if (!saved.key || ui.out) return app.replaceChildren(doorPage());
  const { g, balances, finding } = route();
  document.title = g ? g.name + " · led" : "led";
  // the search keeps its cursor
  const typing = document.activeElement?.id === "find" ? document.activeElement.selectionStart : null;
  const page = finding ? findPage(g) : g && groupPage(g, balances);
  if (wide.matches) {
    const main = page || h("div.empty", {}, h("img", { src: "/icon-192.png", alt: "" }), "Choose a group");
    app.replaceChildren(h("div.two", {}, h("aside", {}, homePage(g)), h("main", {}, main)));
  } else app.replaceChildren(page || homePage());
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

function homePage(open) {
  const groups = Object.values(saved.groups).sort((a, b) => last(b) - last(a));
  const { sum, currency, isAbout } = overall(groups);
  const hero = h(
    "div.hero",
    {},
    h("span", {}, sum > 0 ? "You get back" : sum < 0 ? "You owe" : sum === 0 ? "All settled" : "Your groups"),
    !!sum && big(sum, currency),
    isAbout && h("span", {}, "all groups, about, at today's rates"),
  );
  const one = (g) => {
    const v = nets(g)[g.me] || 0;
    const people = here(g).map((m) => you(g, m.id));
    const onclick = () => {
      ui.shown = PAGE;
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
    h(
      "div.page",
      {},
      h("div.in", {}, offlineNote(), findButton(null, groups), groups.length ? card(groups.map(one)) : none(), installHint()),
    ),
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
  const more = () => {
    ui.shown += 300;
    draw();
  };
  return h("div", {}, findButton(g, [g]), byDay(newest([g]), ui.shown, more));
}

// everything in these groups as [group, entry] pairs, the newest first
const newest = (groups) =>
  groups
    .flatMap((g) => list(g).map((e) => [g, e]))
    .sort(([, a], [, b]) => (a.date === b.date ? b.added_at - a.added_at : a.date < b.date ? 1 : -1));

// the first `shown` of those pairs, under their days
function byDay(all, shown, more, isMixed) {
  const box = h("div");
  let day = "";
  let ofDay;
  for (const [g, e] of all.slice(0, shown)) {
    if (e.date !== day) {
      day = e.date;
      ofDay = h("div.card.list");
      box.append(h("h2", {}, dayName(day)), ofDay);
    }
    ofDay.append(entryRow(g, e, isMixed));
  }
  if (all.length > shown) box.append(h("button.go.quiet.wide", { onclick: more }, `Show ${all.length - shown} older`));
  return box;
}

// ---- the search ------------------------------------------------------------------

// looks like the field it opens; a short list needs none
function findButton(g, groups) {
  if (groups.reduce((n, g) => n + list(g).length, 0) <= 12) return null;
  return h("button.find", { onclick: () => goFind(g) }, svg("find"), "Search");
}

// Only what was found is drawn again with a key, not the page.
function findPage(g) {
  const groups = g ? [g] : Object.values(saved.groups);
  const all = newest(groups);
  const isMixed = groups.length > 1;
  const found = h("div");

  function show() {
    const finders = new Map(groups.map((g) => [g, finder(g, ui.find)]));
    if (![...finders.values()].some(Boolean)) {
      return found.replaceChildren(h("div.empty", {}, "A title, a name, an amount or a month. Or some of each, like “rent december”."));
    }
    const hits = all.filter(([g, e]) => finders.get(g)(e));
    const more = () => {
      ui.found += 300;
      show();
    };
    const elsewhere = g && Object.keys(saved.groups).length > 1 && link("Search all groups", () => goFind(null, ui.find));
    found.replaceChildren(
      hits.length ? h("h2", {}, `${hits.length} found`, cameTo(hits)) : h("div.empty", {}, "Nothing matches."),
      byDay(hits, ui.found, more, isMixed),
      elsewhere ? h("div.empty", {}, elsewhere) : "",
    );
  }

  const oninput = () => {
    Object.assign(ui, { find: input.value, found: FOUND });
    show();
  };
  const input = h("input", {
    id: "find",
    type: "search",
    "aria-label": "Search expenses",
    placeholder: g ? "Search " + g.name : "Search all groups",
    value: ui.find,
    enterkeyhint: "search",
    autocapitalize: "off",
    autocomplete: "off",
    spellcheck: "false",
    oninput,
    // the results are there already: only the keyboard goes
    onkeydown: (x) => x.key === "Enter" && input.blur(),
  });
  const back = icon("back", "Back", () => (history.state?.find ? history.back() : goTo(g)));
  show();
  setTimeout(readAll, 0, all);
  return h(
    "div",
    {},
    h("header.top.finding", {}, h("div.in", {}, h("div.bar", {}, back, input))),
    h("div.page", {}, h("div.in", {}, offlineNote(), found)),
  );
}

// what was found comes to this, when it is all in one currency
function cameTo(hits) {
  const { currency } = hits[0][0];
  const { total, part } = spent(hits);
  if (!total || hits.some(([g]) => g.currency !== currency)) return null;
  return h("span.num", {}, `${money(total, currency)}, your part ${money(part, currency)}`);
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

function entryRow(g, e, isMixed) {
  const v = effect(e)[g.me] || 0;
  const isMine = g.me in e.owed || e.by === g.me;
  const paid =
    `${you(g, e.by)} ${e.kind === "income" ? "received" : "paid"}` + (e.currency === g.currency ? "" : " " + money(e.amount, e.currency));
  const text = e.kind === "payment" ? `${you(g, e.by)} → ${you(g, Object.keys(e.owed)[0])}` : paid;
  const more = [text, EVERY[e.repeat?.every], isMixed && g.name].filter(Boolean);
  const mine = h("div.small.num." + tone(v), {}, v ? signed(v, g.currency) : isMine ? "even" : "not you");
  return h(
    "button.row" + (e.wait ? ".wait" : ""),
    { onclick: () => entrySheet(g, e) },
    row(
      h("span.face", {}, face(e)),
      [h("div.t.cut", {}, title(e)), h("div.small.mute.cut", {}, more.join(" · "))],
      h("span.r", {}, h("b.num", {}, money(e.total, g.currency)), mine),
    ),
  );
}

function balancesPart(g, net, plan) {
  const { total, part } = spent(list(g).map((e) => [g, e]));
  // my side in each currency it was paid in
  const mine = {};
  const order = g.members.map((m) => m.id);
  for (const e of list(g)) {
    const sign = e.kind === "income" ? -1 : 1;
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
    total > 0 && [h("h2", {}, "Spent"), card(field("The group", amount(total)), field("Your part", amount(part)))],
  );
}
