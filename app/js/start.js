// Opening the page: whose is it, and what was asked for.

import { entrySheet } from "./entry.js";
import { newGroup } from "./group.js";
import { enter, isInstalled, switchSheet } from "./me.js";
import { draw, goFind, route } from "./pages.js";
import { isOpen } from "./sheet.js";
import { become, keep, saved, ui } from "./state.js";
import { rates, sync } from "./sync.js";

async function start() {
  const [, kind, token] = location.pathname.match(/^\/([gu])\/([\w-]{22})$/) || [];
  if (kind === "u") {
    // the key doesn't stay in the address bar, except for the installed app to start from
    if (!isInstalled()) history.replaceState(null, "", "/" + location.hash);
    if (saved.key !== token) {
      if (saved.key && Object.keys(saved.groups).length) setTimeout(() => switchSheet(token), 0);
      else become(token);
    }
    keep();
  }
  if (kind === "g") {
    history.replaceState(null, "", "/");
    // find out who this is first: Safari may have dropped its storage but kept the cookie
    if (!saved.key) await sync();
    ui.started = true;
    return enter(token);
  }
  if (saved.key) {
    ui.started = true;
    draw();
  }
  await sync();
  ui.started = true;
  draw();
  rates();
}

addEventListener("hashchange", () => {
  scrollTo(0, 0);
  draw();
});
addEventListener("online", sync);
document.addEventListener("visibilitychange", () => {
  if (document.hidden || !ui.started) return;
  sync();
  rates();
});
addEventListener("keydown", (x) => {
  if (!["n", "/"].includes(x.key) || isOpen() || x.ctrlKey || x.metaKey || x.altKey) return;
  if (/INPUT|SELECT/.test(document.activeElement.tagName)) return;
  const { g } = route();
  if (ui.out || ui.joining) return;
  x.preventDefault();
  if (x.key === "/") saved.key && goFind(g);
  else if (g) entrySheet(g);
  else if (saved.key) newGroup();
});
if ("serviceWorker" in navigator) {
  const worker = navigator.serviceWorker;
  const isUpdate = !!worker.controller;
  worker.register("/sw.js").catch(() => {});
  // a newer page is ready: take it now, unless someone is in the middle of something
  worker.addEventListener("controllerchange", () => {
    if (isUpdate && !isOpen() && !ui.joining) location.reload();
  });
}
start();
