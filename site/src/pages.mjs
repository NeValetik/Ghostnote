import { REPO, REPO_URL, VERSION, TAGLINE, DESCRIPTION, href, abs, esc } from "./config.mjs";
import { icons } from "./icons.mjs";
import { page, breadcrumbs } from "./layout.mjs";
import { DOCS, DOC_GROUPS, docUrl, renderDoc, editUrl } from "./docs.mjs";

const img = (name, alt, w, h, extra = "") =>
  `<img src="${href("assets/img/" + name)}" alt="${esc(alt)}" width="${w}" height="${h}" ${extra}>`;

/* ------------------------------------------------------------------ */
/* Home                                                               */
/* ------------------------------------------------------------------ */

const RACK = [
  ["Kick", "x...x...x...x..."],
  ["Snare", "....x.......x..."],
  ["Hi-hat", "..x...x...x...x."],
  ["Clap", "....x.......x.x."],
];
const rack = () =>
  RACK.map(
    ([name, pat]) =>
      `<div class="rack-row"><span class="rack-name">${name}</span><div class="pads">${[...pat]
        .map((c, i) => `<i class="pad${c === "x" ? " on" : ""}" data-i="${i}"></i>`)
        .join("")}</div></div>`,
  ).join("");

const FEATURES = [
  { icon: "grid", title: "Pattern-first workflow", text: "A step sequencer with 16 and 32 step grids, per-channel volume and pan, swing and four switchable patterns. Sketch a beat in seconds." },
  { icon: "key", title: "Piano roll", text: "Draw, move and resize notes, shape velocity in its own lane, and play from your computer keyboard." },
  { icon: "windows", title: "Windows like FL Studio", text: "Drag a tab to re-dock it, split the screen, float, pin, maximize or resize any window. Your layout is remembered." },
  { icon: "sliders", title: "14-insert mixer", text: "Master plus 14 inserts with 8 effect slots each, drag-and-drop ordering, bypass and live level meters." },
  { icon: "plug", title: "VST3, VST2 and DSPF", text: "Host third-party instruments and effects, or write your own with the open C-ABI plugin format." },
  { icon: "wave", title: "Built-in sounds", text: "Analog-style drums, an 8-voice SubSynth, a sampler, a 7-band EQ with a live spectrum and a limiter." },
];

export function home({ version = VERSION }) {
  const body = `
<section class="hero">
  <div class="wrap hero-in">
    <a class="chip reveal" href="${href("/docs/")}">v${esc(version)} · early preview ${icons.arrow}</a>
    <h1 class="reveal">Your free, <span class="nw">open-source</span> studio for <em>beats, melodies</em> and mixes.</h1>
    <p class="lede reveal">Sketch a beat in the step sequencer, write melodies in the piano roll, arrange a song and mix it, in a fast desktop app with an open plugin format. Or try it right now in your browser.</p>
    <div class="cta-row reveal">
      <a class="btn btn-primary btn-lg" href="${href("/preview/")}">${icons.play}<span>Try it in your browser</span></a>
      <a class="btn btn-ghost btn-lg" href="${href("/downloads/")}">${icons.download}<span>Download</span></a>
    </div>
    <p class="fineprint reveal">Free and open source · Windows, macOS and Linux · MIT or Apache-2.0</p>

    <div class="rack reveal" aria-hidden="true" data-rack>${rack()}</div>
  </div>
  <div class="wrap shot-wrap reveal">
    <figure class="window">
      <div class="window-bar" aria-hidden="true"><i></i><i></i><i></i><span>Haunted Highway · Ghostnote</span></div>
      ${img("screenshot.png", "Ghostnote with the channel rack, playlist and mixer open on a rock demo song", 1800, 1075, 'fetchpriority="high"')}
    </figure>
  </div>
</section>

<section class="stats wrap reveal" aria-label="At a glance">
  <div><strong>14</strong><span>mixer inserts, 8 effect slots each</span></div>
  <div><strong>3</strong><span>plugin formats: VST3, VST2, DSPF</span></div>
  <div><strong>3</strong><span>operating systems</span></div>
  <div><strong>0</strong><span>cost, forever free and open source</span></div>
</section>

<section class="sec wrap" id="features">
  <header class="sec-head reveal">
    <p class="eyebrow">What's inside</p>
    <h2>Everything you need to finish a track</h2>
    <p>A pattern-first workflow whose projects you can trust, share and version.</p>
  </header>
  <div class="grid3">
    ${FEATURES.map((f) => `<article class="card reveal"><span class="ico">${icons[f.icon]}</span><h3>${esc(f.title)}</h3><p>${esc(f.text)}</p></article>`).join("")}
  </div>
  <p class="more reveal"><a href="${href("/docs/features/")}">See every feature ${icons.arrow}</a></p>
</section>

<section class="sec wrap" id="try">
  <div class="split">
    <header class="sec-head left reveal">
      <p class="eyebrow">No install</p>
      <h2>Press play in your browser</h2>
      <p>The same interface runs on a simulated backend with sound from WebAudio. Open a full demo song, move things around and see how Ghostnote feels. Nothing leaves your machine.</p>
      <div class="cta-row"><a class="btn btn-primary" href="${href("/preview/")}">${icons.play}<span>Open the live demo</span></a></div>
      <p class="fineprint">The demo has no plugin hosting and no file access. Those need the desktop app.</p>
    </header>
    <div class="songs">
      <a class="song reveal" href="${href("/preview/?song=rock")}">
        <span class="song-meta">Rock · 140 BPM · Em</span>
        <strong>Haunted Highway</strong>
        <span>Drums, two distorted guitars, bass and a lead, with intro, verses, chorus and a solo.</span>
        <span class="song-go">${icons.play} Play this song</span>
      </a>
      <a class="song reveal" href="${href("/preview/?song=midnight")}">
        <span class="song-meta">House · 124 BPM · Am</span>
        <strong>Midnight Ghost</strong>
        <span>A four-on-the-floor groove with bass, chords, arpeggio and lead, arranged over 36 bars.</span>
        <span class="song-go">${icons.play} Play this song</span>
      </a>
    </div>
  </div>
</section>

<section class="sec wrap" id="plugins">
  <div class="split">
    <header class="sec-head left reveal">
      <p class="eyebrow">Bring your own sounds</p>
      <h2>VST3, VST2 and an open plugin format</h2>
      <p>Load third-party instruments and effects next to the built-in ones. Open-source synths such as Dexed and Surge XT can be fetched with one command, and DSPF lets you write your own plugin in Rust, C, C++, Zig or Nim.</p>
      <p class="more"><a href="${href("/docs/plugins/")}">Plugin compatibility ${icons.arrow}</a> <a href="${href("/docs/dspf/")}">Write a plugin ${icons.arrow}</a></p>
    </header>
    <div class="formats reveal">
      <div class="format"><strong>VST3</strong><span>Instrument and effect</span></div>
      <div class="format"><strong>VST2</strong><span>Instrument and effect</span></div>
      <div class="format"><strong>DSPF</strong><span>Open C-ABI, instrument and effect</span></div>
      <p class="tags">${["Dexed", "Surge XT", "Monique", "JC303", "String Machine", "Airwindows", "Dragonfly reverbs"].map((t) => `<span>${t}</span>`).join("")}</p>
    </div>
  </div>
</section>

<section class="sec wrap" id="git">
  <div class="split rev">
    <div class="tree reveal">
      <div class="code"><div class="code-head"><span>project folder (planned)</span></div><pre><code>my-song/
├─ ghostnote.toml   # tempo, plugin IDs, versions
├─ ghostnote.lock   # exact plugin versions + SHA-256
├─ channels/  patterns/  mixer.json
├─ arrangement.json
├─ samples/         # Git LFS ready
├─ .gitignore       # generated for you
└─ .ghostnote/      # local cache, never committed</code></pre></div>
    </div>
    <header class="sec-head left reveal">
      <p class="eyebrow">Planned <span class="pill">in design</span></p>
      <h2>Projects that behave like source code</h2>
      <p>Most DAWs save one opaque binary blob. Ghostnote is being designed around a project <em>folder</em>: small, sorted, human-readable files, plugins requested by ID and pinned by hash, and a built-in <code>.gitignore</code>. Branches become song variations.</p>
      <p class="more"><a href="${href("/docs/git-native/")}">Read the design ${icons.arrow}</a></p>
      <p class="fineprint">Today a project is a single <code>.dsp</code> file. A VS Code-style Source Control window is in the app, running on simulated data for now.</p>
    </header>
  </div>
</section>

<section class="sec wrap" id="why">
  <header class="sec-head reveal">
    <p class="eyebrow">Why Ghostnote</p>
    <h2>Built around the gaps other DAWs leave</h2>
    <p>It is deliberately not trying to out-feature the big DAWs at multitrack recording, comping or warping.</p>
  </header>
  <div class="table-wrap reveal">
    <table class="compare">
      <thead><tr><th>Gap in most DAWs</th><th>What Ghostnote does</th></tr></thead>
      <tbody>
        <tr><td>Opaque binary projects: no diff, no merge</td><td>Git-native project folders with small, sorted, diffable files</td></tr>
        <tr><td>"Missing plugin" a year later</td><td>Plugins requested by ID and pinned in a lock file with SHA-256 hashes</td></tr>
        <tr><td>Proprietary, hard-to-read formats</td><td>Open, documented files and the open DSPF plugin format</td></tr>
        <tr><td>"What if the chorus were half-time?" means copying the project</td><td>Versions of a song are Git branches</td></tr>
        <tr><td>No way for tools or agents to drive the app</td><td>A scriptable engine; an MCP server is planned</td></tr>
        <tr><td>Rendering needs the GUI</td><td>The engine already renders offline, so a command-line render is a natural next step</td></tr>
        <tr><td>Locked to one OS, or paid-only</td><td>Windows, macOS and Linux, free and open source</td></tr>
      </tbody>
    </table>
  </div>
</section>

<section class="sec wrap">
  <div class="band reveal">
    <img src="${href("assets/logo.png")}" alt="" width="64" height="64">
    <h2>Make something in the next five minutes</h2>
    <p>Open the demo, press <kbd>Space</kbd> and start moving things around. Like it? Grab the app, or build it from source.</p>
    <div class="cta-row center">
      <a class="btn btn-primary btn-lg" href="${href("/preview/")}">${icons.play}<span>Try it in your browser</span></a>
      <a class="btn btn-ghost btn-lg" href="${href("/downloads/")}">${icons.download}<span>Get the app</span></a>
      <a class="btn btn-ghost btn-lg" href="${REPO_URL}" rel="noopener">${icons.github}<span>Star on GitHub</span></a>
    </div>
  </div>
</section>`;

  const jsonld = JSON.stringify({
    "@context": "https://schema.org",
    "@type": "SoftwareApplication",
    name: "Ghostnote",
    applicationCategory: "MultimediaApplication",
    operatingSystem: "Windows, macOS, Linux",
    description: DESCRIPTION,
    softwareVersion: version,
    url: abs("/"),
    image: abs("og.png"),
    license: "https://opensource.org/licenses/MIT",
    isAccessibleForFree: true,
    offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
  });
  return page({ title: "Home", path: "/", body, jsonld, bodyClass: "home" });
}

/* ------------------------------------------------------------------ */
/* Downloads                                                          */
/* ------------------------------------------------------------------ */

const OSES = [
  { id: "windows", name: "Windows", note: "Windows 10 and 11, 64-bit", icon: "windowsOs", asset: "Installer (.exe) or MSI" },
  { id: "mac", name: "macOS", note: "Apple Silicon and Intel", icon: "apple", asset: "Disk image (.dmg)" },
  { id: "linux", name: "Linux", note: "64-bit; AppImage, .deb or .rpm", icon: "linux", asset: "AppImage, .deb, .rpm" },
];

export function downloads() {
  const body = `
<section class="page-head wrap">
  ${breadcrumbs([{ label: "Home", href: href("/") }, { label: "Downloads" }])}
  <h1>Download Ghostnote</h1>
  <p class="lede">Installers for Windows, macOS and Linux are published on GitHub Releases. Ghostnote is free and open source.</p>
  <p class="release-line" id="release-line" data-repo="${REPO}">
    <span class="chip static">v${VERSION} · early preview</span>
    <a href="${REPO_URL}/releases" rel="noopener" id="release-link">All releases ${icons.external}</a>
  </p>
</section>

<section class="wrap">
  <div class="dl-grid" id="dl-grid">
    ${OSES.map(
      (o) => `<article class="dl" data-os="${o.id}">
      <header><span class="ico lg">${icons[o.icon]}</span><div><h2>${o.name}</h2><p>${o.note}</p></div></header>
      <div class="dl-assets" data-assets><a class="btn btn-ghost solo" href="${REPO_URL}/releases" rel="noopener">${icons.download}<span>Open GitHub Releases</span></a></div>
      <p class="dl-status" data-status>Installers are attached to each release on GitHub.</p>
    </article>`,
    ).join("")}
  </div>
  <p class="notice" role="note">${icons.info}<span><strong>Installers are not code-signed yet.</strong> Windows SmartScreen and macOS Gatekeeper may warn the first time you launch Ghostnote. On Linux, make an AppImage executable with <code>chmod +x</code> before running it.</span></p>
</section>

<section class="sec wrap" id="source">
  <header class="sec-head left">
    <p class="eyebrow">Prefer to build it?</p>
    <h2>Build from source</h2>
    <p>You need <a href="https://rustup.rs" rel="noopener">Rust</a> (stable) and <a href="https://nodejs.org" rel="noopener">Node.js</a> 18 or newer. On Linux, install the <a href="https://v2.tauri.app/start/prerequisites/" rel="noopener">Tauri system dependencies</a> first.</p>
  </header>
  <div class="code"><div class="code-head"><span>bash</span><button type="button" class="copy" data-copy aria-label="Copy code">${icons.copy}<span>Copy</span></button></div><pre><code>git clone ${REPO_URL}.git
cd Ghostnote/ui
npm install
npm run tauri:dev      # run the desktop app with hot reload
npm run tauri:build    # or build an installer</code></pre></div>
  <p class="more"><a href="${href("/docs/getting-started/")}">Full install guide ${icons.arrow}</a> <a href="${href("/preview/")}">Or skip the install: open the live demo ${icons.arrow}</a></p>
</section>

<section class="sec wrap">
  <header class="sec-head left"><h2>Add some sounds</h2>
  <p>Ghostnote ships with drums, a synth, a sampler and effects. For more, fetch open-source VST synths such as Dexed and Surge XT with <code>npm run fetch-plugins</code> (verified against pinned SHA-256 hashes), or drop your own VST3 and VST2 plugins into <code>plugins/</code>. <a href="${href("/docs/plugins/")}">Plugin compatibility</a></p></header>
</section>`;
  return page({ title: "Downloads", path: "/downloads/", body, description: "Download Ghostnote for Windows, macOS and Linux, or build it from source. Free and open source." });
}

/* ------------------------------------------------------------------ */
/* About                                                              */
/* ------------------------------------------------------------------ */

export function about() {
  const body = `
<section class="page-head wrap">
  ${breadcrumbs([{ label: "Home", href: href("/") }, { label: "About" }])}
  <h1>About Ghostnote</h1>
  <p class="lede">A digital audio workstation that treats a song like a project you can trust, share and version.</p>
</section>

<section class="wrap prose-wrap">
  <div class="prose">
    <h2 id="what">What it is</h2>
    <p>Ghostnote is a free, open-source DAW written in Rust with a React interface in a Tauri shell. It is built around a fast, pattern-first workflow: sketch beats in the step sequencer, write melodies in the piano roll, arrange patterns into a song and mix everything through a 14-insert mixer with an effect chain.</p>
    <p>It is deliberately <em>not</em> trying to out-feature the big DAWs at multitrack recording, comping or warping. The aim is a workflow that stays out of your way, and projects that behave like source code.</p>

    <h2 id="principles">Principles</h2>
    <ul class="check">
      <li><strong>Open by default.</strong> Open source, an open plugin format (DSPF) and human-readable project files.</li>
      <li><strong>Projects you can trust.</strong> Plugins are requested by ID and pinned by hash, so a song still opens a year later.</li>
      <li><strong>Everywhere.</strong> Windows, macOS and Linux, and a browser demo for the curious.</li>
      <li><strong>Scriptable.</strong> The engine already renders offline; a command-line interface and an MCP server are on the wish list.</li>
    </ul>

    <h2 id="status">Status</h2>
    <p>Ghostnote is at <strong>v${VERSION}, an early preview</strong>. The core workflow works, but expect rough edges and breaking changes to project files and APIs. The Git-native project format and the in-app Source Control window are designs and mock-ups for now; see <a href="${href("/docs/git-native/")}">Git-native projects</a> for what is real and what is planned.</p>

    <h2 id="built-with">Built with</h2>
    <div class="table-wrap"><table>
      <thead><tr><th>Layer</th><th>Technology</th></tr></thead>
      <tbody>
        <tr><td>Audio engine</td><td>Rust, <code>cpal</code>, a lock-free command queue</td></tr>
        <tr><td>Desktop shell</td><td>Tauri 2</td></tr>
        <tr><td>Interface</td><td>React and Vite, with a dockable window manager</td></tr>
        <tr><td>Plugins</td><td>VST3, VST2 and DSPF</td></tr>
      </tbody>
    </table></div>
    <p>See the <a href="${href("/docs/architecture/")}">architecture</a> overview for the crate layout.</p>

    <h2 id="community">Community</h2>
    <p>Ghostnote is made in the open by its contributors, started and maintained by <a href="https://github.com/TimurCravtov" rel="noopener">@TimurCravtov</a>. Issues and pull requests are welcome.</p>
    <ul>
      <li><a href="${REPO_URL}/issues/new/choose" rel="noopener">Report a bug or suggest a feature</a></li>
      <li><a href="${href("/docs/contributing/")}">Read the contributing guide</a></li>
      <li><a href="${REPO_URL}/blob/main/CODE_OF_CONDUCT.md" rel="noopener">Code of conduct</a></li>
    </ul>

    <h2 id="license">License</h2>
    <p>Ghostnote is dual-licensed under <a href="${REPO_URL}/blob/main/LICENSE-MIT" rel="noopener">MIT</a> or <a href="${REPO_URL}/blob/main/LICENSE-APACHE" rel="noopener">Apache-2.0</a>, at your option. Unless you say otherwise, contributions are licensed the same way.</p>
  </div>
</section>`;
  return page({ title: "About", path: "/about/", body, description: "About Ghostnote: a free, open-source DAW built around a fast pattern-first workflow and projects that behave like source code." });
}

/* ------------------------------------------------------------------ */
/* Docs                                                               */
/* ------------------------------------------------------------------ */

const sidebar = (current) =>
  `<nav class="side" aria-label="Documentation">${DOC_GROUPS.map(
    (g) => `<div class="side-group"><h2>${g.title}</h2><ul>${g.slugs
      .map((s) => {
        const d = DOCS.find((x) => x.slug === s);
        return `<li><a href="${href(docUrl(s))}"${s === current ? ' aria-current="page"' : ""}>${esc(d.title)}${d.badge ? `<span class="pill">${d.badge}</span>` : ""}</a></li>`;
      })
      .join("")}</ul></div>`,
  ).join("")}</nav>`;

export function docPages() {
  const out = [];
  const index = [];
  const order = DOC_GROUPS.flatMap((g) => g.slugs).map((s) => DOCS.find((d) => d.slug === s));
  order.forEach((doc, i) => {
    const { html, headings, search } = renderDoc(doc);
    index.push(...search);
    const prev = order[i - 1];
    const next = order[i + 1];
    const toc = headings.length
      ? `<aside class="toc" aria-label="On this page"><h2>On this page</h2><ul>${headings
          .map((h) => `<li class="d${h.depth}"><a href="#${h.id}">${esc(h.text)}</a></li>`)
          .join("")}</ul></aside>`
      : "";
    const body = `
<div class="wrap docs">
  <button type="button" class="side-toggle" data-side-toggle aria-expanded="false">${icons.book}<span>Docs menu</span></button>
  ${sidebar(doc.slug)}
  <article class="doc">
    ${breadcrumbs([{ label: "Home", href: href("/") }, { label: "Docs", href: doc.slug ? href("/docs/") : undefined }, ...(doc.slug ? [{ label: doc.title }] : [])])}
    <h1>${esc(doc.title)}${doc.badge ? `<span class="pill">${doc.badge}</span>` : ""}</h1>
    <p class="lede">${esc(doc.desc)}</p>
    <div class="prose doc-body">${html}</div>
    <footer class="doc-foot">
      <a class="edit" href="${editUrl(doc)}" rel="noopener">${icons.code}<span>Edit this page on GitHub</span></a>
      <div class="pager">
        ${prev ? `<a class="prev" href="${href(docUrl(prev.slug))}"><small>Previous</small><span>${esc(prev.title)}</span></a>` : "<span></span>"}
        ${next ? `<a class="next" href="${href(docUrl(next.slug))}"><small>Next</small><span>${esc(next.title)}</span></a>` : "<span></span>"}
      </div>
    </footer>
  </article>
  ${toc}
</div>`;
    out.push({
      path: docUrl(doc.slug),
      html: page({ title: doc.slug ? doc.title : "Documentation", path: docUrl(doc.slug), body, description: doc.desc, section: "/docs/", bodyClass: "docs-page" }),
    });
  });
  return { pages: out, index };
}

/* ------------------------------------------------------------------ */
/* 404                                                                */
/* ------------------------------------------------------------------ */

export function notFound() {
  const body = `
<section class="wrap nf">
  <p class="eyebrow">404</p>
  <h1>This page drifted off the beat</h1>
  <p class="lede">The page you are looking for does not exist or has moved.</p>
  <div class="cta-row center">
    <a class="btn btn-primary" href="${href("/")}">Back home</a>
    <a class="btn btn-ghost" href="${href("/docs/")}">Browse the docs</a>
    <a class="btn btn-ghost" href="${href("/preview/")}">Open the demo</a>
  </div>
</section>`;
  return page({ title: "Page not found", path: "/404.html", body, noindex: true });
}
