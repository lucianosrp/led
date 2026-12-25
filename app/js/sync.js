// A change shows at once: it goes in a queue that is sent when there is a
// connection. The server's answer then replaces what was only a guess.

import { keep, on, price, saved, ui } from "./state.js";

const AT_ONCE = 200;
const seconds = () => Math.floor(Date.now() / 1000);

// What each change does here before the server has seen it. The rest (a new
// link) only the server can do.
const changes = {
  new_group(o) {
    const { name, emoji, currency, me } = o;
    const members = o.members.map((m) => ({ ...m }));
    saved.groups[o.group] ||= { id: o.group, name, emoji, currency, usual: null, rev: 0, at: seconds(), me, members, entries: {} };
  },
  my_name(o) {
    saved.name = o.name;
  },
  put_group(o, g) {
    Object.assign(g, { name: o.name, emoji: o.emoji, currency: o.currency, usual: o.usual });
  },
  put_member(o, g) {
    const m = g.members.find((m) => m.id === o.member);
    if (m) m.name = o.name;
    else g.members.push({ id: o.member, name: o.name });
  },
  del_member(o, g) {
    const m = g.members.find((m) => m.id === o.member);
    if (m) m.gone = true;
  },
  sit(o, g) {
    g.me = o.member;
  },
  stop_tricount(o, g) {
    g.tricount = null;
  },
  leave(o) {
    delete saved.groups[o.group];
  },
  put_entry(o, g) {
    const was = g.entries[o.entry.id];
    const who = { added_by: was?.added_by || g.me, added_at: was?.added_at || seconds(), changed_by: was && g.me, auto: was?.auto };
    g.entries[o.entry.id] = price(g, { ...who, ...structuredClone(o.entry), wait: true });
  },
  del_entry(o, g) {
    delete g.entries[o.entry];
  },
};

function local(o) {
  const g = saved.groups[o.group];
  if (g || o.op === "new_group" || o.op === "my_name") changes[o.op]?.(o, g);
}

export function change(...ops) {
  for (const o of ops) {
    local(o);
    saved.queue.push(o);
  }
  keep();
  on.draw();
  return sync();
}

// An error has a `status` when it is the server that said no.
export async function api(path, body, wait) {
  const headers = { Accept: "application/json" };
  if (saved.key) headers.Authorization = "Bearer " + saved.key;
  if (body) headers["Content-Type"] = "application/json";
  const signal = AbortSignal.timeout?.(wait || 20000);
  const r = await fetch(path, { method: body ? "POST" : "GET", headers, body: body && JSON.stringify(body), signal });
  const v = await r.json().catch(() => ({}));
  if (!r.ok) throw Object.assign(new Error(v.error || "The server had a problem"), { status: r.status });
  return v;
}

// Take the server's answer to `ops`. Gives why some were refused.
function take(r, ops) {
  saved.key = r.key;
  saved.name = r.name;
  saved.queue.splice(0, ops.length);
  for (const { i } of r.refused) {
    const { op, group } = ops[i];
    // what this device made of it was wrong: ask for that group again, whole
    if (op === "new_group") delete saved.groups[group];
    else if (saved.groups[group]) {
      saved.groups[group].rev = 0;
      again = true;
    }
  }
  for (const g of r.gone) delete saved.groups[g];
  for (const { net, ...g } of r.groups) {
    const entries = g.full ? {} : saved.groups[g.id]?.entries || {};
    for (const e of g.entries) {
      if (e.gone) delete entries[e.id];
      else entries[e.id] = e;
    }
    saved.groups[g.id] = { ...g, entries };
  }
  // what was changed while this was on its way
  saved.queue.forEach(local);
  return r.refused.map((x) => x.why);
}

let busy = false;
let again = false;
let timer = 0;

// Send what waits, and take what is new; every few seconds while it is looked at.
export async function sync() {
  if (busy) {
    again = true;
    return;
  }
  busy = true;
  clearTimeout(timer);
  const ops = saved.queue.slice(0, AT_ONCE);
  const since = {};
  for (const g of Object.values(saved.groups)) if (g.rev) since[g.id] = g.rev;
  const was = { offline: ui.offline, out: ui.out };
  let news = false;
  let refused = [];
  try {
    const r = await api("/api/sync", { since, ops });
    news = ops.length > 0 || r.groups.length > 0 || r.gone.length > 0 || r.key !== saved.key;
    refused = take(r, ops);
    ui.out = ui.offline = false;
    if (news) keep();
  } catch (e) {
    if (e.status === 401) ui.out = true;
    else ui.offline = true;
  }
  busy = false;
  if (news || was.offline !== ui.offline || was.out !== ui.out) on.draw();
  refused.forEach((why) => on.say(why));
  if (!ui.out && (again || (!ui.offline && saved.queue.length))) {
    again = false;
    return sync();
  }
  again = false;
  if (!document.hidden && !ui.out) timer = setTimeout(sync, ui.offline ? 8000 : 5000);
}

export async function rates() {
  if (!saved.key || (saved.rates && Date.now() - saved.ratesAt < 6 * 3600e3)) return;
  try {
    saved.rates = await api("/api/rates");
    saved.ratesAt = Date.now();
    keep();
    on.draw();
  } catch {
    // the old ones do until there is a connection
  }
}
