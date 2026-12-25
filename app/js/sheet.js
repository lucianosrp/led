// The sheet that slides over the page, short messages, and choosing a currency.

import { $, h, icon } from "./look.js";
import { on, saved } from "./state.js";

const box = $("#sheet");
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
  if (!box.open) {
    // so that the phone's back gesture closes it
    history.pushState({ sheet: 1 }, "");
    box.showModal();
  }
  box.scrollTop = 0;
}

// Close it, then do this.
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

box.addEventListener("cancel", (x) => {
  x.preventDefault();
  shut();
});
box.addEventListener("click", (x) => {
  if (x.target === box) shut();
});
addEventListener("popstate", () => {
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

let known = [];
let withRates = null;

// every currency there is a rate for, by its name in the reader's language
function all() {
  if (withRates === !!saved.rates) return known;
  withRates = !!saved.rates;
  const codes = withRates ? Object.keys(saved.rates) : "EUR USD HKD GBP JPY CNY TWD KRW SGD THB AUD CHF".split(" ");
  let names;
  try {
    names = new Intl.DisplayNames(undefined, { type: "currency" });
  } catch {
    // the codes alone, then
  }
  known = codes.map((c) => [c, names?.of(c) || c]).filter(([c, n]) => n !== c || !withRates);
  return known.sort((a, b) => a[1].localeCompare(b[1]));
}

// Shows the code alone when closed; the names are in the list.
export function pick(value, first, set) {
  const top = [...new Set([...first, ...saved.recent, "HKD", "EUR", "USD"])].slice(0, 6);
  const option = ([c, n]) => h("option", { value: c }, c + (n === c ? "" : " · " + n));
  const used = top.map((c) => all().find((x) => x[0] === c) || [c, c]);
  const rest = all().filter((x) => !top.includes(x[0]));
  const el = h(
    "select",
    { "aria-label": "Currency", onchange: () => set(el.value) },
    h("optgroup", { label: "Used here" }, used.map(option)),
    h("optgroup", { label: "All" }, rest.map(option)),
  );
  el.value = value;
  return el;
}

export function chip(value, first, set) {
  const code = h("span", {}, value);
  const chosen = (v) => {
    code.textContent = v;
    set(v);
  };
  return h("span.ccy", {}, code, "▾", pick(value, first, chosen));
}
