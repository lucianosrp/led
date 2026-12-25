// The form that adds or changes an entry.

import { upcoming } from "./days.js";
import { EVERY, card, choice, dayName, dot, face, field, h, iso, label, link, money, note, plain, title } from "./look.js";
import { convert, digits, parts, toMinor } from "./money.js";
import { chip, complaint, foot, sheet, shut, toast } from "./sheet.js";
import { guess, here, id, list, name, saved, you } from "./state.js";
import { change } from "./sync.js";

const same = (a, b) => Object.keys(a).length === Object.keys(b).length && Object.keys(a).every((k) => a[k] === b[k]);

// the currency I used last in this group: on a trip it is the next one too
function latest(g) {
  const mine = list(g).filter((e) => e.added_by === g.me && e.kind !== "payment" && !e.auto);
  return mine.sort((a, b) => b.added_at - a.added_at)[0]?.currency || g.currency;
}

// an entry as it is sent, without what the server adds
function draft(e) {
  const { id, kind, title, note, amount, currency, date, by, split, rate, rate_src, repeat } = e;
  const own = rate_src === "manual" ? { rate, rate_src } : {};
  return { id, kind, title, note: note || "", amount, currency, date, by, split, repeat: repeat || null, ...own };
}

// What the form starts with: the entry, or what is usual here.
function begin(g, e, start, order, usual) {
  const f = {
    kind: e?.kind || start?.kind || "expense",
    ccy: e?.currency || (start ? g.currency : latest(g)),
    by: e?.by || start?.by || g.me,
    // a payment's other end
    to: start?.to,
    // "usual", or how the server knows it: "equal", "shares", "exact"
    mode: "equal",
    on: new Set(order),
    // what was typed for each one
    shares: {},
    exact: {},
    // my own rate, from what the bank charged
    hand: e?.rate_src === "manual" ? e.rate : null,
  };
  if (e?.kind === "payment") f.to = Object.keys(e.split.of)[0];
  else if (e) {
    const { mode, of } = e.split;
    f.mode = mode === "shares" && usual && same(of, usual) ? "usual" : mode;
    f.on = new Set(Object.keys(of));
    if (mode === "shares") f.shares = { ...of };
    if (mode === "exact") for (const [m, v] of Object.entries(of)) f.exact[m] = plain(v, e.currency);
  } else if (usual) {
    f.mode = "usual";
    f.on = new Set(Object.keys(usual));
  }
  return f;
}

// The form's split as the server wants it: {mode, of}.
function split(f, order, usual) {
  if (f.kind === "payment") return { mode: "equal", of: f.to ? { [f.to]: 1 } : {} };
  if (f.mode === "usual") return { mode: "shares", of: { ...usual } };
  const each = {
    equal: () => 1,
    shares: (m) => Number(String(f.shares[m] ?? 1).replace(",", ".")) || 0,
    exact: (m) => (f.exact[m] ? toMinor(f.exact[m], f.ccy) : 0),
  }[f.mode];
  return { mode: f.mode, of: Object.fromEntries(order.filter((m) => f.on.has(m)).map((m) => [m, each(m)])) };
}

// `e` to change one; `start` for a payment that is filled in already.
export function entrySheet(g, e, start) {
  const order = here(g).map((m) => m.id);
  // someone who left stays in what they were part of
  if (e) for (const m of [e.by, ...Object.keys(e.split.of)]) if (!order.includes(m)) order.push(m);
  const usual = g.usual && Object.keys(g.usual).every((m) => order.includes(m)) ? g.usual : null;
  const f = begin(g, e, start, order, usual);

  const amount = h("input", {
    "aria-label": "Amount",
    placeholder: "0",
    inputmode: "decimal",
    enterkeyhint: "next",
    autocomplete: "off",
    value: e ? plain(e.amount, e.currency) : start?.amount ? plain(start.amount, g.currency) : "",
    oninput: numbers,
  });
  const what = h("input", {
    "aria-label": "Title",
    maxlength: 120,
    enterkeyhint: "done",
    autocapitalize: "sentences",
    autocomplete: "off",
    value: e?.title || "",
    oninput: showFace,
  });
  const today = iso(new Date());
  const onDay = () => {
    numbers();
    showNext();
  };
  const date = h("input", { type: "date", "aria-label": "Date", max: "2100-01-01", value: e?.date || today, onchange: onDay });
  const often = ([k, text]) => h("option", { value: k }, text[0].toUpperCase() + text.slice(1));
  const every = h("select", { "aria-label": "Repeat", onchange: showNext }, [["", "never"], ...Object.entries(EVERY)].map(often));
  every.value = e?.repeat?.every || "";
  const emoji = h("span");
  const why = complaint();
  const [kinds, rate, later, payer, forWho] = [h("div"), h("div"), h("div"), h("div"), h("div")];
  const minor = () => toMinor(amount.value, f.ccy) || 0;

  function showFace() {
    emoji.textContent = face({ kind: f.kind, title: what.value });
  }

  // How it comes back, as the server wants it. The days stay as they were
  // unless this or the date was changed.
  function repeat() {
    if (!every.value) return null;
    const day = date.value || today;
    if (e?.repeat?.every === every.value && e.date === day) return e.repeat;
    return { every: every.value, next: upcoming(day, every.value, today) };
  }

  function showNext() {
    const r = repeat();
    later.replaceChildren(r ? note(`It adds itself again. Next: ${dayName(r.next)}.`) : "");
  }

  // ---- what changes with every key: the rate, and each one's part

  function numbers() {
    why.textContent = "";
    amount.style.width = Math.max(2, amount.value.length + 0.4) + "ch";
    amount.classList.toggle("long", amount.value.length > 8);
    showRate();
    showParts();
  }

  function showRate() {
    if (f.ccy === g.currency) return rate.replaceChildren();
    // it is being typed
    if (document.activeElement?.id === "charged") return;
    const kept = e && e.currency === f.ccy && e.date === date.value && e.rate;
    const r = f.hand || kept || guess(f.ccy, g.currency);
    const total = minor() && r ? convert(minor(), r, f.ccy, g.currency) : 0;
    const charged = h("input.num", {
      id: "charged",
      placeholder: "0",
      inputmode: "decimal",
      autocomplete: "off",
      value: total ? plain(total, g.currency) : "",
      oninput: () => {
        const c = toMinor(charged.value, g.currency);
        const paid = minor();
        f.hand = c > 0 && paid > 0 ? (c * 10 ** digits(f.ccy)) / (paid * 10 ** digits(g.currency)) : null;
      },
    });
    const about = h("label", { for: "charged" }, f.hand ? "Charged" : "About");
    rate.replaceChildren(
      card(h("div.field", {}, about, charged, h("span.mute", {}, g.currency))),
      note(f.hand ? "At your own rate." : "At the day's rate. Type what your bank charged to use that."),
    );
  }

  function showParts() {
    const s = split(f, order, usual);
    const total = minor();
    const got = Object.fromEntries((total && parts(s, total, total, order)) || []);
    for (const el of forWho.querySelectorAll("[data-m]")) el.textContent = el.dataset.m in got ? money(got[el.dataset.m], f.ccy) : "";
    const left = forWho.querySelector("[data-left]");
    if (left && s.mode === "exact") {
      const rest = total - Object.values(s.of).reduce((a, b) => a + (b || 0), 0);
      left.textContent = !total || !rest ? "" : money(rest, f.ccy) + (rest > 0 ? " left" : " too much");
      left.className = rest ? "neg" : "";
    }
  }

  // ---- what changes with a tap: the kind, who paid, and for whom

  function choices() {
    const kind = (k) => {
      f.kind = k;
      if (k === "payment" && (!f.to || f.to === f.by)) f.to = order.find((m) => m !== f.by);
      choices();
    };
    const options = [
      ["expense", "Expense"],
      ["payment", "Payment"],
      ["income", "Money in"],
    ];
    kinds.replaceChildren(choice(options, f.kind, kind));
    what.placeholder = f.kind === "payment" ? "Note (optional)" : "What was it?";
    showFace();
    const payers = people(f.by, order, (m) => {
      f.by = m;
      if (f.to === m) f.to = order.find((x) => x !== m);
    });
    payer.replaceChildren(label({ payment: "From", income: "Who received it", expense: "Paid by" }[f.kind]), payers);
    if (f.kind === "payment") {
      const others = order.filter((m) => m !== f.by);
      const receivers = people(f.to, others, (m) => {
        f.to = m;
      });
      forWho.replaceChildren(label("To"), receivers);
    } else {
      const rows = f.mode === "usual" ? order.filter((m) => m in usual) : order;
      forWho.replaceChildren(label("Split", h("span", { "data-left": "" })), modes(), card(rows.map(row)));
    }
    numbers();
  }

  // one of these people
  function people(chosen, all, set) {
    const one = (m) => {
      const onclick = () => {
        set(m);
        choices();
      };
      return h("button.chip", { type: "button", "aria-pressed": String(chosen === m), onclick }, dot(g, m, true), you(g, m));
    };
    return h("div.chips", {}, all.map(one));
  }

  function modes() {
    const options = [
      ["equal", "Equally"],
      ["shares", "Shares"],
      ["exact", "Amounts"],
    ];
    if (usual) options.unshift(["usual", "Usual"]);
    return choice(options, f.mode, (k) => {
      if (k === "usual") f.on = new Set(Object.keys(usual));
      if (k === "shares" && f.mode === "usual") f.shares = { ...usual };
      f.mode = k;
      choices();
    });
  }

  // one person in the split: in or out, their part, and what was typed for them
  function row(m) {
    const isIn = f.on.has(m);
    const onclick = () => {
      if (f.mode === "usual") return;
      if (!f.on.delete(m)) f.on.add(m);
      choices();
    };
    const flip = h(
      "button.grow.flip",
      { type: "button", "aria-pressed": String(isIn), onclick },
      f.mode !== "usual" && h("span.tick"),
      dot(g, m, true),
      h("span.cut", {}, you(g, m)),
      h("span.grow.num.mute.small.r", { "data-m": m }),
    );
    const typed = isIn && (f.mode === "shares" || f.mode === "exact") && own(m);
    return h("div.row" + (isIn ? "" : ".off"), {}, flip, typed);
  }

  function own(m) {
    const [typed, none, text] = f.mode === "shares" ? [f.shares, 1, "Shares for "] : [f.exact, 0, "Amount for "];
    const el = h("input.part.num", {
      "aria-label": text + name(g, m),
      placeholder: none,
      inputmode: "decimal",
      autocomplete: "off",
      value: typed[m] ?? (none || ""),
      oninput: () => {
        typed[m] = el.value;
        showParts();
      },
      onfocus: () => el.select(),
    });
    return el;
  }

  // ---- done

  function submit() {
    const total = toMinor(amount.value, f.ccy);
    const bad = (text, at) => {
      why.textContent = text;
      at?.focus();
    };
    if (!(total > 0)) return bad("Enter an amount", amount);
    if (total > 1e13) return bad("That's too much");
    if (!digits(f.ccy) && /[.,]\d{1,2}$/.test(amount.value.trim())) return bad(`${f.ccy} has no cents. Is the currency right?`, amount);
    const s = split(f, order, usual);
    if (!parts(s, total, total, order)) {
      if (f.kind === "payment") return bad("Choose who it went to");
      return bad(s.mode === "exact" ? "The parts don't add up to the amount" : "Choose who it is for");
    }
    const foreign = f.ccy !== g.currency;
    if (foreign && !f.hand && !guess(f.ccy, g.currency) && saved.rates)
      return bad(`No rate for this currency. Type what it was in ${g.currency}.`);
    const entry = {
      id: e?.id || id(),
      kind: f.kind,
      title: what.value.trim(),
      note: e?.note || "",
      amount: total,
      currency: f.ccy,
      date: date.value || today,
      by: f.by,
      split: s,
      repeat: repeat(),
    };
    if (foreign && f.hand) Object.assign(entry, { rate: f.hand, rate_src: "manual" });
    saved.recent = [f.ccy, ...saved.recent.filter((c) => c !== f.ccy)].slice(0, 4);
    change({ op: "put_entry", group: g.id, entry });
    shut();
  }

  // whose it is, and taking it away
  function origin() {
    const from = e.auto ? "Added by itself" : /^t[0-9a-f]{32}$/.test(e.id) ? "From Tricount" : `Added by ${you(g, e.added_by)}`;
    const remove = link("Delete", () => {
      change({ op: "del_entry", group: g.id, entry: e.id });
      shut();
      toast(e.repeat ? "Deleted, and it won't come again" : "Deleted", "Undo", () =>
        change({ op: "put_entry", group: g.id, entry: draft(e) }),
      );
    });
    remove.classList.add("bad");
    return h("div", {}, note(from + (e.changed_by ? `, changed by ${you(g, e.changed_by)}` : "") + "."), remove);
  }

  const ccy = chip(f.ccy, [g.currency], (v) => {
    f.ccy = v;
    f.hand = null;
    numbers();
  });
  const heading = !e ? "Add to " + g.name : e.kind === "payment" ? "Payment" : title(e);
  const facts = card(h("div.field.left", {}, emoji, what), field("Date", date), field("Repeat", every));
  sheet(
    heading,
    [kinds, h("div.money", {}, ccy, amount), rate, facts, later, payer, forWho, e && origin(), why, foot(e ? "Save" : "Add")],
    submit,
  );
  choices();
  showNext();
  if (!e && !start) amount.focus();
}
