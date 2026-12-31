import { open } from "./chrome.mjs"; import { writeFileSync, mkdirSync } from "node:fs";
const W = "<ÇALIŞMA KLASÖRÜ>"; mkdirSync(`${W}/kontrol`, { recursive: true });
const b = await open(); const net = [], logs = []; b.on.push(m => { if (m.method === "Network.requestWillBeSent") net.push(m.params.request.url); if (m.method === "Log.entryAdded") logs.push(m.params.entry.text); if (m.method === "Network.loadingFailed") logs.push("failed " + m.params.errorText); });
const lum = `const L=c=>{const v=c.map(x=>{x/=255;return x<=.03928?x/12.92:((x+.055)/1.055)**2.4});return .2126*v[0]+.7152*v[1]+.0722*v[2]};const P=s=>{const m=s.match(/[\\d.]+/g).map(Number);return m};`;
for (const [l, f] of [["tr", "index.html"], ["en", "en/index.html"]]) for (const t of ["dark", "light"]) for (const w of [390, 768, 1400]) {
  await b.send("Emulation.setDeviceMetricsOverride", { width: w, height: 900, deviceScaleFactor: 1, mobile: w < 768 });
  await b.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: t }] });
  await b.go(`file:///${W}/out/${f}`);
  await b.eval(`(async()=>{document.querySelectorAll('img').forEach(i=>i.loading='eager');await Promise.all([...document.images].map(i=>i.decode().catch(()=>0)))})()`);
  const r = JSON.parse(await b.eval(`(()=>{${lum}
    const out={over:document.documentElement.scrollWidth-innerWidth,wide:[],broken:[...document.images].filter(i=>!i.naturalWidth).map(i=>i.src),up:[...document.images].filter(i=>i.width>i.naturalWidth+1).map(i=>i.currentSrc.split('/').pop()+' '+i.width+'>'+i.naturalWidth),low:[],h:document.documentElement.scrollHeight,small:[]};
    const bg=e=>{while(e){const c=P(getComputedStyle(e).backgroundColor);if(c.length<4||c[3]>0)return c.slice(0,3);e=e.parentElement}return [255,255,255]};
    const it=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT);let n;const seen=new Set();let min=99;while(n=it.nextNode()){if(!n.data.trim())continue;const e=n.parentElement,cs=getComputedStyle(e);const a=L(P(cs.color).slice(0,3)),c=L(bg(e));const k=(Math.max(a,c)+.05)/(Math.min(a,c)+.05);min=Math.min(min,k);if(k<4.5)out.low.push(n.data.trim().slice(0,30)+' '+k.toFixed(2));}
    out.min=min.toFixed(2);for(const e of document.querySelectorAll('body *')){const x=e.getBoundingClientRect();if(x.right>innerWidth+1&&!e.closest('pre')&&!e.closest('.skip'))out.wide.push(e.tagName+'.'+e.className)}
    for(const a of document.querySelectorAll('nav a,.btn')){const x=a.getBoundingClientRect();if(x.height<24)out.small.push(a.textContent+x.height)}
    const ids=[...document.querySelectorAll('[id]')].map(e=>e.id);out.dup=ids.filter((x,i)=>ids.indexOf(x)!==i);out.dead=[...document.querySelectorAll('a[href^="#"]')].filter(a=>!document.getElementById(a.hash.slice(1))).map(a=>a.hash);
    out.heads=[...document.querySelectorAll('h1,h2,h3')].map(h=>h.tagName).join('');return JSON.stringify(out)})()`));
  console.log(l, t, w, JSON.stringify(r));
  const { data } = await b.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width: w, height: r.h, scale: 1 } });
  writeFileSync(`${W}/kontrol/${l}-${t}-${w}.png`, Buffer.from(data, "base64"));
}
console.log("requests outside file:", [...new Set(net)].filter(u => !u.startsWith("file:") && !u.startsWith("data:"))); console.log("log:", logs);
await b.close(); process.exit(0);
