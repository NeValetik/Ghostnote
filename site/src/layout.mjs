import { BASE, VERSION, REPO, REPO_URL, SPONSOR_URL, PLUGINS_URL, TAGLINE, DESCRIPTION, abs, href, esc } from "./config.mjs";
import { icons } from "./icons.mjs";

const NAV = [
  { label: "Preview", path: "/preview/" },
  { label: "Downloads", path: "/downloads/" },
  { label: "Docs", path: "/docs/" },
  { label: "About", path: "/about/" },
];

/**
 * Wraps page content in the shared shell.
 * @param {object} o
 * @param {string} o.title  page title (without the site name)
 * @param {string} o.path   site route, e.g. "/docs/"
 * @param {string} o.body   main content HTML
 * @param {string} [o.description]
 * @param {string} [o.section]  which nav item is active ("/docs/", ...)
 * @param {string} [o.jsonld]
 * @param {boolean} [o.noindex]
 */
export function page({ title, path, body, description = DESCRIPTION, section = path, jsonld = "", noindex = false, bodyClass = "" }) {
  const full = path === "/" ? `Ghostnote: ${TAGLINE}` : `${title} · Ghostnote`;
  const canonical = abs(path);
  const nav = NAV.map((n) => {
    const cur = section === n.path || (n.path !== "/" && section.startsWith(n.path));
    return `<a href="${href(n.path)}"${cur ? ' aria-current="page"' : ""}>${n.label}</a>`;
  }).join("");

  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${esc(full)}</title>
<meta name="description" content="${esc(description)}">
<meta name="theme-color" content="#0d0d0d">
<meta name="color-scheme" content="dark">
${noindex ? '<meta name="robots" content="noindex">' : ""}
<link rel="canonical" href="${canonical}">
<link rel="icon" type="image/png" href="${href("assets/logo.png")}">
<meta property="og:type" content="website">
<meta property="og:site_name" content="Ghostnote">
<meta property="og:title" content="${esc(full)}">
<meta property="og:description" content="${esc(description)}">
<meta property="og:url" content="${canonical}">
<meta property="og:image" content="${abs("og.png")}">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:title" content="${esc(full)}">
<meta name="twitter:description" content="${esc(description)}">
<meta name="twitter:image" content="${abs("og.png")}">
<link rel="preload" href="${href("assets/fonts/inter.woff2")}" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="${href("assets/style.css")}">
<script>document.documentElement.classList.add("js")</script>
${jsonld ? `<script type="application/ld+json">${jsonld}</script>` : ""}
</head>
<body class="${bodyClass}" data-base="${BASE}" data-repo="${REPO}">
<a class="skip" href="#main">Skip to content</a>
<header class="site-header">
  <div class="wrap bar">
    <a class="brand" href="${href("/")}" aria-label="Ghostnote home">
      <img src="${href("assets/logo.png")}" alt="" width="30" height="30">
      <span>Ghostnote</span>
    </a>
    <nav class="nav" id="site-nav" aria-label="Main">${nav}</nav>
    <div class="bar-actions">
      <button type="button" class="search-btn" data-search-open aria-label="Search the docs">
        ${icons.search}<span>Search</span><kbd>Ctrl K</kbd>
      </button>
      <a class="icon-btn" href="${REPO_URL}" rel="noopener" aria-label="Ghostnote on GitHub">${icons.github}</a>
      <a class="btn btn-primary btn-sm cta-demo" href="${href("/preview/")}">${icons.play}<span>Try the demo</span></a>
      <button type="button" class="icon-btn menu-btn" data-menu aria-label="Menu" aria-expanded="false" aria-controls="site-nav">${icons.menu}</button>
    </div>
  </div>
</header>
<main id="main">
${body}
</main>
<footer class="site-footer">
  <div class="wrap foot">
    <div class="foot-brand">
      <a class="brand" href="${href("/")}"><img src="${href("assets/logo.png")}" alt="" width="26" height="26"><span>Ghostnote</span></a>
      <p>${esc(TAGLINE)}</p>
    </div>
    <div>
      <h2>Product</h2>
      <ul>
        <li><a href="${href("/preview/")}">Live demo</a></li>
        <li><a href="${href("/downloads/")}">Downloads</a></li>
        <li><a href="${href("/docs/features/")}">Features</a></li>
        <li><a href="${PLUGINS_URL}">Our plugins</a></li>
        <li><a href="${href("/docs/plugins/")}">Plugin compatibility</a></li>
      </ul>
    </div>
    <div>
      <h2>Learn</h2>
      <ul>
        <li><a href="${href("/docs/")}">Documentation</a></li>
        <li><a href="${href("/docs/getting-started/")}">Install &amp; run</a></li>
        <li><a href="${href("/docs/dspf/")}">Plugin format</a></li>
        <li><a href="${href("/docs/project-files/")}">Project files</a></li>
      </ul>
    </div>
    <div>
      <h2>Project</h2>
      <ul>
        <li><a href="${REPO_URL}" rel="noopener">GitHub</a></li>
        <li><a href="${REPO_URL}/issues/new/choose" rel="noopener">Report an issue</a></li>
        <li><a href="${href("/docs/contributing/")}">Contributing</a></li>
        <li><a href="${REPO_URL}/blob/main/CODE_OF_CONDUCT.md" rel="noopener">Code of conduct</a></li>
        <li><a href="${SPONSOR_URL}" rel="noopener">Sponsor</a></li>
      </ul>
    </div>
  </div>
  <div class="wrap"><div class="foot-bottom">
    <span>© ${new Date().getFullYear()} Ghostnote contributors · MIT or Apache-2.0 · v${VERSION}</span>
    <span class="foot-legal"><a href="${href("/terms/")}">Terms</a><a href="${href("/privacy/")}">Privacy</a><a href="${href("/about/")}#license">License</a></span>
  </div></div>
</footer>

<div class="dlpop" id="dl-pop" role="dialog" aria-modal="true" aria-labelledby="dl-pop-title" hidden>
  <div class="dlpop-box">
    <header class="dlpop-head">
      <h2 id="dl-pop-title">Download Ghostnote</h2>
      <span class="chip static" id="dl-pop-ver" hidden></span>
      <button type="button" class="icon-btn" data-dl-close aria-label="Close">${icons.close}</button>
    </header>
    <div class="dlpop-body" id="dl-pop-body" aria-live="polite"></div>
  </div>
</div>

<div class="palette" id="palette" role="dialog" aria-modal="true" aria-label="Search the docs" hidden>
  <div class="palette-box">
    <div class="palette-input">${icons.search}<input id="palette-q" type="search" placeholder="Search the docs…" autocomplete="off" spellcheck="false" aria-controls="palette-list"><kbd>Esc</kbd></div>
    <ul id="palette-list" role="listbox"></ul>
    <p class="palette-hint"><span><kbd>↑</kbd><kbd>↓</kbd> to move</span><span><kbd>Enter</kbd> to open</span></p>
  </div>
</div>
<script src="${href("assets/site.js")}" defer></script>
</body>
</html>
`;
}

export const breadcrumbs = (items) =>
  `<nav class="crumbs" aria-label="Breadcrumb">${items
    .map((i, n) => (i.href ? `<a href="${i.href}">${esc(i.label)}</a>` : `<span aria-current="page">${esc(i.label)}</span>`) + (n < items.length - 1 ? '<i aria-hidden="true">/</i>' : ""))
    .join("")}</nav>`;
