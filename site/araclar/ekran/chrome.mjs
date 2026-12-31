// Headless Chrome over its debugging port, own profile, no network.
import { spawn } from "node:child_process"; import { mkdtempSync } from "node:fs"; import { join } from "node:path";
const W = "<ÇALIŞMA KLASÖRÜ>/tmp";
export async function open() {
  const dir = mkdtempSync(join(W, "profile-"));
  const p = spawn("C:/Program Files/Google/Chrome/Application/chrome.exe", ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${dir}`, "--no-first-run", "--disable-background-networking", "--disable-component-update", "--disable-sync", "--no-default-browser-check", "--host-resolver-rules=MAP * ~NOTFOUND", "--allow-file-access-from-files", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const url = await new Promise((r, j) => { let s = ""; p.stderr.on("data", d => { s += d; const m = s.match(/ws:\/\/\S+/); if (m) r(m[0]); }); setTimeout(() => j(new Error(s)), 20000); });
  const ws = new WebSocket(url); await new Promise(r => ws.onopen = r);
  let n = 0; const wait = new Map(), on = [];
  ws.onmessage = e => { const m = JSON.parse(e.data); if (m.id) { const w = wait.get(m.id); wait.delete(m.id); m.error ? w[1](new Error(JSON.stringify(m.error))) : w[0](m.result); } else on.forEach(f => f(m)); };
  const raw = (method, params = {}, sessionId) => new Promise((a, b) => { wait.set(++n, [a, b]); ws.send(JSON.stringify({ id: n, method, params, sessionId })); });
  const { targetId } = await raw("Target.createTarget", { url: "about:blank" }); const { sessionId } = await raw("Target.attachToTarget", { targetId, flatten: true });
  const send = (m, q) => raw(m, q, sessionId); await send("Page.enable"); await send("Runtime.enable"); await send("Network.enable"); await send("Log.enable");
  return { send, on, eval: async x => { const r = await send("Runtime.evaluate", { expression: x, awaitPromise: true, returnByValue: true }); if (r.exceptionDetails) throw new Error(JSON.stringify(r.exceptionDetails)); return r.result.value; },
    go: async u => { const l = new Promise(r => { const f = m => { if (m.method === "Page.loadEventFired") { on.splice(on.indexOf(f), 1); r(); } }; on.push(f); }); await send("Page.navigate", { url: u }); await l; }, close: async () => { await raw("Browser.close").catch(() => {}); } };
}
