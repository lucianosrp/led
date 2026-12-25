// Making a group, bringing one from Tricount, inviting, settings and CSV.

import { card, choice, dot, field, groupFace, h, label, letter, line, link, note, plain } from "./look.js";
import { isInstalled } from "./me.js";
import { goTo } from "./pages.js";
import { careful, complaint, foot, pick, sheet, shut, toast } from "./sheet.js";
import { here, id, list, name, saved, you } from "./state.js";
import { api, change, sync } from "./sync.js";

export function newGroup() {
  const called = h("input", {
    "aria-label": "Group name",
    placeholder: "Flat, Japan 2027, Sunday dinner",
    maxlength: 60,
    autocapitalize: "sentences",
    enterkeyhint: "next",
  });
  const mine = h("input", { "aria-label": "Your name", value: saved.name, maxlength: 40, autocomplete: "given-name" });
  let currency = Object.values(saved.groups)[0]?.currency || (saved.rates && navigator.language.endsWith("HK") ? "HKD" : "EUR");
  const why = complaint();
  const others = card();
  // there is always an empty line for one more
  const another = () => {
    const el = h("input", { "aria-label": "Another person", placeholder: "Name", maxlength: 40, autocapitalize: "words" });
    el.addEventListener("input", () => {
      if (el.value && el.parentNode === others.lastChild) others.append(another());
    });
    return line(el);
  };
  others.append(another());
  const currencies = pick(currency, [currency], (v) => {
    currency = v;
  });

  function submit() {
    const title = called.value.trim();
    const myName = mine.value.trim();
    if (/tricount\.com\//.test(title)) return shut(() => tricountSheet(title));
    if (!title || !myName) {
      why.textContent = title ? "Say your name" : "Give the group a name";
      return (title ? mine : called).focus();
    }
    const names = [...others.querySelectorAll("input")].map((el) => el.value.trim()).filter(Boolean);
    const members = [myName, ...names].map((name) => ({ id: id(), name }));
    const group = id();
    saved.name ||= myName;
    change({ op: "new_group", group, name: title, emoji: "", currency, me: members[0].id, members });
    shut(() => goTo(saved.groups[group]));
  }
  sheet(
    "New group",
    [
      card(line(called), field("Currency", currencies), field("Your name", mine)),
      label("Who else?"),
      others,
      note("You can also skip this: people add themselves with the link."),
      link("Bring a Tricount here", () => shut(() => tricountSheet())),
      why,
      foot("Make the group"),
    ],
    submit,
  );
  called.focus();
}

// A Tricount, by its share link: see what it is, say who you are, done.
export function tricountSheet(start) {
  const paste = h("input", {
    "aria-label": "Tricount link",
    placeholder: "https://tricount.com/t…",
    inputmode: "url",
    autocapitalize: "off",
    autocomplete: "off",
    value: start || "",
  });
  const why = complaint();
  const found = h("div");
  const save = foot("Read it");
  const button = save.firstChild;

  async function ask(waiting, body) {
    const text = button.textContent;
    button.disabled = true;
    button.textContent = waiting;
    why.textContent = "";
    try {
      return await api("/api/tricount", { link: paste.value, ...body }, 60000);
    } catch (e) {
      why.textContent = e.status ? e.message : "No answer. Check your connection and try again.";
    } finally {
      button.disabled = false;
      button.textContent = text;
    }
  }

  async function submit() {
    if (button.disabled) return;
    if (!paste.value.trim()) return paste.focus();
    const t = await ask("Reading…");
    if (!t) return;
    save.remove();
    const group = id();
    const people = card();
    let taking = false;
    const take = async (me) => {
      if (taking) return;
      taking = true;
      people.className = "card busy";
      const done = await ask("", { group, me });
      if (done) {
        await sync();
        shut(() => goTo(saved.groups[group]));
        toast(`${t.entries} expenses are here`);
      }
      people.className = "card";
      taking = false;
    };
    const one = (p, i) =>
      h("button.row", { type: "button", onclick: () => take(p.id) }, letter(i, p.name), h("span.grow.t.cut", {}, p.name));
    people.append(...t.people.map(one));
    found.replaceChildren(h("h2", {}, `${t.title} · ${t.entries} expenses in ${t.currency}`), label("Which one are you?"), people);
  }
  const how = "In Tricount, open it, tap Share and copy the link. Every expense comes along, and Tricount itself isn't changed.";
  sheet("Bring a Tricount", [note(how), card(line(paste)), found, why, save], submit);
  if (!paste.value) paste.focus();
}

// ---- its link -------------------------------------------------------------------

export async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    toast("Copied");
  } catch {
    toast("Select the link and copy it");
  }
}

export function shareSheet(g) {
  if (!g.token) return toast("The link is ready once you're online");
  const url = location.origin + "/g/" + g.token;
  const send = () => navigator.share({ title: g.name, text: `Our shared expenses: ${g.name}`, url }).catch(() => {});
  const renew = () => {
    change({ op: "new_link", group: g.id });
    shut();
    toast("The old link no longer works");
  };
  sheet("Invite to " + g.name, [
    note("Anyone with this link can open the group, pick their name and add expenses. No account needed."),
    h("div.box", {}, url),
    navigator.share && h("button.go.wide", { type: "button", onclick: send }, "Send the link"),
    h("button.go.wide" + (navigator.share ? ".quiet" : ""), { type: "button", onclick: () => copy(url) }, "Copy the link"),
    careful("Make a new link", "Tap again: the old link stops working", renew),
  ]);
}

// ---- settings ---------------------------------------------------------------------

export function groupSheet(g) {
  const people = here(g);
  const called = h("input", { "aria-label": "Group name", value: g.name, maxlength: 60 });
  const emoji = h("input", { "aria-label": "Emoji", value: g.emoji, maxlength: 8, placeholder: groupFace(g) });
  const fresh = h("input", { "aria-label": "Add someone", placeholder: "Add someone", maxlength: 40, autocapitalize: "words" });
  const why = complaint();
  let currency = g.currency;
  const currencies = pick(currency, [currency], (v) => {
    currency = v;
    why.textContent = v === g.currency ? "" : "Everything is converted again, each expense at its own day's rate.";
  });

  // the people: another name, or away with them if nothing was ever theirs
  const names = {};
  const dropped = new Set();
  const used = new Set(list(g).flatMap((e) => [e.by, ...Object.keys(e.owed)]));
  const person = (m) => {
    names[m.id] = h("input", { "aria-label": "Name", value: m.name, maxlength: 40 });
    const state = m.id === g.me ? "you" : m.joined ? "" : "not joined yet";
    const drop = () => {
      dropped.add(m.id);
      row.remove();
    };
    const remove = m.id !== g.me && !used.has(m.id) && h("button.link.bad.small", { type: "button", onclick: drop }, "Remove");
    const row = line(dot(g, m.id, true), names[m.id], h("span.mute.small", {}, state), remove);
    return row;
  };

  // how new expenses are split
  const weights = {};
  let byShares = !!g.usual;
  const usual = h("div");
  const weight = (m) => {
    const now = g.usual ? (g.usual[m.id] ?? 0) : 1;
    weights[m.id] ||= h("input.part.num", { "aria-label": "Shares for " + m.name, inputmode: "decimal", value: now });
    return h("div.field", {}, h("span.grow.cut", {}, you(g, m.id)), weights[m.id]);
  };
  function showUsual() {
    const options = [
      [false, "Equal"],
      [true, "By shares"],
    ];
    const chosen = (v) => {
      byShares = v;
      showUsual();
    };
    const shares = byShares && [card(people.map(weight)), note("For example 60 and 40, or 2 and 1.")];
    usual.replaceChildren(h("div", {}, choice(options, byShares, chosen), shares));
  }
  showUsual();

  // {member: shares}, null for equal parts, or undefined when something is wrong with them
  function shares() {
    if (!byShares) return null;
    const all = people.filter((m) => !dropped.has(m.id)).map((m) => [m.id, Number(weights[m.id].value.replace(",", "."))]);
    if (all.some(([, v]) => !(v >= 0))) why.textContent = "Shares are numbers, like 2 and 1";
    else if (!all.some(([, v]) => v)) why.textContent = "Give someone a share";
    else return Object.fromEntries(all.filter(([, v]) => v));
  }

  function submit() {
    const ops = [];
    for (const m of people) {
      const name = names[m.id].value.trim();
      if (dropped.has(m.id)) ops.push({ op: "del_member", group: g.id, member: m.id });
      else if (name && name !== m.name) ops.push({ op: "put_member", group: g.id, member: m.id, name });
    }
    if (fresh.value.trim()) ops.push({ op: "put_member", group: g.id, member: id(), name: fresh.value.trim() });
    const now = { name: called.value.trim(), emoji: emoji.value.trim(), currency, usual: shares() };
    if (now.usual === undefined) return;
    if (!now.name) {
      why.textContent = "Give the group a name";
      return;
    }
    const was = { name: g.name, emoji: g.emoji, currency: g.currency, usual: g.usual };
    if (Object.keys(now).some((k) => JSON.stringify(now[k]) !== JSON.stringify(was[k]))) ops.push({ op: "put_group", group: g.id, ...now });
    if (ops.length) change(...ops);
    shut();
  }

  const leave = () => {
    change({ op: "leave", group: g.id });
    shut(() => goTo());
  };
  sheet(
    "Settings",
    [
      card(line(called), field("Emoji", emoji), field("Currency", currencies)),
      label("People"),
      card(people.map(person), line(h("span.dot.s", { css: { background: "var(--mute)" } }, "+"), fresh)),
      label("New expenses are split"),
      usual,
      g.tricount && tricountSettings(g),
      h(
        "div",
        {},
        link("Export as CSV", () => csv(g)),
        careful("Leave the group", "Tap again to leave", leave, true),
      ),
      why,
      foot("Save"),
    ],
    submit,
  );
}

function tricountSettings(g) {
  const again = async () => {
    if (read.disabled) return;
    read.disabled = true;
    read.textContent = "Reading…";
    try {
      const { added, changed, removed } = await api("/api/tricount", { group: g.id }, 60000);
      const n = added + changed + removed;
      read.textContent = n ? `${n} ${n === 1 ? "change" : "changes"} came in` : "Nothing new there";
      sync();
    } catch (e) {
      read.textContent = "Try again";
      toast(e.status ? e.message : "No answer. Check your connection.");
    }
    read.disabled = false;
  };
  const read = link("Read it now", again);
  const stop = () => {
    change({ op: "stop_tricount", group: g.id });
    shut();
  };
  const state = g.tricount.why || "New expenses there show up here within a few hours. What you add here isn't sent there.";
  return [label("Tricount"), note(state), h("div", {}, read, careful("Stop reading it", "Tap again: led is then on its own", stop))];
}

function csv(g) {
  // a spreadsheet would run a cell that starts like a formula
  const cell = (v) => {
    const text = String(v);
    const safe = /^[=+@-]/.test(text) && isNaN(text) ? "'" + text : text;
    return /[",\n]/.test(safe) || safe !== text ? `"${safe.replace(/"/g, '""')}"` : safe;
  };
  const people = g.members.map((m) => m.name);
  const head = ["Date", "Title", "Kind", "Paid by", "Amount", "Currency", "Rate", "Total " + g.currency, ...people];
  const row = (e) => {
    const owed = g.members.map((m) => (m.id in e.owed ? plain(e.owed[m.id], g.currency) : ""));
    return [e.date, e.title, e.kind, name(g, e.by), plain(e.amount, e.currency), e.currency, e.rate, plain(e.total, g.currency), ...owed];
  };
  const rows = list(g).sort((a, b) => (a.date === b.date ? a.added_at - b.added_at : a.date < b.date ? -1 : 1));
  const text = [head, ...rows.map(row)].map((r) => r.map(cell).join(",")).join("\r\n");
  const file = new File(["\ufeff" + text], g.name.replace(/[^\p{L}\p{N} _-]/gu, "") + ".csv", { type: "text/csv" });
  // an installed app on an iPhone can't download, only share
  if (isInstalled() && navigator.canShare?.({ files: [file] })) return navigator.share({ files: [file] }).catch(() => {});
  const a = h("a", { href: URL.createObjectURL(file), download: file.name });
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 9000);
}
