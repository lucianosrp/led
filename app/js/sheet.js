// The sheet that slides over the page, short messages, and choosing a currency.

import { currencies, findCurrencies } from "./find.js";
import { $, card, h, icon, note } from "./look.js";
import { on, saved } from "./state.js";

const box = $("#sheet");
// a list to choose from, over the sheet: what was typed there stays
const over = h("dialog.over");
let afterwards = null;

export const isOpen = () => box.open;

// `submit` runs on the sheet's own button, and on Enter
export function sheet(title, kids, submit) {
  const body = h("form.sb", { novalidate: true, method: "dialog" }, kids);
  body.addEventListener("submit", (x) => {
    x.preventDefault();
    submit?.();
  });
  box.replaceChildren(
    h(
      "div.sh",
      {},
      h("h3.cut", {}, title),
      icon("close", "Close", () => shut()),
    ),
    body,
  );
  if (!box.open) show(box);
  box.scrollTop = 0;
}

function show(dialog) {
  // so that the phone's back gesture closes it
  history.pushState({ sheet: 1 }, "");
  dialog.showModal();
}

// Close it, or the list over it. Then do this.
export function shut(then) {
  if (then) afterwards = then;
  if (box.open) history.back();
}

function closed() {
  document.body.append($("#toast"));
  if (box.open) box.close();
  box.replaceChildren();
  const then = afterwards;
  afterwards = null;
  then?.();
}

for (const dialog of [box, over]) {
  dialog.addEventListener("cancel", (x) => {
    x.preventDefault();
    shut();
  });
  dialog.addEventListener("click", (x) => {
    if (x.target === dialog) shut();
  });
}
addEventListener("popstate", () => {
  if (over.open) {
    over.close();
    return over.remove();
  }
  if (box.open) closed();
  on.draw();
});

// the sheet's large button, always in sight
export const foot = (text) => h("div.save", {}, h("button.go.wide", { type: "submit" }, text));
// where a sheet says what is wrong
export const complaint = () => h("div.why", { role: "alert" });

// A button that asks once more before it does something that can't be undone.
export function careful(text, question, run, bad) {
  let asked = false;
  const b = h("button.link" + (bad ? ".bad" : ""), { type: "button" }, text);
  b.addEventListener("click", () => {
    if (asked) return run();
    asked = true;
    b.textContent = question;
  });
  return b;
}

let hiding = 0;
export function toast(text, act, run) {
  const t = $("#toast");
  const hide = () => {
    t.className = "";
  };
  // over the open sheet, which covers everything else
  (box.open ? box : document.body).append(t);
  const button =
    act &&
    h(
      "button",
      {
        onclick: () => {
          hide();
          run();
        },
      },
      act,
    );
  t.replaceChildren(h("span", {}, text), button || "");
  t.className = "on";
  clearTimeout(hiding);
  hiding = setTimeout(hide, act ? 7000 : 3500);
}
on.say = toast;

// ---- currencies -----------------------------------------------------------------

const COMMON = "EUR USD HKD GBP JPY CNY TWD KRW SGD THB AUD CHF".split(" ");
let known = [];
let withRates = null;

// every currency there is a rate for, by its name in the reader's language
function everyCurrency() {
  if (withRates === !!saved.rates) return known;
  withRates = !!saved.rates;
  known = currencies(withRates ? Object.keys(saved.rates) : COMMON).filter((c) => c.name !== c.code || !withRates);
  return known.sort((a, b) => a.name.localeCompare(b.name));
}
const currencyOf = (code) => everyCurrency().find((c) => c.code === code) || currencies([code])[0];

// The list, with a search by code, name or country.
function currencyList(value, first, set) {
  const take = (c) => {
    set(c.code);
    shut();
  };
  const row = (c) => {
    const isIt = c.code === value;
    const name = c.name === c.code ? "" : c.name;
    const props = { type: "button", "aria-pressed": String(isIt), onclick: () => take(c) };
    return h("button.row", props, h("span.t", {}, c.code), h("span.grow.cut", {}, name), isIt && "✓");
  };
  const top = [...new Set([value, ...first, ...saved.recent, "HKD", "EUR", "USD"])].slice(0, 6);
  const used = top.map(currencyOf);
  const rest = everyCurrency().filter((c) => !top.includes(c.code));
  // whoever types "dollar" means one used here, or one that many use
  const likely = [...used, ...rest.filter((c) => COMMON.includes(c.code)), ...rest.filter((c) => !COMMON.includes(c.code))];
  let found = [];
  const answer = () => {
    found = find.value.trim() ? findCurrencies(likely, find.value) : [];
    const all = () => [h("h2", {}, "Used here"), card(used.map(row)), h("h2", {}, "All"), card(rest.map(row))];
    list.replaceChildren(...(!find.value.trim() ? all() : found.length ? [card(found.map(row))] : [note("No currency like that.")]));
    over.scrollTop = 0;
  };
  const find = h("input", {
    "aria-label": "Find a currency",
    placeholder: "Currency or country",
    enterkeyhint: "done",
    autocomplete: "off",
    autocapitalize: "off",
    spellcheck: "false",
    oninput: answer,
  });
  // the keyboard makes room once the list is moved
  const list = h("div", { ontouchmove: () => find.blur() });
  const form = h(
    "form",
    { method: "dialog", novalidate: true },
    h(
      "div.sh",
      {},
      find,
      icon("close", "Close", () => shut()),
    ),
    list,
  );
  form.addEventListener("submit", (x) => {
    x.preventDefault();
    if (found[0]) take(found[0]);
  });
  over.replaceChildren(form);
  document.body.append(over);
  answer();
  show(over);
  find.focus();
}

// a button that says which one it is, and opens the list
function currencyButton(kind, says, value, first, set) {
  const chosen = (v) => {
    value = v;
    button.replaceChildren(...says(v));
    button.setAttribute("aria-label", "Currency: " + currencyOf(v).name);
  };
  const onclick = () =>
    currencyList(value, first, (v) => {
      chosen(v);
      set(v);
    });
  const button = h(kind, { type: "button", "aria-haspopup": "dialog", onclick });
  chosen(value);
  return button;
}

export function pick(value, first, set) {
  const says = (v) => [v + (currencyOf(v).name === v ? "" : " · " + currencyOf(v).name)];
  return currencyButton("button.grow.r.cut", says, value, first, set);
}

// Shows the code alone; the names are in the list.
export const chip = (value, first, set) => currencyButton("button.ccy", (v) => [v, h("span", {}, "▾")], value, first, set);
