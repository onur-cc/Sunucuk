import { open } from "./chrome.mjs"; import { readFileSync, writeFileSync } from "node:fs";
const W = "<ÇALIŞMA KLASÖRÜ>", L = "D:/Yaragon/Sunucuk-Logo-Pack";
const b = await open(); let total = 0;
const cut = async (src, dst, x, y, w, h, tw = w, q = 1) => {
  const u = "data:image/png;base64," + readFileSync(src).toString("base64");
  const r = await b.eval(`(async()=>{const i=new Image();i.src=${JSON.stringify(u)};await i.decode();const w=${w}||i.width,h=${h}||i.height,tw=${tw}||w,th=Math.round(h*tw/w);const c=document.createElement('canvas');c.width=tw;c.height=th;const g=c.getContext('2d');g.imageSmoothingQuality='high';g.drawImage(i,${x},${y},w,h,0,0,tw,th);return [c.toDataURL('image/webp',${q}).split(',')[1],tw,th]})()`);
  const d = Buffer.from(r[0], "base64"); writeFileSync(dst, d); total += d.length; console.log(dst.split("/").pop(), r[1], r[2], Math.round(d.length / 1024) + "K");
};
const shots = { hero: ["hero", 0, 0, 1400, 880], "hero-dar": ["hero", 1022, 228, 366, 590], saglik: ["health", 227, 537, 568, 208], proje: ["toml", 402, 267, 597, 347], git: ["git", 352, 152, 697, 577], siteler: ["sites", 240, 340, 792, 324], "siteler-dar": ["sites", 240, 340, 380, 324], kayit: ["logs", 226, 248, 1154, 436], "kayit-dar": ["logs", 1032, 352, 348, 322] };
for (const l of ["tr", "en"]) for (const t of ["dark", "light"]) for (let [n, [s, ...r]] of Object.entries(shots)) { if (n === "proje" && l === "en") r = [402, 277, 597, 327]; await cut(`${W}/shots/${s}-${l}-${t}.png`, `${W}/out/img/${n}-${l}-${t}.webp`, ...r); }
await cut(`${L}/01-logo/logo-horizontal-transparent.png`, `${W}/out/img/logo-dark.webp`, 0, 0, 0, 0, 360);
await cut(`${L}/01-logo/logo-horizontal-light-theme.png`, `${W}/out/img/logo-light.webp`, 0, 0, 0, 0, 360);
await cut(`${L}/02-app-icon/mascot-transparent.png`, `${W}/out/img/maskot.webp`, 0, 0, 0, 0, 0);
console.log(Math.round(total / 1024) + "K"); await b.close(); process.exit(0);
