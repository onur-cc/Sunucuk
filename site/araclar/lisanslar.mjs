// Lists every crate that ends up in the Windows build, with its licence, and fails on anything that is not known to be permissive.
//   node lisanslar.mjs <folder with Cargo.toml> [--write <file>]
// Works offline from the cargo cache. Without --write it only checks (exit code 1 = something needs a decision).
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, readdirSync, existsSync } from "node:fs";
import { dirname, join, basename } from "node:path";
import { fileURLToPath } from "node:url";

const [root, flag, target] = process.argv.slice(2);
if (!root || (flag && (flag !== "--write" || !target))) { console.error("node lisanslar.mjs <project> [--write <file>]"); process.exit(2); }
const TRIPLE = "x86_64-pc-windows-msvc";
const cargo = (...a) => execFileSync("cargo", a, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "ignore"] });

// Order = which one is used when a crate offers a choice.
const FINE = ["Apache-2.0", "MIT", "MIT-0", "0BSD", "ISC", "BSD-2-Clause", "BSD-3-Clause", "Zlib", "BSL-1.0", "Unicode-3.0", "CC0-1.0", "CDLA-Permissive-2.0", "Unlicense", "OFL-1.1", "Ubuntu-font-1.0"];
const NAMES = { "Apache-2.0": "Apache License 2.0", MIT: "MIT License", ISC: "ISC License", "BSD-3-Clause": "BSD 3-Clause", "BSD-2-Clause": "BSD 2-Clause", Zlib: "zlib License", "BSL-1.0": "Boost Software License 1.0",
  "Unicode-3.0": "Unicode License v3", "CDLA-Permissive-2.0": "CDLA Permissive 2.0", "OFL-1.1": "SIL Open Font License 1.1", "Ubuntu-font-1.0": "Ubuntu Font Licence 1.0" };
const MARK = { "Apache-2.0": /Apache License\s+Version 2\.0/i, MIT: /Permission is hereby granted, free of charge/i, ISC: /Permission to use, copy, modify, and(\/or)? distribute/i, "BSD-3-Clause": /Redistributions of source code must/i,
  "BSD-2-Clause": /Redistributions of source code must/i, Zlib: /This software is provided .as-is./i, "BSL-1.0": /Boost Software License/i, "Unicode-3.0": /UNICODE LICENSE V3/i, "CDLA-Permissive-2.0": /Community Data License Agreement/i,
  "OFL-1.1": /SIL OPEN FONT LICENSE/i, "Ubuntu-font-1.0": /UBUNTU FONT LICENCE/i };

/** SPDX expression -> the licences that apply after taking the first acceptable side of every OR. */
function choose(expr) {
  const tok = expr.replaceAll("/", " OR ").match(/\(|\)|[^\s()]+/g); let i = 0;
  const rank = l => Math.max(...l.map(x => { const n = FINE.indexOf(x); return n < 0 ? 99 : n; }));
  const atom = () => { if (tok[i] === "(") { i++; const v = or(); i++; return v; } let id = tok[i++]; if (tok[i] === "WITH") { id += " WITH " + tok[i + 1]; i += 2; } return [id]; };
  const and = () => { let v = atom(); while (tok[i] === "AND") { i++; v = v.concat(atom()); } return v; };
  const or = () => { let v = and(); while (tok[i] === "OR") { i++; const w = and(); if (rank(w) < rank(v)) v = w; } return v; };
  return [...new Set(or())];
}

const used = [...new Set(cargo("tree", "--locked", "--offline", "--target", TRIPLE, "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}").split(/\r?\n/).map(l => l.replace(" (*)", "").match(/^(\S+) v(\S+)/)?.slice(1).join(" ")).filter(Boolean))];
const meta = JSON.parse(cargo("metadata", "--locked", "--offline", "--format-version", "1", "--filter-platform", TRIPLE));
const byId = new Map(meta.packages.map(p => [`${p.name} ${p.version}`, p]));
const own = meta.packages.find(p => p.id === meta.resolve.root);
const crates = used.map(k => byId.get(k)).filter(p => p !== own).sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

const problems = [], notices = [], texts = new Map(), noText = [];
const files = d => existsSync(d) ? readdirSync(d, { withFileTypes: true }).filter(f => f.isFile() && /^(licen[cs]e|copying|unlicense|copyright)/i.test(f.name)).map(f => join(d, f.name)) : [];
const clean = s => s.replace(/\r/g, "").replace(/[ \t]+$/gm, "").trim();
const key = s => s.replace(/^.*(copyright|\(c\)|©).*$/gim, "").replace(/^\s*(the )?mit license.*$/gim, "").replace(/[^a-z0-9]+/gi, "").toLowerCase();
const holders = s => [...new Set(clean(s).split("\n").map(l => l.trim()).filter(l => /^(portions )?(copyright|\(c\)|©)/i.test(l) && l.length < 200 && !/copyright (notice|holder|owner|license)/i.test(l)))];

for (const p of crates) {
  p.dir = dirname(p.manifest_path);
  p.expr = p.license ?? "";
  if (!p.expr) { problems.push(`${p.name} ${p.version}: no licence in Cargo.toml (${p.license_file ?? "nothing"})`); p.chosen = []; continue; }
  p.chosen = choose(p.expr);
  for (const l of p.chosen) if (!FINE.includes(l)) problems.push(`${p.name} ${p.version}: ${l} is not on the list of permissive licences (${p.expr})`);
  for (const f of readdirSync(p.dir)) if (/^notice/i.test(f)) notices.push([p, clean(readFileSync(join(p.dir, f), "utf8"))]);
  // Crates that carry C code of others: every licence file they bring, whole.
  const inside = ["third_party", "aws-lc/third_party"].map(d => join(p.dir, d)).filter(existsSync).flatMap(d => readdirSync(d).flatMap(n => files(join(d, n))));
  if (inside.length || existsSync(join(p.dir, "third_party"))) {
    for (const f of files(p.dir).concat(inside)) {
      const t = clean(readFileSync(f, "utf8"));
      texts.set(f, { l: "ISC", title: `${p.name} ${p.version}: ${f.slice(p.dir.length + 1).replaceAll("\\", "/")}`, t, who: [`${p.name} ${p.version}`], holders: new Set() });
    }
    continue;
  }
  for (const l of p.chosen) {
    if (l === "Apache-2.0" || (p.name === "epaint_default_fonts" && l !== "MIT")) continue; // Written out once below.
    const found = files(p.dir).concat(files(join(p.dir, "LICENSES"))).map(f => clean(readFileSync(f, "utf8"))).filter(t => MARK[l]?.test(t));
    if (!found.length) { noText.push([p, l]); continue; }
    const t = found.sort((a, b) => a.length - b.length)[0], k = key(t);
    const g = texts.get(k) ?? { l, t, who: [], holders: new Set() };
    if (!g.who.includes(`${p.name} ${p.version}`)) g.who.push(`${p.name} ${p.version}`); for (const h of holders(t)) g.holders.add(h);
    texts.set(k, g);
  }
}
// Without a file of its own a crate is covered when the same licence text is there anyway and names no holder.
for (const [p, l] of noText) {
  const g = [...texts.values()].find(g => g.l === l && l === "BSL-1.0");
  if (g) g.who.push(`${p.name} ${p.version} (kendi dosyası yok)`); else problems.push(`${p.name} ${p.version}: licence text for ${l} not found in the crate`);
}

const count = {}; for (const p of crates) for (const l of p.chosen) count[l] = (count[l] ?? 0) + 1;
console.log(`${crates.length} crates in the ${TRIPLE} build`);
for (const [l, n] of Object.entries(count).sort((a, b) => b[1] - a[1])) console.log(`  ${String(n).padStart(4)}  ${l}`);
for (const [p] of notices) console.log(`NOTICE file: ${p.name} ${p.version}`);
for (const x of problems) console.log(`!!  ${x}`);
if (!problems.length) console.log("ok  only permissive licences, every text found");

if (flag) {
  const fonts = byId.get(used.find(k => k.startsWith("epaint_default_fonts "))), font = n => clean(readFileSync(join(fonts.dir, "fonts", n), "utf8"));
  const apache = clean(readFileSync(files(byId.get(used.find(k => k.startsWith("winit "))).dir).find(f => MARK["Apache-2.0"].test(readFileSync(f, "utf8"))), "utf8"));
  const block = t => "```text\n" + t.replaceAll("```", "'''") + "\n```\n";
  const head = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "lisans-giris.md"), "utf8").replaceAll("{{CRATES}}", crates.length).replaceAll("{{COUNTS}}", Object.entries(count).sort((a, b) => b[1] - a[1]).map(([l, n]) => `| ${NAMES[l] ?? l} | ${n} |`).join("\n")).replaceAll("{{VERSION}}", own.version);
  let o = head.trimEnd() + "\n\n## 5. Programın içindeki Rust paketleri\n\n| Paket | Sürüm | Lisans ifadesi | Uygulanan |\n|---|---|---|---|\n";
  for (const p of crates) o += `| [${p.name}](https://crates.io/crates/${p.name}/${p.version}) | ${p.version} | ${p.expr} | ${p.chosen.join(" + ")} |\n`;
  o += "\n## 6. Lisans metinleri\n\nHer metin bir kez yazıldı; üstünde hangi paketler için geçerli olduğu ve paketin belirttiği telif satırları var.\n";
  o += `\n### Apache License 2.0\n\nYukarıdaki listede "Uygulanan" sütununda Apache-2.0 yazan ${count["Apache-2.0"]} paket.${notices.length ? "" : " Bu paketlerin hiçbirinin kök klasöründe NOTICE dosyası yok."}\n\n${block(apache)}`;
  for (const [p, t] of notices) o += `\n#### NOTICE: ${p.name}\n\n${block(t)}`;
  const order = l => FINE.indexOf(l);
  for (const g of [...texts.values()].sort((a, b) => order(a.l) - order(b.l) || b.who.length - a.who.length)) {
    o += `\n### ${g.title ?? `${NAMES[g.l] ?? g.l}: ${g.who.length > 3 ? `${g.who.length} paket` : g.who.join(", ")}`}\n\n`;
    if (g.who.length > 3) o += `${g.who.join(", ")}\n\n`;
    if (g.who.length > 1 && g.holders.size) o += `Telif satırları:\n\n${[...g.holders].map(h => `- ${h}`).join("\n")}\n\n`;
    o += block(g.t);
  }
  for (const [title, f] of [["Yazı tipleri: Hack", "Hack-Regular.txt"], ["Yazı tipleri: Noto Emoji (SIL Open Font License 1.1)", "OFL.txt"], ["Yazı tipleri: Ubuntu Light (Ubuntu Font Licence 1.0)", "UFL.txt"], ["Yazı tipleri: emoji-icon-font ve egui-icons", "emoji-icon-font-mit-license.txt"]]) o += `\n### ${title}\n\n${block(font(f))}`;
  writeFileSync(target, o);
  console.log(`written: ${target} (${Math.round(o.length / 1024)} KB, ${texts.size + 5} texts)`);
}
process.exitCode = problems.length ? 1 : 0;
