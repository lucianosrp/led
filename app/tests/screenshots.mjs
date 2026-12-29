// The pictures in the README: an invented trip, flat and weekend, on a phone.
// What it needs is in browser.mjs, and a connection for the exchange rates.
//
//   node app/tests/screenshots.mjs
import { mkdirSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { home, invite, open, stop } from "./browser.mjs";

const out = fileURLToPath(new URL("../screenshots/", import.meta.url));
const mine = invite("Ann");
const key = mine.slice(3);
async function sync(ops) {
  const headers = { Authorization: `Bearer ${key}`, "Content-Type": "application/json" };
  const answer = await fetch(home + "/api/sync", { method: "POST", headers, body: JSON.stringify({ ops }) });
  const { refused } = await answer.json();
  if (!answer.ok || refused?.length) throw new Error(`${answer.status} ${JSON.stringify(refused)}`);
}

// group("trip", ...) has the members trip0 (that's Ann), trip1, trip2...
const group = (id, name, emoji, currency, people) => ({
  op: "new_group",
  group: id,
  name,
  emoji,
  currency,
  me: id + 0,
  members: people.map((name, i) => ({ id: id + i, name })),
});
let count = 0;
const entry = (group, date, title, amount, currency, by, shares, kind = "expense") => ({
  op: "put_entry",
  group,
  entry: {
    id: `entry${count++}`,
    kind,
    title,
    amount,
    currency,
    date,
    by: group + by,
    split: { mode: "shares", of: Object.fromEntries(shares.flatMap((n, i) => (n ? [[group + i, n]] : []))) },
  },
});
const all = [1, 1, 1, 1];
// a second apart: the last one used is first in the list
const pause = () => new Promise((r) => setTimeout(r, 1100));
await sync([
  group("snow", "Ski weekend", "⛷️", "CHF", ["Ann", "Leo", "Sam"]),
  entry("snow", "2026-02-07", "Chalet", 54000, "CHF", 0, [1, 1, 1]),
  entry("snow", "2026-02-09", "", 18000, "CHF", 1, [1], "payment"),
  entry("snow", "2026-02-09", "", 18000, "CHF", 2, [1], "payment"),
]);
await pause();
// the flat goes back a year: the bills are higher in winter
const months = [174, 121, 163, 98, 76, 84, 61, 72, 97, 139].flatMap((bills, i) => [
  entry("flat", `2026-${String(i + 1).padStart(2, "0")}-01`, "Rent", 165000, "GBP", 1, [60, 40]),
  entry("flat", `2026-${String(i + 1).padStart(2, "0")}-05`, "Electricity", bills * 100, "GBP", 0, [1, 1]),
  entry("flat", `2026-${String(i + 1).padStart(2, "0")}-16`, "Groceries", 21000 + ((i * 7) % 5) * 4300, "GBP", 0, [1, 1]),
  entry("flat", `2026-${String(i + 1).padStart(2, "0")}-28`, "", 82000 + bills * 13, "GBP", 0, [0, 1], "payment"),
]);
await sync([
  group("flat", "Flat 12B", "🏠", "GBP", ["Ann", "Bo"]),
  ...months,
  entry("flat", "2026-04-11", "Sofa", 64000, "GBP", 1, [1, 1]),
  entry("flat", "2026-11-01", "Rent", 165000, "GBP", 1, [60, 40]),
  entry("flat", "2026-11-03", "Groceries", 6480, "GBP", 0, [1, 1]),
  entry("flat", "2026-11-05", "Electricity", 7260, "GBP", 0, [1, 1]),
  entry("flat", "2026-11-06", "Internet", 3200, "GBP", 1, [1, 1]),
  entry("flat", "2026-11-07", "Dinner with Mum", 8400, "GBP", 0, [1, 1]),
]);
await pause();
await sync([
  group("trip", "Japan in autumn", "🍁", "EUR", ["Ann", "Bo", "Mia", "Leo"]),
  entry("trip", "2026-11-09", "Flights", 248000, "EUR", 0, all),
  entry("trip", "2026-11-10", "Ryokan in Kyoto", 128000, "JPY", 1, all),
  entry("trip", "2026-11-11", "Train to Hiroshima", 45760, "JPY", 2, all),
  entry("trip", "2026-11-11", "Taxi", 3200, "JPY", 0, all),
  entry("trip", "2026-11-12", "Museum tickets", 6000, "JPY", 3, [0, 1, 1, 1]),
  entry("trip", "2026-11-12", "Ramen for four", 5800, "JPY", 1, all),
  entry("trip", "2026-11-13", "Coffee", 1650, "JPY", 0, [1, 0, 1, 0]),
  entry("trip", "2026-11-13", "Sushi dinner", 26400, "JPY", 3, all),
]);

async function shots(colorScheme) {
  const page = await open(mine, { colorScheme, deviceScaleFactor: 2, locale: "en-US" });
  const pictures = [];
  const shot = async () => {
    await page.waitForTimeout(400);
    pictures.push((await page.screenshot()).toString("base64"));
  };
  const tap = (name) => page.getByRole("button", { name }).first().click();
  await page.getByText("Ski weekend").waitFor();
  await shot();
  await tap(/Japan in autumn/);
  await page.getByText("Sushi dinner").waitFor();
  await shot();
  await tap("Add expense");
  await page.locator("#sheet .ccy").click();
  await page.keyboard.type("yen");
  await page.keyboard.press("Enter");
  await page.locator(".over").waitFor({ state: "detached" });
  await page.getByLabel("Amount", { exact: true }).fill("8,400");
  await page.getByLabel("Title").fill("Karaoke");
  await page.getByLabel("Title").blur();
  await shot();
  await page.keyboard.press("Escape");
  await tap("Balances");
  await shot();
  await tap("All groups");
  await tap(/Flat 12B/);
  await tap("Spending");
  await shot();
  return pictures;
}

// side by side, each with a phone's round corners and a thin edge
async function together(pictures, colorScheme) {
  const page = await open("/healthz", { viewport: { width: 800, height: 600 }, isMobile: false });
  const picture = await page.evaluate(
    async ([pictures, edge]) => {
      const [w, h, gap, r] = [440, 952, 36, 44];
      const canvas = new OffscreenCanvas(pictures.length * (w + gap) - gap + 4, h + 4);
      const on = canvas.getContext("2d");
      for (const [i, p] of pictures.entries()) {
        const image = await createImageBitmap(await (await fetch("data:image/png;base64," + p)).blob());
        const phone = new Path2D();
        phone.roundRect(2 + i * (w + gap), 2, w, h, r);
        on.save();
        on.clip(phone);
        on.imageSmoothingQuality = "high";
        on.drawImage(image, 2 + i * (w + gap), 2, w, h);
        on.restore();
        on.strokeStyle = edge;
        on.lineWidth = 3;
        on.stroke(phone);
      }
      const bytes = new Uint8Array(await (await canvas.convertToBlob({ type: "image/webp", quality: 0.86 })).arrayBuffer());
      return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
    },
    [pictures, colorScheme === "dark" ? "#3a3f45" : "#cfd4da"],
  );
  mkdirSync(out, { recursive: true });
  writeFileSync(`${out}${colorScheme}.webp`, Buffer.from(picture, "hex"));
}

try {
  for (const scheme of ["light", "dark"]) await together(await shots(scheme), scheme);
} finally {
  await stop();
}
