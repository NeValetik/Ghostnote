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

  /* ---- downloads: highlight this OS and list the latest release's files ---- */
  const grid = $("#dl-grid");
  if (grid) {
    const ua = navigator.userAgentData?.platform || navigator.platform || "";
    const full = navigator.userAgent;
    const os = /android|iphone|ipad/i.test(full) ? null : /win/i.test(ua + full) ? "windows" : /mac/i.test(ua + full) ? "mac" : /linux|x11|cros/i.test(ua + full) ? "linux" : null;
    if (os) $(`.dl[data-os="${os}"]`)?.classList.add("rec");

    const classify = (name) => {
      const n = name.toLowerCase();
      if (n.startsWith("linuxdeploy")) return null; // Tauri build tools, not installers
      if (/\.(msi)$/.test(n)) return ["windows", "Windows installer (.msi)", 2];
      if (/(setup)?\.exe$/.test(n)) return ["windows", "Windows installer (.exe)", 1];
      if (/\.dmg$/.test(n)) return ["mac", /aarch64|arm64/.test(n) ? "Apple Silicon (.dmg)" : /x64|x86_64|intel/.test(n) ? "Intel (.dmg)" : "Disk image (.dmg)", /aarch64|arm64/.test(n) ? 1 : 2];
      if (/\.appimage$/.test(n)) return ["linux", "AppImage", 1];
      if (/\.deb$/.test(n)) return ["linux", "Debian / Ubuntu (.deb)", 2];
      if (/\.rpm$/.test(n)) return ["linux", "Fedora / RHEL (.rpm)", 3];
      return null;
    };
    const size = (b) => (b > 1e6 ? (b / 1e6).toFixed(0) + " MB" : Math.round(b / 1e3) + " KB");
    const repo = $("#release-line").dataset.repo;

    fetch(`https://api.github.com/repos/${repo}/releases/latest`, { headers: { Accept: "application/vnd.github+json" } })
      .then((r) => (r.status === 404 ? null : r.ok ? r.json() : Promise.reject(r.status)))
      .then((rel) => {
        if (!rel) {
          $$("[data-status]").forEach((s) => (s.textContent = "No release has been published yet. Build from source below, or watch the repository on GitHub."));
          return;
        }
        const files = (rel.assets || []).map((a) => ({ a, c: classify(a.name) })).filter((x) => x.c);
        ["windows", "mac", "linux"].forEach((id) => {
          const card = $(`.dl[data-os="${id}"]`);
          const mine = files.filter((x) => x.c[0] === id).sort((x, y) => x.c[2] - y.c[2]);
          if (!mine.length) {
            $("[data-status]", card).textContent = `Latest release ${rel.tag_name} has no ${id === "mac" ? "macOS" : id[0].toUpperCase() + id.slice(1)} files attached.`;
            return;
          }
          $("[data-assets]", card).innerHTML = mine
            .map(({ a, c }, i) => `<a class="btn ${i === 0 ? "btn-primary" : "btn-ghost"}" href="${a.browser_download_url}" rel="noopener"><span>${c[1]}</span><small>${size(a.size)}</small></a>`)
            .join("");
          $("[data-status]", card).textContent = `Version ${rel.tag_name.replace(/^v/, "")}`;
        });
        const link = $("#release-link");
        link.href = rel.html_url;
        link.firstChild.textContent = `Release notes for ${rel.tag_name} `;
      })
      .catch(() => {});
  }
})();
