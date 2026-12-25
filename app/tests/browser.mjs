// The app in a real browser, against a real server with a throwaway ledger.
// For app.mjs and screenshots.mjs, which first need:
//
//   cargo build -p led-server && npm install --no-save playwright-core@1
//
// Uses the Chrome that is installed; CHROME=/path/to/one uses another.
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";

const { chromium } = createRequire(import.meta.url)("playwright-core");
const program = process.env.LED_SERVER || fileURLToPath(new URL("../../target/debug/led-server", import.meta.url));
export const home = `http://127.0.0.1:${20000 + (process.pid % 20000)}`;
const data = mkdtempSync(`${tmpdir()}/led-app-`);
const env = { ...process.env, LED_URL: home };
const server = spawn(program, ["serve", "--bind", home.slice(7), "--data", data], { stdio: "ignore", env });
const chrome = process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: "chrome" };
const browser = await chromium.launch({ ...chrome, args: ["--no-proxy-server"] });

export async function stop() {
  await browser.close();
  server.kill();
  rmSync(data, { recursive: true });
}

for (let i = 0; !(await fetch(home + "/healthz").catch(() => null))?.ok; i++) {
  if (i === 50) throw new Error("the server doesn't start");
  await new Promise((r) => setTimeout(r, 100));
}

// the path of a new person's own link
export function invite(name) {
  const said = execFileSync(program, ["invite", name, "--data", data], { encoding: "utf8", env, stdio: ["ignore", "pipe", "ignore"] });
  return said.match(/\/u\/[\w-]{22}/)[0];
}

const phone = { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, locale: "en-HK", timezoneId: "Asia/Hong_Kong" };
export const wrong = [];
export async function open(path, options) {
  const page = await (await browser.newContext({ ...phone, ...options })).newPage();
  page.setDefaultTimeout(6000);
  page.on("pageerror", (e) => wrong.push(String(e)));
  await page.goto(home + path);
  return page;
}
