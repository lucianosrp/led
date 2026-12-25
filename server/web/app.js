// led's page. Everything is drawn from what the phone already has, and a change
// shows at once: it goes in a queue that is sent when there is a connection.
"use strict";

// ---- what this device knows ------------------------------------------------
const STORE = "led";
const S = Object.assign({ key: null, name: "", groups: {}, queue: [], rates: null, ratesAt: 0, recent: [], hint: 0 }, read());
function read() {
  try { return JSON.parse(localStorage.getItem(STORE)) || {}; } catch { return {}; }
}
function keep() {
  try { localStorage.setItem(STORE, JSON.stringify(S)); } catch { toast("This device is out of space"); }
}
const id = () => {
  const abc = "abcdefghijkmnpqrstuvwxyz23456789";
  return [...crypto.getRandomValues(new Uint8Array(14))].map(b => abc[b & 31]).join("");
};

// ---- small helpers ---------------------------------------------------------
const $ = s => document.querySelector(s);
function h(tag, props, ...kids) {
  const [name, ...cls] = tag.split(".");
  const el = document.createElement(name || "div");
  if (cls.length) el.className = cls.join(" ");
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (k === "value") el.value = v;
    else if (k === "bg") el.style.background = v;
    else el.setAttribute(k, v === true ? "" : v);
  }
  el.append(...kids.flat(9).filter(k => k != null && k !== false).map(k => k.nodeType ? k : String(k)));
  return el;
}
const PATHS = {
  back: "M15 5l-7 7 7 7", close: "M6 6l12 12M18 6L6 18", more: "M5 12h.01M12 12h.01M19 12h.01",
  share: "M12 15V4M8 7.5L12 3.5l4 4M6 11H5v9h14v-9h-1", plus: "M12 5v14M5 12h14", me: "M12 12a4 4 0 100-8 4 4 0 000 8zM4.5 20a7.5 7.5 0 0115 0",
};
function icon(name, label, onclick) {
  const b = h("button.icon", { "aria-label": label, title: label, onclick, type: "button" });
  b.append(svg(name));
  return b;
}
function svg(name) {
  const NS = "http://www.w3.org/2000/svg", s = document.createElementNS(NS, "svg"), p = document.createElementNS(NS, "path");
  s.setAttribute("viewBox", "0 0 24 24");
  p.setAttribute("d", PATHS[name]);
  s.append(p);
  return s;
}
const fmts = {};
function fmt(ccy) {
  try {
    return fmts[ccy] ||= new Intl.NumberFormat(undefined, { style: "currency", currency: ccy, minimumFractionDigits: digits(ccy), maximumFractionDigits: digits(ccy) });
  } catch {
    return fmts[ccy] = { format: v => ccy + " " + v.toFixed(digits(ccy)), formatToParts: v => [{ type: "currency", value: ccy }, { type: "integer", value: v.toFixed(digits(ccy)) }] };
  }
}
const money = (v, ccy) => fmt(ccy).format(Math.abs(v) / 10 ** digits(ccy));
const signed = (v, ccy) => (v > 0 ? "+" : v < 0 ? "−" : "") + money(v, ccy);
// the amount alone, to edit
const plain = (v, ccy) => (v / 10 ** digits(ccy)).toFixed(digits(ccy)).replace(/\.0+$/, "");
const tone = v => v > 0 ? "pos" : v < 0 ? "neg" : "mute";
function big(v, ccy) {
  const el = h("strong");
  let cents = false;
  for (const p of fmt(ccy).formatToParts(Math.abs(v) / 10 ** digits(ccy))) {
    if (p.type === "decimal") cents = true;
    if (p.type === "currency") el.append(h("small", {}, p.value));
    else if (p.type !== "literal") el.append(cents ? h("i", {}, p.value) : p.value);
  }
  return el;
}
const iso = d => new Date(d - d.getTimezoneOffset() * 60000).toISOString().slice(0, 10);
function dayName(s) {
  const now = new Date(), y = new Date(now);
  y.setDate(now.getDate() - 1);
  if (s === iso(now)) return "Today";
  if (s === iso(y)) return "Yesterday";
  const d = new Date(s + "T12:00:00");
  return d.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "long", year: d.getFullYear() === now.getFullYear() ? undefined : "numeric" });
}
const COLORS = ["#3a6ea5", "#b4562f", "#5f7d2e", "#8a4f9e", "#0f7f86", "#a8485f", "#7a6a1f", "#4b5bb5"];
function dot(g, m, small) {
  const i = g.members.findIndex(x => x.id === m);
  const n = name(g, m).trim();
  return h("span.dot" + (small ? ".s" : ""), { bg: COLORS[Math.max(0, i) % COLORS.length], "aria-hidden": "true" }, [...n][0]?.toUpperCase() || "?");
}
const EMOJI = [
  [/rent|landlord|flat|apartment|deposit/i, "🏠"], [/grocer|supermarket|market|parknshop|wellcome|lidl|aldi|rewe|esselunga|conad/i, "🛒"],
  [/coffee|café|cafe|latte|espresso|breakfast/i, "☕"], [/pizza/i, "🍕"], [/ramen|noodle|pho\b/i, "🍜"], [/sushi|omakase/i, "🍣"], [/dim ?sum|dumpling/i, "🥟"],
  [/burger/i, "🍔"], [/ice ?cream|gelato/i, "🍦"], [/cake|dessert|birthday/i, "🎂"], [/dinner|lunch|restaurant|food|brunch|bbq|hot ?pot|dining/i, "🍽️"],
  [/wine/i, "🍷"], [/\bsake\b|soju/i, "🍶"], [/beer|bar\b|pub\b|drink|cocktail|party/i, "🍻"], [/taxi|uber|cab\b|didi|grab|bolt/i, "🚕"], [/flight|plane|airline|cathay|ryanair|airport/i, "✈️"],
  [/train|mtr|metro|subway|octopus|rail/i, "🚆"], [/bus\b|coach/i, "🚌"], [/ferry|boat|cruise/i, "⛴️"], [/fuel|petrol|gas station|benzina/i, "⛽"], [/car\b|parking|toll/i, "🚗"],
  [/hotel|airbnb|hostel|booking|resort/i, "🏨"], [/electric|power|clp\b/i, "💡"], [/water/i, "🚰"], [/gas\b/i, "🔥"], [/internet|wifi|phone|mobile|sim\b/i, "📶"],
  [/netflix|spotify|subscription|disney/i, "📺"], [/movie|cinema|film/i, "🎬"], [/concert|music|ticket|museum|tour/i, "🎟️"], [/gift|present/i, "🎁"], [/doctor|pharmacy|medicine|dentist|hospital/i, "💊"],
  [/gym|sport|climb|tennis|padel/i, "🏃"], [/ski|snow/i, "⛷️"], [/beach|swim|pool/i, "🏖️"], [/hike|trail|camp/i, "🥾"], [/cloth|shoe|shirt|uniqlo|zara/i, "👕"],
  [/ikea|furniture|sofa|bed\b|vacuum|lamp|home/i, "🛋️"], [/clean|laundry|soap/i, "🧺"], [/cat\b|dog\b|\bpet|vet\b/i, "🐾"], [/insurance|visa|tax|fee/i, "🧾"],
];
function face(e) {
  if (e.kind === "payment") return "🤝";
  const own = e.title.match(/^\p{Extended_Pictographic}/u);
  return own ? own[0] : EMOJI.find(([r]) => r.test(e.title))?.[1] || (e.kind === "income" ? "💰" : "💳");
}
const ownFace = g => g.name.match(/\p{Extended_Pictographic}/u)?.[0];
const groupFace = g => g.emoji || ownFace(g) || (/flat|home|house|casa|apartment/i.test(g.name) ? "🏠" : /trip|travel|holiday|weekend|japan|italy|bali|thai|20\d\d/i.test(g.name) ? "✈️" : /couple|love|us\b/i.test(g.name) ? "💛" : "👥");

// ---- sums --------------------------------------------------------------------
const name = (g, m) => g.members.find(x => x.id === m)?.name || "Someone";
const you = (g, m) => m === g.me ? "You" : name(g, m);
const here = g => g.members.filter(m => !m.gone);
const list = g => Object.values(g.entries);
function effect(e) {
  const s = e.kind === "income" ? -1 : 1, out = {};
  for (const [m, v] of Object.entries(e.owed)) out[m] = -s * v;
  out[e.by] = (out[e.by] || 0) + s * e.total;
  return out;
}
function nets(g) {
  const n = {};
  for (const m of g.members) n[m.id] = 0;
  for (const e of list(g)) for (const [m, v] of Object.entries(effect(e))) n[m] = (n[m] || 0) + v;
  return n;
}
// how many `to` one `from` is, by the latest rates here
const guess = (from, to) => from === to ? 1 : S.rates && S.rates[to] / S.rates[from] || 0;
function price(g, e) {
  if (e.currency === g.currency) Object.assign(e, { rate: 1, rate_src: "same" });
  else if (e.rate_src !== "manual") e.rate = guess(e.currency, g.currency);
  e.total = convert(e.amount, e.rate, e.currency, g.currency);
  e.owed = Object.fromEntries(parts(e.split, e.amount, e.total, g.members.map(m => m.id)) || []);
  return e;
}

// ---- changes, and sending them --------------------------------------------------
function local(o) {
  const g = S.groups[o.group];
  if (o.op === "new_group") S.groups[o.group] ||= { id: o.group, name: o.name, emoji: o.emoji, currency: o.currency, usual: null, rev: 0, at: Date.now() / 1000, me: o.me, members: o.members.map(m => ({ ...m })), entries: {} };
  else if (o.op === "my_name") S.name = o.name;
  else if (!g) return;
  else if (o.op === "put_group") Object.assign(g, { name: o.name, emoji: o.emoji, currency: o.currency, usual: o.usual });
  else if (o.op === "put_member") {
    const m = g.members.find(m => m.id === o.member);
    if (m) m.name = o.name; else g.members.push({ id: o.member, name: o.name });
  } else if (o.op === "del_member") g.members.find(m => m.id === o.member).gone = true;
  else if (o.op === "sit") g.me = o.member;
  else if (o.op === "stop_tricount") g.tricount = null;
  else if (o.op === "leave") delete S.groups[o.group];
  else if (o.op === "del_entry") delete g.entries[o.entry];
  else if (o.op === "put_entry") {
    const was = g.entries[o.entry.id];
    g.entries[o.entry.id] = price(g, { added_by: was?.added_by || g.me, added_at: was?.added_at || Math.floor(Date.now() / 1000), changed_by: was && g.me, ...structuredClone(o.entry), wait: true });
  }
}
function change(...ops) {
  for (const o of ops) { local(o); S.queue.push(o); }
  keep();
  draw();
  sync();
}
async function api(path, body, wait) {
  const head = { Accept: "application/json" };
  if (S.key) head.Authorization = "Bearer " + S.key;
  if (body) head["Content-Type"] = "application/json";
  const r = await fetch(path, { method: body ? "POST" : "GET", headers: head, body: body && JSON.stringify(body), signal: AbortSignal.timeout?.(wait || 20000) });
  const v = await r.json().catch(() => ({}));
  if (!r.ok) throw Object.assign(new Error(v.error || "The server had a problem"), { status: r.status });
  return v;
}
let busy = false, again = false, offline = false, out = false, timer = 0;
async function sync() {
  if (busy) { again = true; return; }
  busy = true;
  clearTimeout(timer);
  const ops = S.queue.slice(0, 200), since = {};
  for (const g of Object.values(S.groups)) if (g.rev) since[g.id] = g.rev;
  let news = offline, wrong = [];
  try {
    const r = await api("/api/sync", { since, ops });
    news ||= out || ops.length > 0 || r.groups.length > 0 || r.gone.length > 0 || r.key !== S.key;
    out = offline = false;
    S.key = r.key;
    S.name = r.name;
    S.queue.splice(0, ops.length);
    for (const x of r.refused) {
      const o = ops[x.i];
      wrong.push(x.why);
      // take the server's word for that group again
      if (o.op === "new_group") delete S.groups[o.group]; else if (S.groups[o.group]) { S.groups[o.group].rev = 0; again = true; }
    }
    for (const x of r.gone) delete S.groups[x];
    for (const x of r.groups) {
      const entries = x.full ? {} : S.groups[x.id]?.entries || {};
      for (const e of x.entries) if (e.gone) delete entries[e.id]; else entries[e.id] = e;
      S.groups[x.id] = { ...x, entries };
      delete S.groups[x.id].net;
    }
    // what was typed while this was on its way
    S.queue.forEach(local);
    if (news) keep();
  } catch (e) {
    if (e.status === 401) { news = !out; out = true; } else { news = !offline; offline = true; }
  }
  busy = false;
  if (news) draw();
  wrong.forEach(w => toast(w));
  if (again || (!offline && S.queue.length)) { again = false; return sync(); }
  if (!document.hidden && !out) timer = setTimeout(sync, offline ? 8000 : 5000);
}
async function rates() {
  if (!S.key || (S.rates && Date.now() - S.ratesAt < 6 * 3600e3)) return;
  try {
    S.rates = await api("/api/rates");
    S.ratesAt = Date.now();
    keep();
  } catch {}
}
let codes;
function currencies(first) {
  if (!codes || codes.n !== !!S.rates) {
    let names;
    try { names = new Intl.DisplayNames(undefined, { type: "currency" }); } catch {}
    const all = S.rates ? Object.keys(S.rates) : "EUR USD HKD GBP JPY CNY TWD KRW SGD THB AUD CHF".split(" ");
    codes = all.map(c => [c, names?.of(c) || c]).filter(([c, n]) => n !== c || !S.rates).sort((a, b) => a[1].localeCompare(b[1]));
    codes.n = !!S.rates;
  }
  const top = [...new Set([...first, ...S.recent, "HKD", "EUR", "USD"])].slice(0, 6);
  const opt = ([c, n]) => h("option", { value: c }, c + (n === c ? "" : " · " + n));
  return [h("optgroup", { label: "Used here" }, top.map(c => opt(codes.find(x => x[0] === c) || [c, c]))), h("optgroup", { label: "All" }, codes.filter(c => !top.includes(c[0])).map(opt))];
}
function pick(value, first, onchange) {
  // shows the code alone when closed; the names are in the list
  const s = h("select", { onchange: e => onchange(e.target.value), "aria-label": "Currency" }, currencies(first));
  s.value = value;
  return s;
}
function chip(value, first, onchange) {
  const code = h("span", {}, value);
  return h("span.ccy", {}, code, "▾", pick(value, first, v => { code.textContent = v; onchange(v); }));
}

// ---- drawing ---------------------------------------------------------------------
const wide = matchMedia("(min-width: 1000px)");
function route() {
  const [, g, tab] = location.hash.match(/^#\/g\/([\w-]+)(\/b)?/) || [];
  return { g: S.groups[g], tab: tab ? "b" : "e" };
}
const to = (g, tab) => { location.hash = g ? "#/g/" + g.id + (tab === "b" ? "/b" : "") : "#/"; };
let find = "", shown = 120;
function draw() {
  const app = $("#app");
  if (joining) return app.replaceChildren(joinPage());
  if (!S.key || out) return app.replaceChildren(doorPage());
  const { g, tab } = route();
  document.title = g ? g.name + " · led" : "led";
  const typing = document.activeElement?.id === "find" && document.activeElement.selectionStart;
  if (wide.matches) app.replaceChildren(h("div.two", {}, h("aside", {}, homePage(g)), h("main", {}, g ? groupPage(g, tab) : h("div.empty", {}, h("img", { src: "/icon-192.png", alt: "" }), "Choose a group"))));
  else app.replaceChildren(g ? groupPage(g, tab) : homePage());
  if (typing !== false && typing != null) { $("#find")?.focus(); $("#find")?.setSelectionRange(typing, typing); }
  const top = $("main .top") || $(".top");
  $("meta[name=theme-color]").content = top ? getComputedStyle(top).backgroundColor : "#3b4450";
}
const side = v => v > 0 ? ".up" : v < 0 ? ".down" : "";
const status = () => offline && h("div.state", {}, S.queue.length ? `Offline. ${S.queue.length} to send.` : "Offline. Showing what this device has.");

function homePage(open) {
  const gs = Object.values(S.groups).sort((a, b) => last(b) - last(a));
  const ccys = gs.map(g => g.currency), main = ccys.sort((a, b) => ccys.filter(c => c === b).length - ccys.filter(c => c === a).length)[0];
  let sum = 0, about = false;
  for (const g of gs) {
    const v = nets(g)[g.me] || 0;
    if (!v) continue;
    about ||= g.currency !== main;
    sum += convert(Math.abs(v), guess(g.currency, main), g.currency, main) * Math.sign(v);
  }
  return h("div", {},
    h("header.top" + side(sum), {}, h("div.in", {},
      h("div.bar", {}, h("span.icon"), h("h1", {}, "led"), icon("me", "You", meSheet)),
      gs.length > 0 && h("div.hero", {}, h("span", {}, sum > 0 ? "You get back" : sum < 0 ? "You owe" : "All settled"), sum !== 0 && big(sum, main), about && h("span", {}, "all groups, about, at today's rates")))),
    h("div.page", {}, h("div.in", {}, status(),
      gs.length ? h("div.card", {}, gs.map(g => {
        const v = nets(g)[g.me] || 0;
        return h("button.row" + (open === g ? ".here" : ""), { onclick: () => { shown = 120; find = ""; to(g); } }, h("span.face", {}, groupFace(g)),
          h("span.grow", {}, h("div.t.cut", {}, g.name), h("div.small.mute.cut", {}, here(g).map(m => m.id === g.me ? "You" : m.name).join(", "))),
          h("span.r", {}, h("b.num." + tone(v), {}, v ? signed(v, g.currency) : "settled")));
      })) : h("div.empty", {}, h("img", { src: "/icon-192.png", alt: "" }), h("h2", {}, "No groups yet"), h("p", {}, "Make one for your flat, a trip or a dinner, then send its link to the others."), h("button.link", { onclick: tricountSheet }, "Bring a Tricount here")),
      installHint())),
    h("div.add", {}, h("button.go", { onclick: () => newGroup() }, svgIn("plus"), "New group")));
}
const svgIn = n => { const s = svg(n); s.setAttribute("width", 20); s.setAttribute("height", 20); s.setAttribute("fill", "none"); s.setAttribute("stroke", "currentColor"); s.setAttribute("stroke-width", 2.6); s.setAttribute("stroke-linecap", "round"); return s; };
const last = g => list(g).reduce((a, e) => Math.max(a, e.added_at), g.at || 0);

function groupPage(g, tab) {
  const net = nets(g), mine = net[g.me] || 0, plan = settle(net), my = plan.filter(p => p.from === g.me || p.to === g.me);
  const all = list(g);
  return h("div", {},
    h("header.top" + side(mine), {}, h("div.in", {},
      h("div.bar", {}, icon("back", "All groups", () => to()), h("h1.cut", {}, (!g.emoji && ownFace(g) ? "" : groupFace(g) + " ") + g.name), icon("share", "Invite", () => shareSheet(g)), icon("more", "Group settings", () => groupSheet(g))),
      h("div.hero", {}, h("span", {}, mine > 0 ? "You get back" : mine < 0 ? "You owe" : all.length ? "You're settled" : "Nothing yet"), big(mine, g.currency)),
      my.length > 0 && h("div.who", {}, my.slice(0, 3).map(p => h("span", {}, mine > 0 ? `from ${name(g, p.from)} ${money(p.amount, g.currency)}` : `to ${name(g, p.to)} ${money(p.amount, g.currency)}`)), my.length > 3 && h("span", {}, `and ${my.length - 3} more`)))),
    h("div.page", {}, h("div.in", {}, status(), g.tricount?.why && h("div.state", {}, `Tricount can't be read since ${dayName(iso(new Date(g.tricount.read * 1000)))}. New expenses there are missing here.`),
      h("div.seg", { role: "group" }, h("button", { "aria-pressed": String(tab === "e"), onclick: () => to(g) }, "Expenses"), h("button", { "aria-pressed": String(tab === "b"), onclick: () => to(g, "b") }, "Balances")),
      tab === "b" ? balances(g, net, plan) : expenses(g, all))),
    h("div.add", {}, h("button.go", { onclick: () => entrySheet(g) }, svgIn("plus"), "Add expense")));
}

function expenses(g, all) {
  if (!all.length) {
    const alone = here(g).length < 2, waiting = here(g).some(m => m.id !== g.me && !m.joined);
    return h("div.empty", {}, h("img", { src: "/icon-192.png", alt: "" }), h("h2", {}, alone ? "Just you so far" : "No expenses yet"), h("p", {}, alone ? "Send the link so others can join, or add their names in the settings." : waiting ? "Send the link so the others can see them too." : "Add the first one. Everyone in the group sees it."), (alone || waiting) && h("button.go.quiet", { onclick: () => shareSheet(g) }, "Invite people"));
  }
  const box = h("div");
  const q = find.trim().toLowerCase();
  const rows = all.filter(e => !q || (e.title + " " + name(g, e.by) + " " + e.note + " " + e.currency + " " + plain(e.amount, e.currency)).toLowerCase().includes(q))
    .sort((a, b) => a.date === b.date ? b.added_at - a.added_at : a.date < b.date ? 1 : -1);
  if (all.length > 12) box.append(h("input.find", { id: "find", type: "search", placeholder: "Search", value: find, "aria-label": "Search expenses", oninput: e => { find = e.target.value; draw(); } }));
  let day = "", card;
  for (const e of rows.slice(0, shown)) {
    if (e.date !== day) {
      day = e.date;
      box.append(h("h2", {}, dayName(day)), card = h("div.card.list"));
    }
    card.append(entryRow(g, e));
  }
  if (!rows.length) box.append(h("div.empty", {}, "Nothing matches."));
  if (rows.length > shown) box.append(h("button.go.quiet.wide", { onclick: () => { shown += 300; draw(); } }, `Show ${rows.length - shown} older`));
  return box;
}
function entryRow(g, e) {
  const v = effect(e)[g.me] || 0, other = e.currency !== g.currency;
  const who = Object.keys(e.owed);
  const line = e.kind === "payment" ? `${you(g, e.by)} → ${you(g, who[0])}` : `${you(g, e.by)} ${e.kind === "income" ? "received" : "paid"}` + (other ? " " + money(e.amount, e.currency) : "");
  return h("button.row" + (e.wait ? ".wait" : ""), { onclick: () => entrySheet(g, e) }, h("span.face", {}, face(e)),
    h("span.grow", {}, h("div.t.cut", {}, title(e)), h("div.small.mute.cut", {}, line)),
    h("span.r", {}, h("b.num", {}, money(e.total, g.currency)), h("div.small.num." + tone(v), {}, v ? signed(v, g.currency) : g.me in e.owed || e.by === g.me ? "even" : "not you")));
}
const title = e => (e.title.replace(/^\p{Extended_Pictographic}\ufe0f?\s*/u, "") || e.title) || (e.kind === "payment" ? "Payment" : e.kind === "income" ? "Money in" : "Expense");

function balances(g, net, plan) {
  const people = g.members.filter(m => !m.gone || net[m.id]).sort((a, b) => net[b.id] - net[a.id]);
  let spent = 0, part = 0;
  const mine = {};
  for (const e of list(g)) {
    const s = e.kind === "income" ? -1 : 1;
    if (e.kind !== "payment") { spent += s * e.total; part += s * (e.owed[g.me] || 0); }
    // my side in the money it was paid in
    const p = Object.fromEntries(parts(e.split, e.amount, e.amount, g.members.map(m => m.id)) || []);
    mine[e.currency] = (mine[e.currency] || 0) + s * ((e.by === g.me ? e.amount : 0) - (p[g.me] || 0));
  }
  const kinds = Object.entries(mine).filter(([, v]) => v);
  return h("div", {},
    plan.length > 0 && [h("h2", {}, "To settle up"), h("div.card", {}, plan.map(p => h("div.row", {}, dot(g, p.from), h("span.grow", {}, h("div.t.cut", {}, `${you(g, p.from)} → ${you(g, p.to)}`), h("div.small.num.mute", {}, money(p.amount, g.currency))),
      h("button.chip.plain", { onclick: () => entrySheet(g, null, { kind: "payment", by: p.from, to: p.to, amount: p.amount }) }, "Mark paid"))))],
    h("h2", {}, "Everyone"),
    h("div.card", {}, people.map(m => h("div.row", {}, dot(g, m.id), h("span.grow.t.cut", {}, m.id === g.me ? `${m.name} (you)` : m.name), h("b.num." + tone(net[m.id]), {}, net[m.id] ? signed(net[m.id], g.currency) : "settled")))),
    kinds.length > 1 && net[g.me] !== 0 && [h("h2", {}, "Your balance by currency"), h("div.card", {}, kinds.map(([c, v]) => h("div.row", {}, h("span.face.num.code", {}, c), h("span.grow.mute.small", {}, v > 0 ? "you get back" : "you owe"), h("b.num." + tone(v), {}, signed(v, c)))))],
    spent > 0 && [h("h2", {}, "Spent"), h("div.card", {}, h("div.field", {}, h("span", {}, "The group"), h("b.num.grow.r", {}, money(spent, g.currency))), h("div.field", {}, h("span", {}, "Your part"), h("b.num.grow.r", {}, money(part, g.currency))))]);
}

// ---- the sheet ----------------------------------------------------------------------
const dlg = $("#sheet");
let onshut = null;
function sheet(label, ...kids) {
  const body = h("form.sb", { novalidate: true, method: "dialog", onsubmit: e => e.preventDefault() }, kids);
  dlg.replaceChildren(h("div.sh", {}, h("h3.cut", {}, label), icon("close", "Close", shut)), body);
  if (!dlg.open) {
    history.pushState({ sheet: 1 }, "");
    dlg.showModal();
  }
  dlg.scrollTop = 0;
  return body;
}
function shut() {
  if (dlg.open) history.back();
}
function closed() {
  document.body.append($("#toast"));
  if (dlg.open) dlg.close();
  dlg.replaceChildren();
  onshut?.();
  onshut = null;
}
dlg.addEventListener("cancel", e => { e.preventDefault(); shut(); });
dlg.addEventListener("click", e => { if (e.target === dlg) shut(); });
addEventListener("popstate", () => { if (dlg.open) closed(); draw(); });

// The currency I last used in this group: on a trip it is the next one too.
const latest = g => list(g).filter(e => e.added_by === g.me && e.kind !== "payment").sort((a, b) => b.added_at - a.added_at)[0]?.currency || g.currency;

// Add or change an entry.
function entrySheet(g, e, start) {
  const order = here(g).map(m => m.id);
  if (e) for (const m of [e.by, ...Object.keys(e.split.of)]) if (!order.includes(m)) order.push(m);
  const usual = g.usual && Object.keys(g.usual).every(m => order.includes(m)) ? g.usual : null;
  const f = { kind: e?.kind || start?.kind || "expense", ccy: e?.currency || (start ? g.currency : latest(g)), by: e?.by || start?.by || g.me, to: start?.to, mode: "equal", on: new Set(order), shares: {}, exact: {}, hand: e?.rate_src === "manual" ? e.rate : null };
  if (e?.kind === "payment") f.to = Object.keys(e.split.of)[0];
  else if (e) {
    f.mode = e.split.mode;
    f.on = new Set(Object.keys(e.split.of));
    if (f.mode === "shares") f.shares = { ...e.split.of };
    if (f.mode === "exact") for (const [m, v] of Object.entries(e.split.of)) f.exact[m] = plain(v, e.currency);
    if (usual && f.mode === "shares" && same(e.split.of, usual)) f.mode = "usual";
  } else if (usual) { f.mode = "usual"; f.on = new Set(Object.keys(usual)); }

  const amount = h("input", { inputmode: "decimal", placeholder: "0", "aria-label": "Amount", autocomplete: "off", enterkeyhint: "next", value: e ? plain(e.amount, e.currency) : start?.amount ? plain(start.amount, g.currency) : "", oninput: show });
  const ccy = chip(f.ccy, [g.currency], v => { f.ccy = v; f.hand = null; show(); });
  const what = h("input", { placeholder: "What was it?", "aria-label": "Title", maxlength: 120, autocomplete: "off", autocapitalize: "sentences", enterkeyhint: "done", value: e?.title || "", oninput: () => { emoji.textContent = face({ kind: f.kind, title: what.value }); } });
  const emoji = h("span", {}, face({ kind: f.kind, title: e?.title || "" }));
  const date = h("input", { type: "date", value: e?.date || iso(new Date()), "aria-label": "Date", max: "2100-01-01", onchange: show });
  const why = h("div.why", { role: "alert" });
  const seg = h("div"), rate = h("div"), payer = h("div"), forWho = h("div");
  const save = h("button.go.wide", { type: "submit" }, e ? "Save" : "Add");

  // {mode, of} as it stands, for `minor`
  function split(minor) {
    if (f.kind === "payment") return { mode: "equal", of: f.to ? { [f.to]: 1 } : {} };
    const on = order.filter(m => f.on.has(m));
    if (f.mode === "usual") return { mode: "shares", of: { ...usual } };
    if (f.mode === "equal") return { mode: "equal", of: Object.fromEntries(on.map(m => [m, 1])) };
    if (f.mode === "shares") return { mode: "shares", of: Object.fromEntries(on.map(m => [m, Number(String(f.shares[m] ?? 1).replace(",", ".")) || 0])) };
    const of = {};
    for (const m of on) of[m] = f.exact[m] ? toMinor(f.exact[m], f.ccy) : 0;
    return { mode: "exact", of };
  }
  function show(rebuild) {
    const minor = toMinor(amount.value, f.ccy) || 0, group = order.concat(g.members.map(m => m.id).filter(m => !order.includes(m)));
    why.textContent = "";
    amount.style.width = Math.max(2, amount.value.length + .4) + "ch";
    amount.classList.toggle("long", amount.value.length > 8);
    // the rate
    if (f.ccy === g.currency) rate.replaceChildren();
    else if (document.activeElement?.id !== "charged") {
      const r = f.hand || (e && e.currency === f.ccy && e.date === date.value && e.rate) || guess(f.ccy, g.currency);
      const total = minor && r ? convert(minor, r, f.ccy, g.currency) : 0;
      rate.replaceChildren(h("div.card", {}, h("div.field", {}, h("label", { for: "charged" }, f.hand ? "Charged" : "About"), h("input.num", { id: "charged", inputmode: "decimal", placeholder: "0", value: total ? plain(total, g.currency) : "", autocomplete: "off",
        oninput: x => { const c = toMinor(x.target.value, g.currency); f.hand = c > 0 && minor > 0 ? c * 10 ** digits(f.ccy) / (minor * 10 ** digits(g.currency)) : null; parts_(); } }), h("span.mute", {}, g.currency))),
        h("p.note", {}, f.hand ? "At your own rate." : "At the day's rate. Type what your bank charged to use that."));
    }
    function parts_() {
      const s = split(minor), p = minor ? parts(s, minor, minor, group) : null, got = Object.fromEntries(p || []);
      for (const el of forWho.querySelectorAll("[data-m]")) el.textContent = el.dataset.m in got ? money(got[el.dataset.m], f.ccy) : "";
      const left = forWho.querySelector("[data-left]");
      if (left && s.mode === "exact") {
        const sum = Object.values(s.of).reduce((a, b) => a + (b || 0), 0), d = minor - sum;
        left.textContent = !minor || !d ? "" : d > 0 ? money(d, f.ccy) + " left" : money(d, f.ccy) + " too much";
        left.className = d ? "neg" : "";
      }
    }
    if (rebuild === true || !seg.firstChild) {
      const kind = (k, t) => h("button", { type: "button", "aria-pressed": String(f.kind === k), onclick: () => { f.kind = k; if (k === "payment" && (!f.to || f.to === f.by)) f.to = order.find(m => m !== f.by); show(true); } }, t);
      seg.replaceChildren(h("div.seg", {}, kind("expense", "Expense"), kind("payment", "Payment"), kind("income", "Money in")));
      emoji.textContent = face({ kind: f.kind, title: what.value });
      what.placeholder = f.kind === "payment" ? "Note (optional)" : "What was it?";
      const chips = (sel, set, skip) => h("div.chips", {}, order.filter(m => m !== skip).map(m => h("button.chip", { type: "button", "aria-pressed": String(sel === m), onclick: () => { set(m); show(true); } }, dot(g, m, true), you(g, m))));
      payer.replaceChildren(h("div.lab", {}, f.kind === "payment" ? "From" : f.kind === "income" ? "Who received it" : "Paid by"), chips(f.by, m => { f.by = m; if (f.to === m) f.to = order.find(x => x !== m); }));
      if (f.kind === "payment") forWho.replaceChildren(h("div.lab", {}, "To"), chips(f.to, m => { f.to = m; }, f.by));
      else {
        const mode = (k, t) => h("button", { type: "button", "aria-pressed": String(f.mode === k), onclick: () => { if (k === "usual") f.on = new Set(Object.keys(usual)); if (k === "shares" && f.mode === "usual") f.shares = { ...usual }; f.mode = k; show(true); } }, t);
        forWho.replaceChildren(h("div.lab", {}, "Split", h("span", { "data-left": "" })), h("div.seg", {}, usual && mode("usual", "Usual"), mode("equal", "Equally"), mode("shares", "Shares"), mode("exact", "Amounts")),
          h("div.card", {}, (f.mode === "usual" ? order.filter(m => m in usual) : order).map(m => {
            const on = f.on.has(m), edit = f.mode === "shares" || f.mode === "exact", bag = f.mode === "shares" ? f.shares : f.exact;
            const flip = () => { if (f.mode === "usual") return; f.on.has(m) ? f.on.delete(m) : f.on.add(m); show(true); };
            return h("div.row" + (on ? "" : ".off"), {}, h("button.grow.flip", { type: "button", "aria-pressed": String(on), onclick: flip }, f.mode !== "usual" && h("span.tick"), dot(g, m, true), h("span.cut", {}, you(g, m)), h("span.grow.num.mute.small.r", { "data-m": m })),
              edit && on && h("input.part.num", { inputmode: "decimal", "aria-label": (f.mode === "shares" ? "Shares for " : "Amount for ") + name(g, m), placeholder: f.mode === "shares" ? "1" : "0", value: bag[m] ?? (f.mode === "shares" ? 1 : ""), autocomplete: "off", oninput: x => { bag[m] = x.target.value; parts_(); }, onfocus: x => x.target.select() }));
          })));
      }
    }
    parts_();
  }
  const body = sheet(e ? (e.kind === "payment" ? "Payment" : title(e)) : "Add to " + g.name, seg, h("div.money", {}, ccy, amount), rate,
    h("div.card", {}, h("div.field.left", {}, emoji, what), h("div.field", {}, h("span", {}, "Date"), date)), payer, forWho,
    e && h("div", {}, h("p.note", {}, (/^t[0-9a-f]{32}$/.test(e.id) ? "From Tricount" : `Added by ${you(g, e.added_by)}`) + (e.changed_by ? `, changed by ${you(g, e.changed_by)}` : "") + "."), h("button.link.bad", { type: "button", onclick: () => { change({ op: "del_entry", group: g.id, entry: e.id }); shut(); toast("Deleted", "Undo", () => change({ op: "put_entry", group: g.id, entry: draft(e) })); } }, "Delete")),
    why, h("div.save", {}, save));
  show(true);
  body.onsubmit = x => {
    x.preventDefault();
    const minor = toMinor(amount.value, f.ccy);
    const bad = t => { why.textContent = t; };
    if (!(minor > 0)) { amount.focus(); return bad("Enter an amount"); }
    if (minor > 1e13) return bad("That's too much");
    if (!digits(f.ccy) && /[.,]\d{1,2}$/.test(amount.value.trim())) { amount.focus(); return bad(`${f.ccy} has no cents. Is the currency right?`); }
    const s = split(minor);
    if (!parts(s, minor, minor, order)) return bad(f.kind === "payment" ? "Choose who it went to" : s.mode === "exact" ? "The parts don't add up to the amount" : "Choose who it is for");
    if (f.ccy !== g.currency && !f.hand && !guess(f.ccy, g.currency) && S.rates) return bad("No rate for this currency. Type what it was in " + g.currency + ".");
    const n = { id: e?.id || id(), kind: f.kind, title: what.value.trim(), note: e?.note || "", amount: minor, currency: f.ccy, date: date.value || iso(new Date()), by: f.by, split: s };
    if (f.hand && f.ccy !== g.currency) Object.assign(n, { rate: f.hand, rate_src: "manual" });
    S.recent = [f.ccy, ...S.recent.filter(c => c !== f.ccy)].slice(0, 4);
    change({ op: "put_entry", group: g.id, entry: n });
    shut();
  };
  if (!e && !start) amount.focus();
}
const same = (a, b) => Object.keys(a).length === Object.keys(b).length && Object.keys(a).every(k => a[k] === b[k]);
function draft(e) {
  const { id, kind, title, note, amount, currency, date, by, split, rate, rate_src } = e;
  return { id, kind, title, note: note || "", amount, currency, date, by, split, ...(rate_src === "manual" ? { rate, rate_src } : {}) };
}

function newGroup() {
  const nm = h("input", { placeholder: "Flat, Japan 2027, Sunday dinner", maxlength: 60, "aria-label": "Group name", autocapitalize: "sentences", enterkeyhint: "next" });
  const mine = h("input", { value: S.name, maxlength: 40, "aria-label": "Your name", autocomplete: "given-name" });
  let ccy = Object.values(S.groups)[0]?.currency || (S.rates && navigator.language.endsWith("HK") ? "HKD" : "EUR");
  const others = h("div.card"), why = h("div.why", { role: "alert" });
  const line = () => h("div.field.left", {}, h("input", { placeholder: "Name", maxlength: 40, "aria-label": "Another person", autocapitalize: "words", oninput: x => { if (x.target.value && x.target.parentNode === others.lastChild) others.append(line()); } }));
  others.append(line());
  sheet("New group", h("div.card", {}, h("div.field.left", {}, nm), h("div.field", {}, h("span", {}, "Currency"), pick(ccy, [ccy], v => { ccy = v; })), h("div.field", {}, h("span", {}, "Your name"), mine)),
    h("div.lab", {}, "Who else?"), others, h("p.note", {}, "You can also skip this: people add themselves with the link."), h("button.link", { type: "button", onclick: () => { onshut = () => tricountSheet(); shut(); } }, "Bring a Tricount here"), why, h("div.save", {}, h("button.go.wide", { type: "submit" }, "Make the group"))).onsubmit = x => {
    x.preventDefault();
    if (/tricount\.com\//.test(nm.value)) { const l = nm.value; onshut = () => tricountSheet(l); return shut(); }
    if (!nm.value.trim()) { nm.focus(); why.textContent = "Give the group a name"; return; }
    if (!mine.value.trim()) { mine.focus(); why.textContent = "Say your name"; return; }
    const me = id(), g = id();
    const names = [...others.querySelectorAll("input")].map(i => i.value.trim()).filter(Boolean);
    if (!S.name) S.name = mine.value.trim();
    onshut = () => to(S.groups[g]);
    change({ op: "new_group", group: g, name: nm.value.trim(), emoji: "", currency: ccy, me, members: [{ id: me, name: mine.value.trim() }, ...names.map(n => ({ id: id(), name: n }))] });
    shut();
  };
  nm.focus();
}

// A Tricount, by its share link: see what it is, say who you are, done.
function tricountSheet(start) {
  const paste = h("input", { placeholder: "https://tricount.com/t…", "aria-label": "Tricount link", inputmode: "url", autocapitalize: "off", autocomplete: "off", value: typeof start === "string" ? start : "" });
  const why = h("div.why", { role: "alert" }), found = h("div"), go = h("button.go.wide", { type: "submit" }, "Read it");
  let working = false;
  const ask = async (label, body, then) => {
    if (working) return;
    working = go.disabled = true;
    why.textContent = "";
    const was = go.textContent;
    go.textContent = label;
    try { then(await api("/api/tricount", body, 60000)); } catch (e) { why.textContent = e.status ? e.message : "No answer. Check your connection and try again."; }
    working = go.disabled = false;
    if (go.textContent === label) go.textContent = was;
  };
  const take = (t, me) => ask("Bringing it here…", { link: paste.value, group: t.group, me }, async () => {
    await sync();
    onshut = () => to(S.groups[t.group]);
    shut();
    toast(`${t.entries} expenses are here`);
  });
  sheet("Bring a Tricount", h("p.note", {}, "In Tricount, open it, tap Share and copy the link. Every expense comes along, and Tricount itself isn't changed."), h("div.card", {}, h("div.field.left", {}, paste)), found, why, h("div.save", {}, go)).onsubmit = x => {
    x.preventDefault();
    if (!paste.value.trim()) return paste.focus();
    ask("Reading…", { link: paste.value }, t => {
      t.group = id();
      go.parentNode.remove();
      found.replaceChildren(h("h2", {}, `${t.title} · ${t.entries} expenses in ${t.currency}`), h("div.lab", {}, "Which one are you?"),
        h("div.card", {}, t.people.map((p, i) => h("button.row", { type: "button", onclick: () => { found.lastChild.className = "card busy"; take(t, p.id).then(() => { found.lastChild.className = "card"; }); } }, h("span.dot", { bg: COLORS[i % COLORS.length] }, [...p.name][0]?.toUpperCase() || "?"), h("span.grow.t.cut", {}, p.name)))));
    });
  };
  if (!paste.value) paste.focus();
}

const link = g => location.origin + "/g/" + g.token;
async function copy(text) {
  try { await navigator.clipboard.writeText(text); toast("Copied"); } catch { toast("Select the link and copy it"); }
}
function shareSheet(g) {
  if (!g.token) return toast("The link is ready once you're online");
  sheet("Invite to " + g.name, h("p.note", {}, "Anyone with this link can open the group, pick their name and add expenses. No account needed."), h("div.box", {}, link(g)),
    navigator.share && h("button.go.wide", { type: "button", onclick: () => navigator.share({ title: g.name, text: `Our shared expenses: ${g.name}`, url: link(g) }).catch(() => {}) }, "Send the link"),
    h("button.go.wide" + (navigator.share ? ".quiet" : ""), { type: "button", onclick: () => copy(link(g)) }, "Copy the link"),
    h("button.link", { type: "button", onclick: x => { if (sure(x.target, "Tap again: the old link stops working")) { change({ op: "new_link", group: g.id }); shut(); toast("The old link no longer works"); } } }, "Make a new link"));
}
// a button that asks once before it does something that can't be undone
function sure(b, text) {
  if (b.dataset.sure) return true;
  b.dataset.sure = 1;
  b.textContent = text;
  return false;
}

function groupSheet(g) {
  const nm = h("input", { value: g.name, maxlength: 60, "aria-label": "Group name" }), em = h("input", { value: g.emoji, maxlength: 8, placeholder: groupFace(g), "aria-label": "Emoji" });
  let ccy = g.currency;
  const people = here(g), names = {}, weights = {}, used = new Set(list(g).flatMap(e => [e.by, ...Object.keys(e.owed)])), dropped = new Set();
  const why = h("div.why", { role: "alert" }), box = h("div.card"), usual = h("div"), fresh = h("input", { placeholder: "Add someone", maxlength: 40, "aria-label": "Add someone", autocapitalize: "words" });
  for (const m of people) {
    const row = h("div.field.left", {}, dot(g, m.id, true), names[m.id] = h("input", { value: m.name, maxlength: 40, "aria-label": "Name" }), h("span.mute.small", {}, m.id === g.me ? "you" : m.joined ? "" : "not joined yet"), m.id !== g.me && !used.has(m.id) && h("button.link.bad.small", { type: "button", onclick: () => { dropped.add(m.id); row.remove(); } }, "Remove"));
    box.append(row);
  }
  box.append(h("div.field.left", {}, h("span.dot.s", { bg: "var(--mute)" }, "+"), fresh));
  let own = !!g.usual;
  const showUsual = () => usual.replaceChildren(h("div.seg", {}, h("button", { type: "button", "aria-pressed": String(!own), onclick: () => { own = false; showUsual(); } }, "Equal"), h("button", { type: "button", "aria-pressed": String(own), onclick: () => { own = true; showUsual(); } }, "By shares")),
    own ? h("div.card", {}, people.map(m => h("div.field", {}, h("span.grow.cut", {}, you(g, m.id)), weights[m.id] ||= h("input.part.num", { inputmode: "decimal", value: g.usual?.[m.id] ?? (g.usual ? 0 : 1), "aria-label": "Shares for " + m.name })))) : "");
  showUsual();
  sheet("Settings", h("div.card", {}, h("div.field.left", {}, nm), h("div.field", {}, h("span", {}, "Emoji"), em), h("div.field", {}, h("span", {}, "Currency"), pick(ccy, [ccy], v => { ccy = v; why.textContent = v !== g.currency ? "Everything is converted again, each expense at its own day's rate." : ""; }))),
    h("div.lab", {}, "People"), box, h("div.lab", {}, "New expenses are split"), usual, h("p.note", {}, own ? "For example 60 and 40, or 2 and 1." : ""),
    g.tricount && [h("div.lab", {}, "Tricount"), h("p.note", {}, g.tricount.why ? g.tricount.why : "New expenses there show up here within a few hours. What you add here isn't sent there."),
      h("div", {}, h("button.link", { type: "button", onclick: async x => {
        const b = x.target;
        if (b.disabled) return;
        b.disabled = true;
        b.textContent = "Reading…";
        try {
          const c = await api("/api/tricount", { group: g.id }, 60000), n = c.added + c.changed + c.removed;
          b.textContent = n ? `${n} ${n === 1 ? "change" : "changes"} came in` : "Nothing new there";
          sync();
        } catch (e) { b.textContent = "Try again"; toast(e.status ? e.message : "No answer. Check your connection."); }
        b.disabled = false;
      } }, "Read it now"), h("button.link", { type: "button", onclick: x => { if (sure(x.target, "Tap again: led is then on its own")) { change({ op: "stop_tricount", group: g.id }); shut(); } } }, "Stop reading it"))],
    h("div", {}, h("button.link", { type: "button", onclick: () => csv(g) }, "Export as CSV"), h("button.link.bad", { type: "button", onclick: x => { if (sure(x.target, "Tap again to leave")) { onshut = () => to(); change({ op: "leave", group: g.id }); shut(); } } }, "Leave the group")),
    why, h("div.save", {}, h("button.go.wide", { type: "submit" }, "Save"))).onsubmit = x => {
    x.preventDefault();
    const ops = [];
    for (const m of people) {
      if (dropped.has(m.id)) ops.push({ op: "del_member", group: g.id, member: m.id });
      else if (names[m.id].value.trim() && names[m.id].value.trim() !== m.name) ops.push({ op: "put_member", group: g.id, member: m.id, name: names[m.id].value.trim() });
    }
    if (fresh.value.trim()) ops.push({ op: "put_member", group: g.id, member: id(), name: fresh.value.trim() });
    let u = null;
    if (own) {
      u = {};
      for (const m of people) if (!dropped.has(m.id)) { const v = Number(weights[m.id].value.replace(",", ".")); if (!(v >= 0)) { why.textContent = "Shares are numbers, like 2 and 1"; return; } if (v) u[m.id] = v; }
      if (!Object.keys(u).length) { why.textContent = "Give someone a share"; return; }
    }
    if (!nm.value.trim()) { why.textContent = "Give the group a name"; return; }
    if (nm.value.trim() !== g.name || em.value.trim() !== g.emoji || ccy !== g.currency || JSON.stringify(u) !== JSON.stringify(g.usual)) ops.push({ op: "put_group", group: g.id, name: nm.value.trim(), emoji: em.value.trim(), currency: ccy, usual: u });
    if (ops.length) change(...ops);
    shut();
  };
}

function csv(g) {
  const cell = v => /[",\n]/.test(v = String(v)) || /^[=+@-]/.test(v) && isNaN(v) ? `"${v.replace(/^([=+@-])/, "'$1").replace(/"/g, '""')}"` : v;
  const head = ["Date", "Title", "Kind", "Paid by", "Amount", "Currency", "Rate", "Total " + g.currency, ...g.members.map(m => m.name)];
  const rows = list(g).sort((a, b) => a.date < b.date ? -1 : 1).map(e => [e.date, e.title, e.kind, name(g, e.by), plain(e.amount, e.currency), e.currency, e.rate, plain(e.total, g.currency), ...g.members.map(m => m.id in e.owed ? plain(e.owed[m.id], g.currency) : "")]);
  const file = new File(["\ufeff" + [head, ...rows].map(r => r.map(cell).join(",")).join("\r\n")], g.name.replace(/[^\p{L}\p{N} _-]/gu, "") + ".csv", { type: "text/csv" });
  if (standalone() && navigator.canShare?.({ files: [file] })) return navigator.share({ files: [file] }).catch(() => {});
  const a = h("a", { href: URL.createObjectURL(file), download: file.name });
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 9000);
}

// ---- you, and installing ----------------------------------------------------------------
const standalone = () => navigator.standalone || matchMedia("(display-mode: standalone)").matches;
const apple = /iPhone|iPad/.test(navigator.userAgent) || (navigator.maxTouchPoints > 1 && /Mac/.test(navigator.platform));
let prompt_ = null;
addEventListener("beforeinstallprompt", e => { e.preventDefault(); prompt_ = e; draw(); });
const personal = () => location.origin + "/u/" + S.key;
function meSheet() {
  const nm = h("input", { value: S.name, maxlength: 40, "aria-label": "Your name" });
  sheet("You", h("div.card", {}, h("div.field", {}, h("span", {}, "Name"), nm)),
    !standalone() && h("button.go.wide", { type: "button", onclick: install }, "Put led on your home screen"),
    h("div.lab", {}, "Your personal link"), h("div.box", {}, personal()), h("p.note", {}, "Opens your groups on another device. It works like a password, so keep it to yourself."),
    h("button.go.quiet.wide", { type: "button", onclick: () => copy(personal()) }, "Copy my link"),
    h("div.lab", {}, "Got a group's link?"), h("div.card", {}, h("div.field.left", {}, h("input", { placeholder: "Paste it here", "aria-label": "Group link", oninput: x => { const m = x.target.value.match(/\/g\/([\w-]{22})/); if (m) { onshut = () => enter(m[1]); shut(); } } }))),
    h("div.save", {}, h("button.go.wide", { type: "submit" }, "Done"))).onsubmit = x => {
    x.preventDefault();
    const n = nm.value.trim();
    if (n && n !== S.name) change({ op: "my_name", name: n });
    shut();
  };
}
function installHint() {
  if (standalone() || S.hint > 2 || !(apple || prompt_) || !Object.keys(S.groups).length) return null;
  return h("div.empty", {}, h("p", {}, "Keep led on your home screen: it opens at once, and works offline."), h("button.go.quiet", { onclick: install }, "Install"), h("button.link.small", { onclick: () => { S.hint = 9; keep(); draw(); } }, "Not now"));
}
async function install() {
  if (prompt_) { prompt_.prompt(); prompt_ = null; return; }
  // An iPhone gives the installed app its own storage, so it has to start at the
  // personal link: the address bar and the manifest both say so while this is open.
  $("#manifest").href = `/u/${S.key}/app.webmanifest`;
  sheet("Put led on your home screen", apple
    ? h("ol", {}, h("li", {}, "Tap the Share button in Safari (a square with an arrow)."), h("li", {}, "Choose “Add to Home Screen”, then “Add”."), h("li", {}, "Open led from its new icon. Your groups are already there."))
    : h("ol", {}, h("li", {}, "Open your browser's menu."), h("li", {}, "Choose “Install” or “Add to home screen”.")),
    h("div.save", {}, h("button.go.wide", { type: "button", onclick: shut }, "Done")));
  history.replaceState({ sheet: 1 }, "", "/u/" + S.key + location.hash);
}

// ---- coming in by a link ------------------------------------------------------------------
let joining = null;
async function enter(token) {
  joining = { token };
  draw();
  try { joining.g = await api("/api/peek/" + token); } catch (e) { joining.why = e.status ? e.message : "You're offline. Try again when you have a connection."; }
  // already in it
  if (joining.g && S.groups[joining.g.group]) { const g = S.groups[joining.g.group]; joining = null; to(g); return draw(); }
  draw();
}
function joinPage() {
  const j = joining, stop = () => { joining = null; to(); draw(); };
  if (!j.g) return door(j.why ? "This didn't work" : "Opening…", j.why, j.why && S.key && h("button.go.quiet", { onclick: stop }, "My groups"));
  const take = async who => {
    try {
      const r = await api("/api/join", { link: j.token, ...who });
      S.key = r.key;
      keep();
      await sync();
      joining = null;
      out = false;
      history.replaceState(null, "", "/#/g/" + r.group);
      draw();
      rates();
    } catch (e) { toast(e.message); }
  };
  const nm = h("input", { placeholder: "Your name", maxlength: 40, "aria-label": "Your name", autocomplete: "given-name", value: S.name, enterkeyhint: "go" });
  return h("div", {}, h("header.top", {}, h("div.in", {}, h("div.hero", {}, h("span", {}, "You're invited to"), h("strong.long", {}, j.g.name)))),
    h("div.page", {}, h("div.in", {}, h("h2", {}, "Who are you?"),
      h("div.card", {}, j.g.members.map((m, i) => h("button.row", { onclick: () => take({ member: m.id }) }, h("span.dot", { bg: COLORS[i % COLORS.length] }, [...m.name][0].toUpperCase()), h("span.grow.t.cut", {}, m.name), m.taken && h("span.small.mute", {}, "already joined")))),
      h("h2", {}, "Not on the list?"), h("form", { onsubmit: x => { x.preventDefault(); if (nm.value.trim()) take({ name: nm.value.trim() }); else nm.focus(); } }, h("div.card", {}, h("div.field.left", {}, nm, h("button.link", { type: "submit" }, "Join")))))));
}
const door = (t, ...kids) => h("div", {}, h("header.top", {}, h("div.in", {}, h("div.hero", {}, h("strong", {}, "led")))), h("div.page", {}, h("div.empty.in", {}, h("img", { src: "/icon-192.png", alt: "" }), h("h2", {}, t), kids)));
const doorPage = () => started ? door("Shared expenses, simply", h("p", {}, "Open the link a friend sent you, and you're in."), h("p.small", {}, "Been here before? Open your personal link.")) : h("div");

let toasts = 0;
function toast(text, act, run) {
  const t = $("#toast");
  // over the open sheet, which covers everything else
  (dlg.open ? dlg : document.body).append(t);
  t.replaceChildren(h("span", {}, text), act ? h("button", { onclick: () => { t.className = ""; run(); } }, act) : "");
  t.className = "on";
  clearTimeout(toasts);
  toasts = setTimeout(() => { t.className = ""; }, act ? 7000 : 3500);
}

// ---- start ----------------------------------------------------------------------------------
let started = false;
async function start() {
  const [, kind, token] = location.pathname.match(/^\/([gu])\/([\w-]{22})$/) || [];
  if (kind === "u") {
    if (S.key && S.key !== token && Object.keys(S.groups).length && !confirm_(token)) { /* asked on the page */ }
    else if (S.key !== token) Object.assign(S, { key: token, groups: {}, queue: [] });
    if (!standalone()) history.replaceState(null, "", "/" + location.hash);
    keep();
  }
  if (kind === "g") {
    history.replaceState(null, "", "/");
    // find out who this is first: Safari may have dropped its storage but kept the cookie
    if (!S.key) await sync();
    started = true;
    return enter(token);
  }
  if (S.key) { started = true; draw(); }
  await sync();
  started = true;
  draw();
  rates();
}
// Someone else's personal link was opened on a device that has groups.
function confirm_(token) {
  setTimeout(() => sheet("Switch person?", h("p.note", {}, `This device has ${S.name || "someone"}'s groups. The link you opened belongs to another person.`),
    h("button.go.wide", { type: "button", onclick: () => { Object.assign(S, { key: token, groups: {}, queue: [], name: "" }); keep(); shut(); sync(); } }, "Switch to the link's person"),
    h("button.go.quiet.wide", { type: "button", onclick: shut }, "Stay as " + (S.name || "I am"))), 0);
  return false;
}
addEventListener("hashchange", () => { scrollTo(0, 0); draw(); });
addEventListener("online", sync);
document.addEventListener("visibilitychange", () => { if (!document.hidden && started) { sync(); rates(); } });
wide.addEventListener("change", draw);
addEventListener("keydown", e => {
  if (dlg.open || e.ctrlKey || e.metaKey || e.altKey || /INPUT|SELECT/.test(document.activeElement.tagName)) return;
  if (e.key === "n") { const { g } = route(); e.preventDefault(); if (g) entrySheet(g); else if (S.key) newGroup(); }
});
if ("serviceWorker" in navigator) {
  const had = !!navigator.serviceWorker.controller;
  navigator.serviceWorker.register("/sw.js").catch(() => {});
  // a newer page is ready: take it now, unless someone is in the middle of something
  navigator.serviceWorker.addEventListener("controllerchange", () => { if (had && !dlg.open && !joining) location.reload(); });
}
start();
