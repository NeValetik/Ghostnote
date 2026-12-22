import { readFileSync, existsSync, statSync } from "node:fs";
import { resolve, dirname, posix } from "node:path";
import { Marked } from "marked";
import { ROOT, SITE_DIR, REPO, REPO_URL, SITE_URL, href, esc } from "./config.mjs";
import { icons } from "./icons.mjs";

/* ------------------------------------------------------------------ */
/* Which pages exist, and where their Markdown comes from.            */
/* ------------------------------------------------------------------ */

export const DOC_GROUPS = [
  { title: "Get started", slugs: ["", "getting-started"] },
  { title: "Using Ghostnote", slugs: ["features", "shortcuts", "plugins", "recording", "agents"] },
  { title: "Projects", slugs: ["project-files"] },
  { title: "Extending", slugs: ["cli", "guitar", "orchestra", "dspf", "architecture"] },
  { title: "Community", slugs: ["contributing"] },
];

export const DOCS = [
  { slug: "", title: "Introduction", desc: "What Ghostnote is and where to start.", file: "site/content/docs/index.md", edit: "site/content/docs/index.md" },
  { slug: "getting-started", title: "Install & run", desc: "Build Ghostnote from source, run the interface in a browser, and fetch open-source synths.", file: "README.md", section: "Getting started" },
  { slug: "features", title: "Features", desc: "Channel rack, piano roll, playlist, mixer, built-in instruments and effects.", file: "README.md", section: "Features" },
  { slug: "shortcuts", title: "Keyboard shortcuts", desc: "Every keyboard shortcut in Ghostnote.", file: "README.md", section: "Keyboard shortcuts" },
  { slug: "plugins", title: "Plugin compatibility", desc: "VST3, VST2 and DSPF plugins as instruments and mixer effects.", file: "README.md", section: "Plugin compatibility" },
  { slug: "project-files", title: "Project files", desc: "One .gnote file per song, with version history built in.", file: "docs/PROJECT_FORMAT.md" },
  { slug: "cli", title: "Command line & MCP", desc: "Render, export and check projects from a terminal, and run an MCP server for agents.", file: "docs/CLI.md" },
  { slug: "agents", title: "Working with an agent", desc: "Let Claude Code or another assistant work in the open project.", file: "docs/AGENTS_IN_APP.md" },
  { slug: "recording", title: "Recording and vocals", desc: "Record takes onto the playlist, tune them and make them sit in the song.", file: "docs/RECORDING.md" },
  { slug: "guitar", title: "Ghostnote Guitar", desc: "A VST3 instrument for electric, acoustic and bass guitars.", file: "docs/GUITAR.md" },
  { slug: "orchestra", title: "Ghostnote Orchestra", desc: "A VST3 instrument with the instruments of a symphony orchestra.", file: "docs/ORCHESTRA.md" },
  { slug: "dspf", title: "Plugin format (DSPF)", desc: "The open C-ABI plugin format for instruments and effects.", file: "docs/DSPF_SPEC.md" },
  { slug: "architecture", title: "Architecture", desc: "The Cargo workspace and the web UI, crate by crate.", file: "README.md", section: "Architecture" },
  { slug: "contributing", title: "Contributing", desc: "Setup, checks, conventions and how releases work.", file: "CONTRIBUTING.md" },
];

export const docUrl = (slug) => `/docs/${slug ? slug + "/" : ""}`;

/** Repo files (relative to the repo root) that are rendered on the site, and README anchors that moved. */
const FILE_TO_ROUTE = {
  "docs/DSPF_SPEC.md": "/docs/dspf/",
  "docs/PROJECT_FORMAT.md": "/docs/project-files/",
  "docs/CLI.md": "/docs/cli/",
  "docs/AGENTS_IN_APP.md": "/docs/agents/",
  "docs/GUITAR.md": "/docs/guitar/",
  "docs/ORCHESTRA.md": "/docs/orchestra/",
  "docs/RECORDING.md": "/docs/recording/",
  "CONTRIBUTING.md": "/docs/contributing/",
  "README.md": "/docs/",
};
const README_ANCHORS = {
  "plugin-compatibility": "/docs/plugins/",
  "getting-started": "/docs/getting-started/",
  architecture: "/docs/architecture/",
  features: "/docs/features/",
  "keyboard-shortcuts": "/docs/shortcuts/",
  "project-files": "/docs/project-files/",
  status: "/docs/",
  license: "/about/#license",
};
/** Images that live in docs/assets are copied to dist/assets/img by the build. */
const IMG_DIR = "docs/assets/";

/* ------------------------------------------------------------------ */
/* Pull a section out of a README-like file                           */
/* ------------------------------------------------------------------ */

function splitOutsideFences(md) {
  const out = [];
  let fence = null;
  for (const line of md.split("\n")) {
    const m = /^(`{3,}|~{3,})/.exec(line);
    if (m) fence = fence ? (m[1][0] === fence[0] ? null : fence) : m[1];
    out.push({ line, inFence: fence !== null || !!m });
  }
  return out;
}

function sectionOf(md, title) {
  const lines = splitOutsideFences(md);
  const start = lines.findIndex((l) => !l.inFence && l.line === `## ${title}`);
  if (start < 0) throw new Error(`Section "${title}" not found`);
  let end = lines.length;
  for (let i = start + 1; i < lines.length; i++) if (!lines[i].inFence && /^## /.test(lines[i].line)) { end = i; break; }
  // Drop the "## Title" line and promote "###" headings so the page has H2s under its H1.
  return lines
    .slice(start + 1, end)
    .map((l) => (!l.inFence && /^###\s/.test(l.line) ? l.line.slice(1) : l.line))
    .join("\n")
    .trim();
}

function dropFirstH1(md) {
  const lines = splitOutsideFences(md);
  const i = lines.findIndex((l) => !l.inFence && /^# /.test(l.line));
  return i < 0 ? md : lines.filter((_, j) => j !== i).map((l) => l.line).join("\n").trim();
}

export function loadDocMarkdown(doc) {
  const raw = readFileSync(resolve(ROOT, doc.file), "utf8").replace(/\r\n/g, "\n");
  return doc.section ? sectionOf(raw, doc.section) : dropFirstH1(raw);
}

/* ------------------------------------------------------------------ */
/* Link and image rewriting                                           */
/* ------------------------------------------------------------------ */

let ctx = { fileDir: "", headings: [], ids: new Set() };

function rewriteHref(h) {
  if (!h) return h;
  if (h.startsWith(SITE_URL)) return href(h.slice(SITE_URL.length));
  if (/^(https?:|mailto:|tel:)/.test(h)) return h;
  if (h.startsWith("#")) return README_ANCHORS[h.slice(1)] ?? h;
  if (h.startsWith("/")) return href(h); // site route written in site/content
  const [pathPart, hash] = h.split("#");
  const repoPath = posix.normalize(posix.join(ctx.fileDir, pathPart));
  if (FILE_TO_ROUTE[repoPath]) return href(FILE_TO_ROUTE[repoPath]) + (hash ? "#" + hash : "");
  if (repoPath.startsWith(IMG_DIR)) return href("assets/img/" + repoPath.slice(IMG_DIR.length));
  const full = resolve(ROOT, repoPath);
  const kind = existsSync(full) && statSync(full).isDirectory() ? "tree" : "blob";
  return `${REPO_URL}/${kind}/main/${repoPath}`;
}

function rewriteHtml(html) {
  return html.replace(/\b(src|href)="([^"]+)"/g, (_, attr, v) => `${attr}="${esc(rewriteHref(v)).replace(/&amp;/g, "&")}"`);
}

/* ------------------------------------------------------------------ */
/* Markdown renderer                                                  */
/* ------------------------------------------------------------------ */

const decodeEntities = (s) =>
  s.replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&amp;/g, "&");

const slugify = (s) =>
  s
    .replace(/<[^>]+>/g, "")
    .replace(/&[a-z#0-9]+;/gi, "")
    .toLowerCase()
    .replace(/[`'’"]/g, "")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "") || "section";

const marked = new Marked({
  gfm: true,
  renderer: {
    heading({ tokens, depth }) {
      const inner = this.parser.parseInline(tokens);
      let id = slugify(inner);
      for (let n = 2; ctx.ids.has(id); n++) id = `${slugify(inner)}-${n}`;
      ctx.ids.add(id);
      if (depth === 2 || depth === 3) ctx.headings.push({ depth, id, text: decodeEntities(inner.replace(/<[^>]+>/g, "")) });
      return `<h${depth} id="${id}">${inner}<a class="anchor" href="#${id}" aria-label="Link to this section">#</a></h${depth}>\n`;
    },
    code({ text, lang }) {
      const label = (lang ?? "").split(/\s/)[0] || "text";
      return `<div class="code"><div class="code-head"><span>${esc(label)}</span><button type="button" class="copy" data-copy aria-label="Copy code">${icons.copy}<span>Copy</span></button></div><pre><code class="language-${esc(label)}">${esc(text)}</code></pre></div>\n`;
    },
    link({ href: h, title, tokens }) {
      const url = rewriteHref(h);
      const ext = /^https?:/.test(url) && !url.startsWith(SITE_URL) && !url.startsWith(href("/"));
      return `<a href="${esc(url)}"${title ? ` title="${esc(title)}"` : ""}${ext ? ' rel="noopener" target="_blank"' : ""}>${this.parser.parseInline(tokens)}</a>`;
    },
    image({ href: h, title, text }) {
      return `<img src="${esc(rewriteHref(h))}" alt="${esc(text)}"${title ? ` title="${esc(title)}"` : ""} loading="lazy">`;
    },
    table(token) {
      // Default table markup, wrapped so wide tables scroll instead of breaking the layout.
      return `<div class="table-wrap">${tableHtml.call(this, token)}</div>\n`;
    },
    html({ text }) {
      return rewriteHtml(text);
    },
  },
});

// marked 15 has no public "call the default renderer" hook for tables, so render it by hand.
function tableHtml(token) {
  const cell = (c, tag) => {
    const al = c.align ? ` style="text-align:${c.align}"` : "";
    return `<${tag}${al}>${this.parser.parseInline(c.tokens)}</${tag}>`;
  };
  const head = `<thead><tr>${token.header.map((c) => cell(c, "th")).join("")}</tr></thead>`;
  const body = `<tbody>${token.rows.map((r) => `<tr>${r.map((c) => cell(c, "td")).join("")}</tr>`).join("")}</tbody>`;
  return `<table>${head}${body}</table>`;
}

export function renderDoc(doc) {
  const md = loadDocMarkdown(doc);
  ctx = { fileDir: posix.dirname(doc.file), headings: [], ids: new Set() };
  const html = marked.parse(md);
  const headings = ctx.headings;

  // Search sections: one entry per heading, with the plain text that follows it.
  const sections = [];
  let cur = { id: "", title: doc.title, text: [] };
  const ids = headings.map((h) => h.id);
  let hi = 0;
  for (const t of marked.lexer(md)) {
    if (t.type === "heading" && (t.depth === 2 || t.depth === 3)) {
      sections.push(cur);
      cur = { id: ids[hi++], title: t.text.replace(/[`*_]/g, ""), text: [] };
    } else if (t.type !== "space" && t.type !== "html") {
      cur.text.push((t.text ?? t.raw ?? "").replace(/[`*_>|#\-\[\]]/g, " "));
    }
  }
  sections.push(cur);
  const search = sections.map((s) => ({
    t: s.id ? `${doc.title} › ${s.title}` : doc.title,
    u: docUrl(doc.slug) + (s.id ? "#" + s.id : ""),
    x: s.text.join(" ").replace(/\s+/g, " ").trim().slice(0, 360),
  }));
  return { html, headings, search };
}

export const editUrl = (doc) => `${REPO_URL}/edit/main/${doc.edit ?? doc.file}`;
export { REPO, SITE_DIR };
