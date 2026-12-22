// Checks that what the user can do is found by the command search, in English and Russian.
// It reads the source, so entries are expected in the usual form: `id: "..."` first, then the rest.
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const src = fileURLToPath(new URL("../src", import.meta.url));
const files = readdirSync(src, { recursive: true }).filter((f) => /\.tsx?$/.test(f)).map((f) => ({ name: relative(src, join(src, f)), text: readFileSync(join(src, f), "utf8") }));
const all = files.map((f) => f.text).join("\n");
const problems = [];
const seen = new Map();
let count = 0;

const russian = (s) => /[а-яё]/i.test(s);
const keywordsIn = (s) => s.match(/keywords: *(["`])(.*?)\1/)?.[2] ?? "";

for (const { name, text } of files) {
  const say = (id, what) => problems.push(`${name}: ${id} ${what}`);
  const unique = (id) => (seen.has(id) ? say(id, `has the same id as one in ${seen.get(id)}`) : seen.set(id, name));

  // Commands and panels: one per line.
  for (const line of text.split("\n")) {
    const id = line.match(/\bid: (["`])(.+?)\1, title: /)?.[2];
    const isEntry = id && !line.includes("defineDialog") && (/\brun(:|,| \})/.test(line) || /^const PANELS/m.test(text.slice(0, text.indexOf(line)).split("\n\n").at(-1) ?? ""));
    if (!isEntry || line.includes("hidden: true")) continue;
    count++;
    if (!id.includes("${")) unique(`command ${id}`);
    if (!line.includes("keywords: p.keywords") && !russian(keywordsIn(line))) say(id, "has no Russian keywords");
  }

  // Dialogs and their fields.
  for (const [, body] of text.matchAll(/defineDialog(?:<[^(]*>)?\(\{([\s\S]*?)render:/g)) {
    const id = body.match(/\bid: "(.+?)"/)?.[1];
    if (!id) continue;
    unique(`dialog ${id}`);
    if (/hidden: true/.test(body)) continue;
    count++;
    const [head, fields = ""] = body.split(/fields: \[/);
    if (!russian(keywordsIn(head))) say(`dialog ${id}`, "has no Russian keywords");
    for (const [field, fieldId] of fields.matchAll(/\{ id: "(.+?)".*?\}/g)) {
      count++;
      if (!russian(keywordsIn(field))) say(`field ${id}#${fieldId}`, "has no Russian keywords");
      if (!new RegExp(`(data-field|field)=\\{?["'\`]${fieldId}["'\`]|field: "${fieldId}"`).test(all)) say(`field ${id}#${fieldId}`, "has no element with that data-field");
    }
  }
}

// Settings.
const settings = readFileSync(join(src, "settings/settings.ts"), "utf8");
const settingEntries = settings.slice(settings.indexOf("SETTINGS = {"), settings.indexOf("satisfies Record")).split(/^  "(?=[\w.]+": )/m).slice(1);
if (settingEntries.length < 5) problems.push("settings/settings.ts: the settings were not recognised");
for (const entry of settingEntries) {
  count++;
  if (!russian(keywordsIn(entry))) problems.push(`settings/settings.ts: ${entry.match(/^[\w.]+/)[0]} has no Russian keywords`);
}

// Every dialog and command that something opens by a fixed id has to exist.
const ids = new Set([...all.matchAll(/\bid: ["`]([\w.-]+)["`]/g)].map((m) => m[1]));
for (const { name, text } of files) {
  for (const [, call, id] of text.matchAll(/\b(openDialog|runCommand|keysOf)\("([\w.-]+)"/g)) {
    if (!ids.has(id) && !/^view\.(browser|rack|editor|mixer|device|edits|git|meters)$/.test(id)) problems.push(`${name}: ${call}("${id}") goes nowhere`);
  }
}

// Windows are opened through the dialog store, or the search can't open them.
for (const { name, text } of files) {
  if (/<DialogShell\b/.test(text) && !/Dialog(Shell|Host)?\.tsx$|SampleEditor\.tsx$|CommandSearch\.tsx$|dialogs\.tsx$/.test(name)) problems.push(`${name}: uses DialogShell outside a dialog file`);
}

if (count < 50) problems.push(`Only ${count} entries were recognised: has the way they are written changed?`);
if (problems.length > 0) {
  console.error(`Search problems:\n${problems.map((p) => `  ${p}`).join("\n")}\n\nSee "Search" in AGENTS.md.`);
  process.exit(1);
}
console.log(`Search: ${count} entries, all found in English and Russian.`);
