// Who I am on this device: my link, installing, and coming in by someone's link.

import { $, card, field, h, label, letter, line, note } from "./look.js";
import { copy } from "./group.js";
import { goTo } from "./pages.js";
import { foot, sheet, shut, toast } from "./sheet.js";
import { become, keep, on, saved, ui } from "./state.js";
import { api, change, rates, sync } from "./sync.js";

export function meSheet() {
  const called = h("input", { "aria-label": "Your name", value: saved.name, maxlength: 40 });
  const mine = location.origin + "/u/" + saved.key;
  const paste = h("input", { "aria-label": "Group link", placeholder: "Paste it here" });
  paste.addEventListener("input", () => {
    const token = paste.value.match(/\/g\/([\w-]{22})/)?.[1];
    if (token) shut(() => enter(token));
  });
  const submit = () => {
    const name = called.value.trim();
    if (name && name !== saved.name) change({ op: "my_name", name });
    shut();
  };
  sheet(
    "You",
    [
      card(field("Name", called)),
      !isInstalled() && h("button.go.wide", { type: "button", onclick: install }, "Put led on your home screen"),
      label("Your personal link"),
      h("div.box", {}, mine),
      note("Opens your groups on another device. It works like a password, so keep it to yourself."),
      h("button.go.quiet.wide", { type: "button", onclick: () => copy(mine) }, "Copy my link"),
      label("Got a group's link?"),
      card(line(paste)),
      foot("Done"),
    ],
    submit,
  );
}

// Someone else's personal link was opened on a device that has groups.
export function switchSheet(token) {
  const unsent = saved.queue.length > 0 && " What you added here and isn't sent yet would be lost.";
  const go = () => {
    become(token);
    keep();
    shut();
    sync();
  };
  sheet("Switch person?", [
    note(`This device has ${saved.name || "someone"}'s groups. The link you opened belongs to another person.`, unsent),
    h("button.go.wide", { type: "button", onclick: go }, "Switch to the link's person"),
    h("button.go.quiet.wide", { type: "button", onclick: () => shut() }, "Stay as " + (saved.name || "I am")),
  ]);
}

// ---- installing ------------------------------------------------------------------

export const isInstalled = () => navigator.standalone || matchMedia("(display-mode: standalone)").matches;
const isApple = /iPhone|iPad/.test(navigator.userAgent) || (navigator.maxTouchPoints > 1 && /Mac/.test(navigator.platform));

// the browser's own question, when it has one
let offer = null;
addEventListener("beforeinstallprompt", (x) => {
  x.preventDefault();
  offer = x;
  on.draw();
});

export function installHint() {
  if (isInstalled() || saved.hint || !(isApple || offer) || !Object.keys(saved.groups).length) return null;
  const never = () => {
    saved.hint = 1;
    keep();
    on.draw();
  };
  return h(
    "div.empty",
    {},
    h("p", {}, "Keep led on your home screen: it opens at once, and works offline."),
    h("button.go.quiet", { onclick: install }, "Install"),
    h("button.link.small", { onclick: never }, "Not now"),
  );
}

function install() {
  if (offer) {
    offer.prompt();
    offer = null;
    return;
  }
  // An iPhone gives the installed app its own storage, so it has to start at the
  // personal link: the address bar and the manifest both say so while this is open.
  $("#manifest").href = `/u/${saved.key}/app.webmanifest`;
  const steps = isApple
    ? [
        "Tap the Share button in Safari (a square with an arrow).",
        "Choose “Add to Home Screen”, then “Add”.",
        "Open led from its new icon. Your groups are already there.",
      ]
    : ["Open your browser's menu.", "Choose “Install” or “Add to home screen”."];
  const list = steps.map((s) => h("li", {}, s));
  sheet("Put led on your home screen", [h("ol", {}, list), foot("Done")], () => shut());
  history.replaceState({ sheet: 1 }, "", "/u/" + saved.key + location.hash);
}

// ---- joining a group ----------------------------------------------------------------

export async function enter(token) {
  ui.joining = { token };
  on.draw();
  try {
    ui.joining.g = await api("/api/peek/" + token);
  } catch (e) {
    ui.joining.why = e.status ? e.message : "You're offline. Try again when you have a connection.";
  }
  const mine = saved.groups[ui.joining.g?.group];
  if (mine) {
    // in it already
    ui.joining = null;
    goTo(mine);
  }
  on.draw();
}

export function joinPage() {
  const { g, why, token } = ui.joining;
  const stop = () => {
    ui.joining = null;
    goTo();
    on.draw();
  };
  if (!g) return door(why ? "This didn't work" : "Opening…", why, why && saved.key && h("button.go.quiet", { onclick: stop }, "My groups"));

  const take = async (who) => {
    try {
      const r = await api("/api/join", { link: token, ...who });
      saved.key = r.key;
      ui.out = false;
      keep();
      await sync();
      ui.joining = null;
      history.replaceState(null, "", "/#/g/" + r.group);
      on.draw();
      rates();
    } catch (e) {
      toast(e.status ? e.message : "No answer. Check your connection and try again.");
    }
  };
  const called = h("input", {
    "aria-label": "Your name",
    placeholder: "Your name",
    maxlength: 40,
    autocomplete: "given-name",
    enterkeyhint: "go",
    value: saved.name,
  });
  const submit = (x) => {
    x.preventDefault();
    const name = called.value.trim();
    if (name) take({ name });
    else called.focus();
  };
  const one = (m, i) => {
    const taken = m.taken && h("span.small.mute", {}, "already joined");
    return h("button.row", { onclick: () => take({ member: m.id }) }, letter(i, m.name), h("span.grow.t.cut", {}, m.name), taken);
  };
  return h(
    "div",
    {},
    h("header.top", {}, h("div.in", {}, h("div.hero", {}, h("span", {}, "You're invited to"), h("strong.long", {}, g.name)))),
    h(
      "div.page",
      {},
      h(
        "div.in",
        {},
        h("h2", {}, "Who are you?"),
        card(g.members.map(one)),
        h("h2", {}, "Not on the list?"),
        h("form", { onsubmit: submit }, card(line(called, h("button.link", { type: "submit" }, "Join")))),
      ),
    ),
  );
}

// ---- without a group's link, or a person's -------------------------------------------

function door(text, ...kids) {
  const top = h("header.top", {}, h("div.in", {}, h("div.hero", {}, h("strong", {}, "led"))));
  return h("div", {}, top, h("div.page", {}, h("div.empty.in", {}, h("img", { src: "/icon-192.png", alt: "" }), h("h2", {}, text), kids)));
}

export function doorPage() {
  // not before the server was asked: the cookie may know who this is
  if (!ui.started) return h("div");
  return door(
    "Shared expenses, simply",
    h("p", {}, "Open the link a friend sent you, and you're in."),
    h("p.small", {}, "Been here before? Open your personal link."),
  );
}
