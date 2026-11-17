// Screenshots pages via headless Chrome + DevTools protocol. Usage:
//   node shoot.mjs <base-url> <token> <outdir> <theme light|dark> <width> <path> [<path> ...]
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";

const [base, token, out, theme, width, ...paths] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const port = 9333 + Math.floor(Math.random() * 500);
const chrome = spawn("google-chrome-stable", [
  "--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${out}/profile-${port}`,
  "--no-first-run", "--disable-gpu", "--hide-scrollbars", `--window-size=${width},900`,
], { stdio: "ignore" });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let target;
for (let i = 0; i < 50 && !target; i++) {
  await sleep(200);
  try { target = await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: "PUT" })).json(); } catch {}
}
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r));
let id = 0;
const pending = new Map();
ws.addEventListener("message", (e) => {
  const msg = JSON.parse(e.data);
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); }
  if (msg.method === "Runtime.exceptionThrown") console.error("PAGE ERROR", JSON.stringify(msg.params.exceptionDetails).slice(0, 400));
  if (msg.method === "Runtime.consoleAPICalled" && msg.params.type === "error") console.error("CONSOLE", JSON.stringify(msg.params.args).slice(0, 300));
});
const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });

await send("Page.enable");
await send("Runtime.enable");
await send("Emulation.setDeviceMetricsOverride", { width: Number(width), height: 900, deviceScaleFactor: 1, mobile: Number(width) < 600 });
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: theme }] });
await send("Page.navigate", { url: base + "/login" });
await sleep(800);
if (token !== "-") await send("Runtime.evaluate", { expression: `localStorage.setItem("matoversikt.token", ${JSON.stringify(token)}); localStorage.setItem("lang","nb");` });

for (const p of paths) {
  await send("Page.navigate", { url: base + p });
  await sleep(2200);
  const { result } = await send("Runtime.evaluate", { expression: "document.documentElement.scrollHeight", returnByValue: true });
  const h = Math.min(result.result.value, 4000);
  await send("Emulation.setDeviceMetricsOverride", { width: Number(width), height: h, deviceScaleFactor: 1, mobile: Number(width) < 600 });
  await sleep(500);
  const shot = await send("Page.captureScreenshot", { format: "png" });
  const name = `${out}/${theme}-${width}-${p.replace(/[^a-z0-9]+/gi, "_") || "root"}.png`;
  writeFileSync(name, Buffer.from(shot.result.data, "base64"));
  console.log("saved", name, h);
  await send("Emulation.setDeviceMetricsOverride", { width: Number(width), height: 900, deviceScaleFactor: 1, mobile: Number(width) < 600 });
}
ws.close();
chrome.kill();
process.exit(0);
