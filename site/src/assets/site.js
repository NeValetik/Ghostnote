/* Ghostnote website: small, dependency-free enhancements. The site works without any of this. */
(() => {
  "use strict";
  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const BASE = document.body.dataset.base || "/";
  const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;

  /* ---- mobile menus ---- */
  const menu = $("[data-menu]");
  const nav = $("#site-nav");
  menu?.addEventListener("click", () => {
    const open = nav.classList.toggle("open");
    menu.setAttribute("aria-expanded", String(open));
  });
  const sideBtn = $("[data-side-toggle]");
  sideBtn?.addEventListener("click", () => {
    const open = $(".side").classList.toggle("open");
    sideBtn.setAttribute("aria-expanded", String(open));
  });

  /* ---- reveal on scroll ---- */
  const reveals = $$(".reveal");
  if ("IntersectionObserver" in window && !reduce) {
    const io = new IntersectionObserver(
      (entries) => entries.forEach((e) => e.isIntersecting && (e.target.classList.add("in"), io.unobserve(e.target))),
      { rootMargin: "0px 0px -8% 0px", threshold: 0.08 },
    );
    reveals.forEach((el) => io.observe(el));
  } else reveals.forEach((el) => el.classList.add("in"));

  /* ---- hero step sequencer ---- */
  const rack = $("[data-rack]");
  if (rack && !reduce) {
    const rows = $$(".pads", rack).map((r) => $$(".pad", r));
    let step = 0;
    let timer = null;
    const tick = () => {
      rows.forEach((pads) => {
        pads[(step + 15) % 16].classList.remove("now");
        pads[step].classList.add("now");
      });
      step = (step + 1) % 16;
    };
    const start = () => timer || (timer = setInterval(tick, 150)); // 100 BPM sixteenths
    const stop = () => (clearInterval(timer), (timer = null));
    new IntersectionObserver(([e]) => (e.isIntersecting ? start() : stop())).observe(rack);
    document.addEventListener("visibilitychange", () => (document.hidden ? stop() : null));
  }

  /* ---- copy buttons ---- */
  document.addEventListener("click", async (e) => {
    const btn = e.target.closest("[data-copy]");
    if (!btn) return;
    const code = $("code", btn.closest(".code"));
    try {
      await navigator.clipboard.writeText(code.textContent);
      const label = $("span", btn);
      btn.classList.add("done");
      label.textContent = "Copied";
      setTimeout(() => (btn.classList.remove("done"), (label.textContent = "Copy")), 1600);
    } catch {
      const r = document.createRange();
      r.selectNodeContents(code);
      getSelection().removeAllRanges();
      getSelection().addRange(r);
    }
  });

  /* ---- docs: table of contents scrollspy ---- */
  const tocLinks = $$(".toc a");
  if (tocLinks.length && "IntersectionObserver" in window) {
    const map = new Map(tocLinks.map((a) => [decodeURIComponent(a.hash.slice(1)), a]));
    const heads = [...map.keys()].map((id) => document.getElementById(id)).filter(Boolean);
    const set = (id) => tocLinks.forEach((a) => a.classList.toggle("on", map.get(id) === a));
    const spy = new IntersectionObserver(
      (entries) => entries.forEach((e) => e.isIntersecting && set(e.target.id)),
      { rootMargin: "-80px 0px -70% 0px" },
    );
    heads.forEach((h) => spy.observe(h));
  }

  /* ---- search palette (Ctrl/Cmd+K, "/") ---- */
  const pal = $("#palette");
  const input = $("#palette-q");
  const list = $("#palette-list");
  let index = null;
  let results = [];
  let sel = 0;
  let lastFocus = null;

  const load = () =>
    (index ??= fetch(BASE + "assets/search-index.json").then((r) => r.json()).catch(() => []));
  const norm = (s) => s.toLowerCase();
  const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const mark = (text, terms) => {
    let out = esc(text);
    terms.forEach((t) => t && (out = out.replace(new RegExp("(" + t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&") + ")", "ig"), "<mark>$1</mark>")));
    return out;
  };
  const snippet = (x, terms) => {
    const i = terms.map((t) => norm(x).indexOf(t)).filter((n) => n >= 0).sort((a, b) => a - b)[0] ?? 0;
    const s = Math.max(0, i - 40);
    return (s > 0 ? "…" : "") + x.slice(s, s + 150) + (x.length > s + 150 ? "…" : "");
  };

  async function search(q) {
    const data = await load();
    const terms = norm(q).split(/\s+/).filter(Boolean);
    if (!terms.length) {
      results = data.filter((d) => !d.u.includes("#")).slice(0, 9);
    } else {
      results = data
        .map((d) => {
          const t = norm(d.t);
          const x = norm(d.x);
          let score = 0;
          for (const w of terms) {
            if (t.includes(w)) score += t.split("›").pop().includes(w) ? 10 : 6;
            if (x.includes(w)) score += 2 + Math.min(x.split(w).length - 1, 6);
            if (!t.includes(w) && !x.includes(w)) return null;
          }
          return { d, score };
        })
        .filter(Boolean)
        .sort((a, b) => b.score - a.score)
        .slice(0, 12)
        .map((r) => r.d);
    }
    sel = 0;
    list.innerHTML = results.length
      ? results
          .map(
            (r, i) =>
              `<li role="option" id="pr-${i}" aria-selected="${i === 0}"><a href="${r.u}"><strong>${mark(r.t, terms)}</strong><small>${terms.length ? mark(snippet(r.x, terms), terms) : esc(r.x.slice(0, 110))}</small></a></li>`,
          )
          .join("")
      : `<li class="palette-empty">No results for “${esc(q)}”</li>`;
    $$("#palette-list a").forEach((a) => (a.href = BASE.replace(/\/$/, "") + a.getAttribute("href")));
  }
  const highlight = (n) => {
    if (!results.length) return;
    sel = (n + results.length) % results.length;
    $$("#palette-list li").forEach((li, i) => li.setAttribute("aria-selected", String(i === sel)));
    $("#pr-" + sel)?.scrollIntoView({ block: "nearest" });
  };
  const openPal = () => {
    lastFocus = document.activeElement;
    pal.hidden = false;
    document.body.style.overflow = "hidden";
    input.value = "";
    search("");
    input.focus();
  };
  const closePal = () => {
    pal.hidden = true;
    document.body.style.overflow = "";
    lastFocus?.focus?.();
  };
  $$("[data-search-open]").forEach((b) => b.addEventListener("click", openPal));
  pal?.addEventListener("click", (e) => e.target === pal && closePal());
  input?.addEventListener("input", () => search(input.value));
  input?.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") (e.preventDefault(), highlight(sel + 1));
    else if (e.key === "ArrowUp") (e.preventDefault(), highlight(sel - 1));
    else if (e.key === "Enter" && results[sel]) {
      e.preventDefault();
      location.href = $("#pr-" + sel + " a").href;
    }
  });
  document.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") (e.preventDefault(), pal.hidden ? openPal() : closePal());
    else if (e.key === "Escape" && !pal.hidden) closePal();
    else if (e.key === "/" && pal.hidden && !/^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement?.tagName)) (e.preventDefault(), openPal());
  });

  /* ---- downloads: the latest release, for the Downloads page and the Download pop-up ---- */
  const REPO = document.body.dataset.repo;
  const OS_NAME = { windows: "Windows", mac: "macOS", linux: "Linux" };
  const OS_HINT = {
    windows: "Run the installer. If Windows SmartScreen warns, choose More info, then Run anyway: the installers are not code-signed yet.",
    mac: "Open the .dmg and drag Ghostnote to Applications. The first time, right-click it and choose Open: the app is not signed by Apple yet.",
    linux: "Make an AppImage executable (chmod +x) and run it, or install the .deb or .rpm with your package manager.",
  };

  /** Which system this is, from the browser alone (nothing is sent anywhere). */
  const detect = () => {
    const full = navigator.userAgent;
    const ua = navigator.userAgentData?.platform || navigator.platform || "";
    const touch = navigator.maxTouchPoints > 1;
    if (/android|iphone|ipad|ipod/i.test(full) || (/mac/i.test(ua) && touch)) return { os: null, mobile: true };
    const os = /win/i.test(ua + full) ? "windows" : /mac/i.test(ua + full) ? "mac" : /linux|x11|cros/i.test(ua + full) ? "linux" : null;
    const pkg = /ubuntu|debian|mint|pop!_os/i.test(full) ? "deb" : /fedora|red hat|suse/i.test(full) ? "rpm" : "appimage";
    return { os, pkg, mobile: false };
  };
  const me = detect();

  const classify = (name) => {
    const n = name.toLowerCase();
    if (n.startsWith("linuxdeploy")) return null; // Tauri build tools, not installers
    if (/\.msi$/.test(n)) return { os: "windows", key: "msi", label: "Windows installer (.msi)", rank: 2 };
    if (/\.exe$/.test(n)) return { os: "windows", key: "exe", label: "Windows installer (.exe)", rank: 1 };
    if (/\.dmg$/.test(n)) {
      const arm = /aarch64|arm64/.test(n);
      const intel = /x64|x86_64|intel/.test(n);
      return { os: "mac", key: arm ? "arm" : "intel", label: arm ? "Apple Silicon (.dmg)" : intel ? "Intel (.dmg)" : "Disk image (.dmg)", rank: arm ? 1 : 2 };
    }
    if (/\.appimage$/.test(n)) return { os: "linux", key: "appimage", label: "AppImage", rank: 1 };
    if (/\.deb$/.test(n)) return { os: "linux", key: "deb", label: "Debian / Ubuntu (.deb)", rank: 2 };
    if (/\.rpm$/.test(n)) return { os: "linux", key: "rpm", label: "Fedora / RHEL (.rpm)", rank: 3 };
    return null;
  };
  const size = (b) => (b > 1e6 ? (b / 1e6).toFixed(0) + " MB" : Math.round(b / 1e3) + " KB");

  /** The latest release with its installers sorted out, asked for once. Resolves to null if none is published. */
  let releaseAsked;
  const latestRelease = () =>
    (releaseAsked ??= fetch(`https://api.github.com/repos/${REPO}/releases/latest`, { headers: { Accept: "application/vnd.github+json" } })
      .then((r) => (r.status === 404 ? null : r.ok ? r.json() : Promise.reject(r.status)))
      .then((rel) => {
        if (!rel) return null;
        const files = (rel.assets || []).map((a) => ({ a, c: classify(a.name) })).filter((x) => x.c);
        files.sort((x, y) => x.c.rank - y.c.rank);
        return { rel, files };
      })
      .catch((e) => {
        releaseAsked = undefined; // let a later click try again
        throw e;
      }));

  /* The Downloads page: mark this system and list each system's files. */
  const grid = $("#dl-grid");
  if (grid) {
    if (me.os) $(`.dl[data-os="${me.os}"]`)?.classList.add("rec");
    latestRelease()
      .then((got) => {
        if (!got) {
          $$("[data-status]").forEach((s) => (s.textContent = "No release has been published yet. Build from source below, or watch the repository on GitHub."));
          return;
        }
        const { rel, files } = got;
        ["windows", "mac", "linux"].forEach((id) => {
          const card = $(`.dl[data-os="${id}"]`);
          const mine = files.filter((x) => x.c.os === id);
          if (!mine.length) {
            $("[data-status]", card).textContent = `Latest release ${rel.tag_name} has no ${OS_NAME[id]} files attached.`;
            return;
          }
          $("[data-assets]", card).innerHTML = mine
            .map(({ a, c }, i) => `<a class="btn ${i === 0 ? "btn-primary" : "btn-ghost"}" href="${a.browser_download_url}" rel="noopener"><span>${c.label}</span><small>${size(a.size)}</small></a>`)
            .join("");
          $("[data-status]", card).textContent = `Version ${rel.tag_name.replace(/^v/, "")}`;
        });
        const chip = $("#release-line .chip");
        if (chip) chip.textContent = `${rel.tag_name} · early preview`;
        const link = $("#release-link");
        link.href = rel.html_url;
        link.firstChild.textContent = `Release notes for ${rel.tag_name} `;
      })
      .catch(() => {});
  }

  /* The Download pop-up: the right installer for this computer, from the latest release. */
  const pop = $("#dl-pop");
  const popBody = $("#dl-pop-body");
  const popVer = $("#dl-pop-ver");
  const triggers = $$("[data-dl-open]");
  if (pop && triggers.length) {
    // The buttons say what they will download, which needs nothing but this browser.
    if (me.os) $$("[data-dl-label]").forEach((l) => (l.textContent = `Download for ${OS_NAME[me.os]}`));

    // Which Mac this is: only Chromium says. Anything else gets Apple Silicon first, and Intel one line below.
    const macArm = async () => {
      try {
        const h = await navigator.userAgentData?.getHighEntropyValues?.(["architecture"]);
        return h?.architecture ? h.architecture === "arm" : null;
      } catch {
        return null;
      }
    };
    const choose = async (files, os) => {
      const mine = files.filter((x) => x.c.os === os);
      if (!mine.length) return { main: null, rest: [] };
      let want = mine[0];
      if (os === "mac") {
        const arm = await macArm();
        if (arm === false) want = mine.find((x) => x.c.key === "intel") || want;
      } else if (os === "linux") {
        want = mine.find((x) => x.c.key === me.pkg) || want;
      }
      return { main: want, rest: mine.filter((x) => x !== want) };
    };
    const fileLink = ({ a, c }, cls = "btn-ghost") =>
      `<a class="btn ${cls}" href="${a.browser_download_url}" rel="noopener" data-dl-file><span>${c.label}</span><small>${size(a.size)}</small></a>`;
    const say = (html) => (popBody.innerHTML = html);
    const fallback = `<a class="btn btn-ghost" href="${BASE}downloads/">All downloads</a>`;

    const render = async ({ rel, files }) => {
      const tag = rel.tag_name;
      popVer.textContent = tag;
      popVer.hidden = false;
      const others = ["windows", "mac", "linux"].filter((id) => id !== me.os);
      const picks = await Promise.all(others.map((id) => choose(files, id).then((p) => ({ id, ...p }))));
      let html = "";
      if (me.os) {
        const { main, rest } = await choose(files, me.os);
        if (main) {
          html += `<p class="dlpop-det">Detected <strong>${OS_NAME[me.os]}</strong></p>
          <a class="btn btn-primary btn-lg dlpop-main" href="${main.a.browser_download_url}" rel="noopener" data-dl-file data-dl-main><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3.5v12M7 11l5 5 5-5M4.5 20h15"/></svg> <span>Download for ${OS_NAME[me.os]} <em>${main.c.label}</em></span><small>${size(main.a.size)}</small></a>
          <p class="dlpop-started" id="dl-started" hidden>Downloading ${tag}. If nothing happens, <a href="${main.a.browser_download_url}" rel="noopener">use this link</a>.</p>
          <p class="dlpop-hint">${OS_HINT[me.os]}</p>`;
          if (rest.length) html += `<p class="dlpop-label">Also for ${OS_NAME[me.os]}</p><div class="dlpop-list">${rest.map((f) => fileLink(f)).join("")}</div>${me.os === "mac" ? `<p class="dlpop-sub">Not sure which Mac you have? Open the Apple menu, then About This Mac. Chips named M1 to M4 are Apple Silicon.</p>` : ""}`;
        } else html += `<p class="dlpop-hint">${tag} has no ${OS_NAME[me.os]} files attached yet.</p>`;
      } else {
        html += `<p class="dlpop-hint">${me.mobile ? "Ghostnote is a desktop app. Open this page on your computer to download it, or try it right here in the browser." : "Pick your system below."}</p>
        <a class="btn btn-primary" href="${BASE}preview/">Try the live demo</a>`;
      }
      const shown = picks.filter((p) => p.main);
      if (shown.length) html += `<p class="dlpop-label">${me.os ? "Other systems" : "Downloads"}</p><div class="dlpop-list">${shown.map((p) => `<a class="btn btn-ghost" href="${p.main.a.browser_download_url}" rel="noopener" data-dl-file><span>${OS_NAME[p.id]} <em>${p.main.c.label.replace(/^Windows installer /, "")}</em></span><small>${size(p.main.a.size)}</small></a>`).join("")}</div>`;
      html += `<p class="dlpop-foot"><a href="${rel.html_url}" rel="noopener">Release notes for ${tag}</a><a href="${BASE}downloads/">All downloads</a></p>`;
      say(html);
      $("[data-dl-main]", popBody)?.focus();
    };

    let lastFocus = null;
    const open = () => {
      lastFocus = document.activeElement;
      pop.hidden = false;
      document.body.style.overflow = "hidden";
      popVer.hidden = true;
      say(`<p class="dlpop-hint">Looking up the latest version…</p>`);
      $("[data-dl-close]", pop).focus();
      latestRelease()
        .then((got) => (got ? render(got) : say(`<p class="dlpop-hint">No release has been published yet. You can build Ghostnote from source, or try it in your browser.</p><div class="dlpop-list"><a class="btn btn-ghost" href="${BASE}downloads/#source">Build from source</a><a class="btn btn-ghost" href="${BASE}preview/">Live demo</a></div>`)))
        .catch(() => say(`<p class="dlpop-hint">Could not reach GitHub to look up the latest version. The Downloads page links to the releases directly.</p><div class="dlpop-list">${fallback}</div>`));
    };
    const close = () => {
      pop.hidden = true;
      document.body.style.overflow = "";
      lastFocus?.focus?.();
    };
    triggers.forEach((t) =>
      t.addEventListener("click", (e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.button) return; // let "open in a new tab" work
        e.preventDefault();
        open();
      }),
    );
    pop.addEventListener("click", (e) => {
      if (e.target === pop || e.target.closest("[data-dl-close]")) return close();
      if (e.target.closest("[data-dl-main]")) $("#dl-started")?.removeAttribute("hidden");
    });
    document.addEventListener("keydown", (e) => {
      if (pop.hidden) return;
      if (e.key === "Escape") return close();
      if (e.key !== "Tab") return;
      const f = $$("a[href], button", pop).filter((x) => !x.hidden && x.offsetParent !== null);
      if (!f.length) return;
      const first = f[0];
      const last = f[f.length - 1];
      if (e.shiftKey && document.activeElement === first) (e.preventDefault(), last.focus());
      else if (!e.shiftKey && document.activeElement === last) (e.preventDefault(), first.focus());
    });
  }
})();
