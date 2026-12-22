import { REPO, REPO_URL, SPONSOR_URL, PLUGINS_URL, VERSION, TAGLINE, DESCRIPTION, href, abs, esc } from "./config.mjs";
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
  { icon: "grid", title: "Pattern-first workflow", text: "A step sequencer with 16 and 32 step grids, per-channel volume and pan, swing and up to 128 patterns. Sketch a beat in seconds." },
  { icon: "key", title: "Piano roll", text: "Draw, move and resize notes, shape velocity in its own lane, and play from your computer keyboard." },
  { icon: "windows", title: "Windows like FL Studio", text: "Drag a tab to re-dock it, split the screen, float, pin, maximize or resize any window. Your layout is remembered." },
  { icon: "sliders", title: "16-insert mixer", text: "Master plus 16 inserts with 8 effect slots each, drag-and-drop ordering, bypass and live level meters." },
  { icon: "plug", title: "VST3, VST2 and DSPF", text: "Host third-party instruments and effects, or write your own with the open C-ABI plugin format." },
  { icon: "wave", title: "Built-in sounds", text: "30 plugins ready to go: drums, synths, a sampler, everything for a mix and a full set for vocals." },
];

// What comes with Ghostnote (crates/plugins-builtin).
const BUILT_IN = [
  {
    icon: "key",
    title: "Instruments",
    items: [
      ["Drum kit", "analog-style kick, snare, hi-hat, clap, tom and cymbal"],
      ["Percussion", "cowbell, shaker, conga, wood block and more"],
      ["SubSynth", "eight voices, four waves and a resonant filter"],
      ["Ghostnote Pluck", "a plucked string, from nylon guitar to bass"],
      ["Sampler", "plays any sound across the keyboard"],
      ["Sine, Triangle, Square, Saw", "plain waves, clean at every pitch"],
    ],
  },
  {
    icon: "sliders",
    title: "Mixing and mastering",
    items: [
      ["Ghostnote Equalizer", "seven bands over a live spectrum"],
      ["3-Band EQ and Compressor", "quick tone and level control"],
      ["Studio Reverb and Stereo Delay", "space and echoes"],
      ["Stereo Chorus and Warm Saturator", "width and grit"],
      ["Ghostnote Soft Clip", "louder, with a curve you can shape"],
      ["Master Limiter, Master Tone & Width", "the finishing touches"],
    ],
  },
  {
    icon: "wave",
    title: "Vocals",
    items: [
      ["Ghostnote Tune", "pitch correction, from gentle to robotic"],
      ["Ghostnote Harmony", "up to three backing voices in your key"],
      ["Vocal Strip", "low cut, tone, compression and warmth"],
      ["Vocal Doubler", "the same singer again, left and right"],
      ["De-Esser and Noise Gate", "less hiss, quiet pauses"],
      ["Ready-made chains", "all of it set up in one click"],
    ],
  },
];

/** A picture with a caption; a click opens it in full size. */
const shot = (name, alt, w, h, title, text, cls = "") => `<figure class="shot reveal${cls ? " " + cls : ""}">
      <a href="${href("assets/img/" + name)}" aria-label="${esc(title)}: open the full picture">${img(name, alt, w, h, 'loading="lazy" decoding="async"')}</a>
      <figcaption><strong>${esc(title)}</strong> ${esc(text)}</figcaption>
    </figure>`;

export function home({ version = VERSION }) {
  const body = `
<section class="hero">
  <div class="wrap hero-in">
    <a class="chip reveal" href="${href("/docs/")}">v${esc(version)} · open source ${icons.arrow}</a>
    <h1 class="reveal">Your free, <span class="nw">open-source</span> studio for <em>beats, melodies</em> and mixes.</h1>
    <p class="lede reveal">Sketch a beat in the step sequencer, write melodies in the piano roll, arrange a song and mix it, in a fast desktop app with an open plugin format. Or try it right now in your browser.</p>
    <div class="cta-row reveal">
      <a class="btn btn-primary btn-lg" href="${href("/preview/")}">${icons.play}<span>Try it in your browser</span></a>
      <a class="btn btn-ghost btn-lg" href="${href("/downloads/")}" data-dl-open>${icons.download}<span data-dl-label>Download</span></a>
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
  <div><strong>16</strong><span>mixer inserts, 8 effect slots each</span></div>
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

<section class="sec wrap" id="screenshots">
  <header class="sec-head reveal">
    <p class="eyebrow">Screenshots</p>
    <h2>See your whole song at once</h2>
  </header>
  <div class="shots">
    ${shot("playlist.webp", "The playlist with patterns on four tracks, an overview of the whole song on top and bars 13 to 16 marked to repeat", 1800, 760, "Playlist", "Arrange patterns into a song, with an overview of everything on top. Mark any part to play it again and again.", "wide")}
    ${shot("piano-roll.webp", "The piano roll with a guitar solo playing", 1800, 875, "Piano roll", "Draw a melody, shape how hard each note is played and follow along as it plays.")}
    ${shot("versions.webp", "The version history panel next to the channel rack, playlist and mixer", 1800, 1075, "Version history", "Every saved version of the song, next to the song itself.")}
  </div>
</section>

<section class="sec wrap" id="built-in">
  <header class="sec-head reveal">
    <p class="eyebrow">Built-in plugins</p>
    <h2>30 plugins before you install a single one</h2>
    <p>Fourteen instruments and sixteen effects come with Ghostnote, enough to take a song from the first beat to the master.</p>
  </header>
  <div class="grid3 plug-lists">
    ${BUILT_IN.map((g) => `<article class="card reveal"><span class="ico">${icons[g.icon]}</span><h3>${esc(g.title)}</h3><ul>${g.items.map(([n, t]) => `<li><strong>${esc(n)}</strong> ${esc(t)}</li>`).join("")}</ul></article>`).join("")}
  </div>
  <div class="shots plug-shots">
    ${shot("plugin-equalizer.webp", "Ghostnote Equalizer with seven coloured bands over the live spectrum of a bass", 1752, 760, "Ghostnote Equalizer", "Drag the bands right on the spectrum of what is playing.", "wide")}
    ${shot("plugin-tune.webp", "Ghostnote Tune with key, scale and voice, and knobs for speed, amount and humanize", 754, 720, "Ghostnote Tune", "Takes the key from your song and keeps the voice in it.", "third")}
    ${shot("plugin-harmony.webp", "Ghostnote Harmony with a voice a third above and a voice a fifth above", 754, 580, "Ghostnote Harmony", "One singer becomes a small choir.", "third")}
    ${shot("plugin-softclip.webp", "Ghostnote Soft Clip with its curve", 754, 787, "Ghostnote Soft Clip", "Push the master louder and see what it does to the peaks.", "third")}
  </div>
  <p class="more reveal"><a href="${href("/preview/")}">Try the equalizer in the demo ${icons.arrow}</a> <a href="${href("/docs/features/")}">See every feature ${icons.arrow}</a></p>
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
      <p class="more"><a href="${PLUGINS_URL}">Play our own plugins ${icons.arrow}</a> <a href="${href("/docs/plugins/")}">Plugin compatibility ${icons.arrow}</a> <a href="${href("/docs/dspf/")}">Write a plugin ${icons.arrow}</a></p>
    </header>
    <div class="formats reveal">
      <div class="format"><strong>VST3</strong><span>Instrument and effect</span></div>
      <div class="format"><strong>VST2</strong><span>Instrument and effect</span></div>
      <div class="format"><strong>DSPF</strong><span>Open C-ABI, instrument and effect</span></div>
      <p class="tags">${["Dexed", "Surge XT", "Monique", "JC303", "String Machine", "Airwindows", "Dragonfly reverbs"].map((t) => `<span>${t}</span>`).join("")}</p>
    </div>
  </div>
  <div class="own">
    <a class="own-card reveal" href="${PLUGINS_URL}plugins/guitar/">
      ${img("ghostnote-guitar.webp", "The window of Ghostnote Guitar", 1040, 634, 'loading="lazy" decoding="async"')}
      <span><strong>Ghostnote Guitar</strong> Seven guitars that play like guitars. Our own free VST3. ${icons.arrow}</span>
    </a>
    <a class="own-card reveal" href="${PLUGINS_URL}plugins/synth/">
      ${img("ghostnote-synth.webp", "The window of Ghostnote Synth", 1040, 634, 'loading="lazy" decoding="async"')}
      <span><strong>Ghostnote Synth</strong> Wobbles, growls and everything around them. Our own free VST3. ${icons.arrow}</span>
    </a>
  </div>
</section>

<section class="sec wrap" id="versions">
  <div class="split rev">
    <div class="tree reveal">
      <div class="code"><div class="code-head"><span>Night Drive.gnote</span></div><pre><code>main
├─ e5d0e11  faster chorus          just now
├─ 9b41c07  new bass line          yesterday
└─ d5d9fa4  first beat             last week

half-time-idea
└─ 3a7f2b9  what if it was slower  2 days ago</code></pre></div>
    </div>
    <header class="sec-head left reveal">
      <p class="eyebrow">Version control</p>
      <h2>Every version of your song, in one file</h2>
      <p>Save a version with a name, see what it changed, and open it again whenever you like. Branch off to try an idea without touching the song that works. It is built into Ghostnote and kept inside the project's <code>.gnote</code> file: nothing to install, no folder of <code>song-final-v7</code> copies.</p>
      <p class="more"><a href="${href("/docs/project-files/")}">How it works ${icons.arrow}</a></p>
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
        <tr><td>No history: going back means a folder of copies</td><td>Version control built in: save, see and open versions of a song</td></tr>
        <tr><td>"Missing plugin" a year later</td><td>Plugins requested by ID and pinned in a lock file with SHA-256 hashes</td></tr>
        <tr><td>Proprietary, hard-to-read formats</td><td>Open, documented files and the open DSPF plugin format</td></tr>
        <tr><td>"What if the chorus were half-time?" means copying the project</td><td>Make a branch inside the same project file</td></tr>
        <tr><td>No way for tools or agents to drive the app</td><td>An MCP server and in-app agents, with every change in the undo history</td></tr>
        <tr><td>Rendering needs the GUI</td><td>One command renders a project to WAV or MP3, no window needed</td></tr>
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
      <a class="btn btn-ghost btn-lg" href="${href("/downloads/")}" data-dl-open>${icons.download}<span>Get the app</span></a>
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
    <span class="chip static">v${VERSION} · open source</span>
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
    <p>You need <a href="https://rustup.rs" rel="noopener">Rust</a> (stable), <a href="https://nodejs.org" rel="noopener">Node.js</a> 18 or newer and <a href="https://git-scm.com/downloads" rel="noopener">Git</a> to clone the repository. On Linux, install the <a href="https://v2.tauri.app/start/prerequisites/" rel="noopener">Tauri system dependencies</a> first.</p>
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
  <p>Ghostnote ships with drums, a synth, a sampler and effects. For more, get our own <a href="${PLUGINS_URL}">guitar and synth</a>, fetch open-source VST synths such as Dexed and Surge XT with <code>npm run fetch-plugins</code> (verified against pinned SHA-256 hashes), or drop your own VST3 and VST2 plugins into <code>plugins/</code>. <a href="${href("/docs/plugins/")}">Plugin compatibility</a></p></header>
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
    <p>It is deliberately <em>not</em> trying to out-feature the big DAWs at multitrack recording, comping or warping. The aim is a workflow that stays out of your way, and projects with real version control.</p>

    <h2 id="principles">Principles</h2>
    <ul class="check">
      <li><strong>Open by default.</strong> Open source, an open plugin format (DSPF) and a documented project file.</li>
      <li><strong>Projects you can trust.</strong> Plugins are requested by ID and pinned by hash, so a song still opens a year later.</li>
      <li><strong>Everywhere.</strong> Windows, macOS and Linux, and a browser demo for the curious.</li>
      <li><strong>Scriptable.</strong> The engine already renders offline; a command-line interface and an MCP server are on the wish list.</li>
    </ul>

    <h2 id="status">Status</h2>
    <p>Ghostnote is at <strong>v${VERSION}</strong>. The core workflow works end to end. The installers are not code-signed yet, so Windows and macOS warn the first time you open them. A project is a single <code>.gnote</code> file with version control built in: versions, history and branches. Merging branches is not supported yet. See <a href="${href("/docs/project-files/")}">Project files</a> for the details.</p>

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

    <h2 id="support">Support</h2>
    <p>Ghostnote is free, with no ads and no account. If it is useful to you, you can support its development by <a href="${SPONSOR_URL}" rel="noopener">sponsoring it on GitHub</a>. Starring the repository and telling a friend help too.</p>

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

/* ------------------------------------------------------------------ */
/* Terms and privacy                                                  */
/* ------------------------------------------------------------------ */

const LEGAL_UPDATED = "17 December 2026";

const legalPage = ({ title, path, lede, body, description }) =>
  page({
    title,
    path,
    description,
    body: `
<section class="page-head wrap">
  ${breadcrumbs([{ label: "Home", href: href("/") }, { label: title }])}
  <h1>${esc(title)}</h1>
  <p class="lede">${lede}</p>
  <p class="release-line"><span class="chip static">Last updated ${LEGAL_UPDATED}</span></p>
</section>

<section class="wrap prose-wrap">
  <div class="prose">
${body}
  </div>
</section>`,
  });

export function terms() {
  const body = `
    <h2 id="scope">1. What these terms cover</h2>
    <p>These terms apply to this website and to the Ghostnote software, including the desktop app, the browser demo and the installers published on <a href="${REPO_URL}/releases" rel="noopener">GitHub Releases</a>. By using them you agree to these terms. If you do not agree, please do not use them.</p>

    <h2 id="license">2. The software is open source</h2>
    <p>Ghostnote is licensed under <a href="${REPO_URL}/blob/main/LICENSE-MIT" rel="noopener">MIT</a> or <a href="${REPO_URL}/blob/main/LICENSE-APACHE" rel="noopener">Apache-2.0</a>, at your option. Those licenses, not these terms, decide what you may do with the source code and the builds. Nothing here takes away a right the license gives you.</p>
    <p>This site's text and the project documentation are part of the same repository and carry the same license unless a file says otherwise.</p>

    <h2 id="preview">3. No warranty</h2>
    <p>Ghostnote is at <strong>v${VERSION}</strong> and is young software, so expect bugs. The software and this website are provided <strong>"as is", without warranty of any kind</strong>, as set out in the license. <strong>Keep backups of your music.</strong> Version history lives inside the project file, so it is not a backup: if the file is lost, so is its history. You are responsible for your own copies.</p>

    <h2 id="liability">4. Limitation of liability</h2>
    <p>To the fullest extent the law allows, the authors and contributors are not liable for any loss or damage arising from the use of, or the inability to use, Ghostnote or this site. That includes lost or corrupted projects, loud or unexpected audio, hardware or hearing damage from playback levels, and problems caused by third-party plugins. Some places do not allow these limits, and then they apply only as far as the law permits.</p>

    <h2 id="content">5. Your music and your files</h2>
    <p>What you make with Ghostnote is yours. Projects, samples and exports stay on your computer; the project does not upload them anywhere (see the <a href="${href("/privacy/")}">privacy policy</a>). You are responsible for having the rights to the samples, recordings and plugins you use and for how you share or release your work.</p>

    <h2 id="third-party">6. Third-party software and services</h2>
    <ul>
      <li><strong>Plugins.</strong> VST2, VST3 and other plugins you load, and the open-source plugins that <code>npm run fetch-plugins</code> can download, come from other people and have their own licenses and terms. Ghostnote does not change them.</li>
      <li><strong>GitHub.</strong> This site is hosted on GitHub Pages, and the source code, releases and issues live on GitHub. Your use of GitHub is governed by GitHub's own terms and privacy statement.</li>
      <li><strong>Links.</strong> We are not responsible for the content of sites we link to.</li>
    </ul>

    <h2 id="conduct">7. Community spaces</h2>
    <p>Issues, pull requests and discussions follow the <a href="${REPO_URL}/blob/main/CODE_OF_CONDUCT.md" rel="noopener">Code of Conduct</a>. Contributions are licensed under the same MIT or Apache-2.0 terms as the project, unless you say otherwise when you submit them.</p>

    <h2 id="changes">8. Changes</h2>
    <p>We may update these terms as the project changes. The date at the top shows the last update, and every earlier version is kept in the <a href="${REPO_URL}/commits/main/site/src/pages.mjs" rel="noopener">repository history</a>. Continuing to use Ghostnote after a change means you accept the new terms.</p>

    <h2 id="contact">9. Contact</h2>
    <p>Questions about these terms: <a href="${REPO_URL}/issues/new/choose" rel="noopener">open an issue on GitHub</a>.</p>`;
  return legalPage({
    title: "Terms of Use",
    path: "/terms/",
    lede: "Plain-language terms for using the Ghostnote website and software.",
    description: "Terms of use for the Ghostnote website and software: open-source license, no warranty, your music, third-party plugins.",
    body,
  });
}

export function privacy() {
  const body = `
    <h2 id="short">The short version</h2>
    <p>Ghostnote has <strong>no accounts, no analytics, no advertising and no cookies</strong>. The desktop app and the browser demo do not send your music, your projects or information about you to the Ghostnote project. The sections below say exactly what does leave your computer, and when.</p>

    <h2 id="app">1. The desktop app</h2>
    <ul>
      <li><strong>Everything stays local.</strong> Projects, samples and exports are written to locations you choose. The app contains no telemetry and no crash reporting, and does not check for updates by itself.</li>
      <li><strong>Version history is in your project file.</strong> Ghostnote keeps versions and branches inside the <code>.gnote</code> file and does not upload them. Each version records its name, the time and the user name of your account on this computer. <em>If you send someone a <code>.gnote</code> file, they get its history too</em>, including samples used in earlier versions. A copy made with Save version contains only that version and the ones before it.</li>
      <li><strong>Plugins.</strong> Plugins you load are third-party code that runs on your computer and may have their own data practices. Ghostnote does not control them.</li>
    </ul>

    <h2 id="storage">2. What is stored in your browser</h2>
    <p>The desktop app and the live demo remember a few interface settings in your browser's local storage on your own device: your window layout, your chosen audio output device name, your last export settings and the directory you last saved a version to. They are never sent anywhere and you can delete them at any time by clearing the site data for this page. This website uses no cookies.</p>

    <h2 id="demo">3. The live demo</h2>
    <p>The <a href="${href("/preview/")}">live demo</a> runs entirely in your browser with simulated project data. Sound is generated locally with the Web Audio API. Nothing you do in it is uploaded.</p>

    <h2 id="site">4. This website</h2>
    <ul>
      <li><strong>Hosting.</strong> The site is a static site on GitHub Pages. GitHub, as the host, receives your IP address and request details when you load a page and may log them under <a href="https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement" rel="noopener">its privacy statement</a>. We do not receive that data.</li>
      <li><strong>Fonts and scripts</strong> are served from this site. No analytics, tracking pixels or third-party widgets are loaded.</li>
      <li><strong>Downloads page and the Download pop-up.</strong> To show the latest installers, your browser asks the GitHub API (<code>api.github.com</code>) for this project's latest release, on the Downloads page and when you press a Download button, not when you merely open another page. GitHub sees that request like any other visit. The download links themselves go to GitHub Releases.</li>
      <li><strong>Search.</strong> The docs search runs in your browser against an index served from this site.</li>
    </ul>

    <h2 id="data">5. Personal data we hold</h2>
    <p>None. The project does not operate a database, a mailing list or a user account system. If you write to us on GitHub (issues, pull requests, discussions), what you post there is public and handled by GitHub under its own terms.</p>

    <h2 id="children">6. Children</h2>
    <p>The site and software are not directed at children and do not knowingly collect any information from anyone.</p>

    <h2 id="changes">7. Changes</h2>
    <p>If Ghostnote ever adds something that sends data off your computer (for example update checks or a plugin registry), this page will be updated first and the feature will be described here. Earlier versions are kept in the <a href="${REPO_URL}/commits/main/site/src/pages.mjs" rel="noopener">repository history</a>.</p>

    <h2 id="contact">8. Contact</h2>
    <p>Questions about privacy: <a href="${REPO_URL}/issues/new/choose" rel="noopener">open an issue on GitHub</a>. See also the <a href="${href("/terms/")}">terms of use</a>.</p>`;
  return legalPage({
    title: "Privacy Policy",
    path: "/privacy/",
    lede: "What Ghostnote and this website do, and do not do, with your data.",
    description: "Privacy policy for Ghostnote: no accounts, no analytics, no cookies, and your music stays on your computer.",
    body,
  });
}
