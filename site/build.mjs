// Static site generator for the Ghostnote website.
//   node build.mjs            -> site/dist (base path taken from SITE_URL / SITE_BASE)
// The live demo (ui/) is built separately into dist/preview by the Pages workflow.
import { rmSync, mkdirSync, writeFileSync, cpSync, existsSync, readdirSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { ROOT, SITE_DIR, SITE_URL, BASE, abs } from "./src/config.mjs";
import { home, downloads, about, terms, privacy, docPages, notFound } from "./src/pages.mjs";
import { DOCS, docUrl } from "./src/docs.mjs";

const DIST = resolve(SITE_DIR, "dist");
rmSync(DIST, { recursive: true, force: true });
mkdirSync(DIST, { recursive: true });

const write = (rel, data) => {
  const file = resolve(DIST, rel);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, data);
};
const routeFile = (route) => (route === "/" ? "index.html" : route.replace(/^\//, "") + "index.html");

// --- pages ---------------------------------------------------------
const { pages: docs, index } = docPages();
const pages = [
  { path: "/", html: home({}) },
  { path: "/downloads/", html: downloads() },
  { path: "/about/", html: about() },
  { path: "/terms/", html: terms() },
  { path: "/privacy/", html: privacy() },
  ...docs,
];
for (const p of pages) write(routeFile(p.path), p.html);
write("404.html", notFound());
write("assets/search-index.json", JSON.stringify(index));

// --- static assets ---------------------------------------------------
const assets = resolve(DIST, "assets");
cpSync(resolve(SITE_DIR, "src/assets"), assets, { recursive: true });
mkdirSync(resolve(assets, "fonts"), { recursive: true });
const font = (pkg, file, out) =>
  cpSync(resolve(SITE_DIR, "node_modules", pkg, "files", file), resolve(assets, "fonts", out));
font("@fontsource-variable/inter", "inter-latin-wght-normal.woff2", "inter.woff2");
font("@fontsource-variable/jetbrains-mono", "jetbrains-mono-latin-wght-normal.woff2", "jetbrains-mono.woff2");

mkdirSync(resolve(assets, "img"), { recursive: true });
cpSync(resolve(ROOT, "docs/assets"), resolve(assets, "img"), { recursive: true });
cpSync(resolve(ROOT, "docs/assets/logo.png"), resolve(assets, "logo.png"));
cpSync(resolve(ROOT, "ui/public/og.png"), resolve(DIST, "og.png"));

// --- crawler files ---------------------------------------------------
const lastmod = new Date().toISOString().slice(0, 10);
const urls = ["/", "/preview/", "/downloads/", "/about/", "/terms/", "/privacy/", ...DOCS.map((d) => docUrl(d.slug))];
write(
  "sitemap.xml",
  `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls
    .map((u) => `  <url><loc>${abs(u)}</loc><lastmod>${lastmod}</lastmod></url>`)
    .join("\n")}\n</urlset>\n`,
);
write("robots.txt", `User-agent: *\nAllow: /\n\nSitemap: ${abs("sitemap.xml")}\n`);
write(".nojekyll", "");

console.log(`site: ${pages.length + 1} pages -> ${DIST} (base ${BASE}, url ${SITE_URL})`);
