import React, { useEffect, useState } from "react";
import { Heart, X } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "../bridge";
import changelog from "../../../CHANGELOG.md?raw";
import pkg from "../../package.json?raw";
import registryJson from "../../../plugins/default-plugins.json?raw";
import "./AboutDialog.css";

const VERSION: string = (JSON.parse(pkg) as { version: string }).version;
const SEEN_KEY = "ghostnote.seenVersion";
const OPEN_EVENT = "ghostnote:about";

type Tab = "about" | "news" | "plugins";

interface RegistryEntry {
  name: string;
  kind: string;
  license: string;
  source: string;
}

/** The free plugins Ghostnote can download: one row per plugin, whatever platforms it ships for. */
const OPEN_SOURCE_PLUGINS: RegistryEntry[] = (() => {
  const seen = new Set<string>();
  return (JSON.parse(registryJson) as { plugins: RegistryEntry[] }).plugins.filter((p) => {
    if (seen.has(p.name)) return false;
    seen.add(p.name);
    return true;
  });
})();

const LINKS = ["https://timurcravtov.github.io/Ghostnote/", "https://github.com/TimurCravtov/Ghostnote"];
const SPONSOR = "https://github.com/sponsors/TimurCravtov";

export const ExternalLink: React.FC<{ href: string; label?: React.ReactNode }> = ({ href, label }) => {
  const [copied, setCopied] = useState(false);
  const open = (e: React.MouseEvent) => {
    // The desktop webview doesn't open links itself. If the app can't either, leave it on the clipboard.
    if (!isTauri) return;
    e.preventDefault();
    invoke("open_link", { link: href }).catch(() => {
      void navigator.clipboard.writeText(href).then(() => setCopied(true));
    });
  };
  return (
    <a href={href} target="_blank" rel="noreferrer" onClick={open}>
      {copied ? "Link copied" : (label ?? href.replace(/^https:\/\//, "").replace(/\/$/, ""))}
    </a>
  );
};

/** Opens the About window, on either of its tabs. */
export function openAbout(tab: Tab) {
  window.dispatchEvent(new CustomEvent<Tab>(OPEN_EVENT, { detail: tab }));
}

/** The few bits of markdown the changelog uses: two heading levels, lists, paragraphs and `code`. */
function renderChangelog(md: string): React.ReactNode[] {
  const inline = (text: string) =>
    text.split(/`([^`]+)`/).map((part, i) => (i % 2 ? <code key={i}>{part}</code> : part));
  const out: React.ReactNode[] = [];
  let items: React.ReactNode[] = [];
  const flush = () => {
    if (items.length) out.push(<ul key={`ul${out.length}`}>{items}</ul>);
    items = [];
  };
  md.split(/\r?\n/).forEach((line, i) => {
    if (line.startsWith("- ")) {
      items.push(<li key={i}>{inline(line.slice(2))}</li>);
      return;
    }
    flush();
    if (line.startsWith("## ")) {
      const name = line.slice(3).replace(/^\[(.+)\]$/, "$1");
      out.push(
        <h3 key={i} className="about-release">
          {name}
          {name === VERSION && <span className="about-version">current version</span>}
        </h3>
      );
    } else if (line.startsWith("### ")) {
      out.push(<h4 key={i} className="about-section">{line.slice(4)}</h4>);
    } else if (line.trim() && !line.startsWith("# ")) {
      out.push(<p key={i} className="about-text">{inline(line)}</p>);
    }
  });
  flush();
  return out;
}

/** Help > About and Help > What's new, plus a notice shown once after the version changes. */
export const AboutDialog: React.FC = () => {
  const [tab, setTab] = useState<Tab | null>(null);
  const [notice, setNotice] = useState(() => localStorage.getItem(SEEN_KEY) !== VERSION);

  useEffect(() => {
    const onOpen = (e: Event) => setTab((e as CustomEvent<Tab>).detail);
    window.addEventListener(OPEN_EVENT, onOpen);
    return () => window.removeEventListener(OPEN_EVENT, onOpen);
  }, []);

  const open = tab !== null;
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      // The dialog owns the keyboard: no notes or shortcuts while it is up.
      e.stopPropagation();
      if (e.key === "Escape") setTab(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open]);

  const dismiss = () => {
    localStorage.setItem(SEEN_KEY, VERSION);
    setNotice(false);
  };

  return (
    <>
      {notice && !open && (
        <div className="about-notice" role="status">
          <span>You're on Ghostnote {VERSION}</span>
          <button
            className="primary"
            onClick={() => {
              dismiss();
              setTab("news");
            }}
          >
            What's new
          </button>
          <button onClick={dismiss} title="Dismiss" aria-label="Dismiss">
            <X size={13} />
          </button>
        </div>
      )}
      {open && (
        <div className="gitreq-backdrop" onMouseDown={(e) => e.target === e.currentTarget && setTab(null)}>
          <div className="gitreq about" role="dialog" aria-modal="true" aria-label="About Ghostnote">
            <div className="gitreq-titlebar">
              <span className="gitreq-titlebar-mark" aria-hidden="true" />
              <span>Ghostnote</span>
            </div>
            <div className="about-tabs">
              <button className={`about-tab ${tab === "about" ? "active" : ""}`} onClick={() => setTab("about")}>
                About
              </button>
              <button className={`about-tab ${tab === "news" ? "active" : ""}`} onClick={() => setTab("news")}>
                What's new
              </button>
              <button className={`about-tab ${tab === "plugins" ? "active" : ""}`} onClick={() => setTab("plugins")}>
                Open source
              </button>
            </div>
            <div className="about-body">
              {tab === "about" ? (
                <div className="about-hero">
                  <img src={`${import.meta.env.BASE_URL}logo.png`} alt="" draggable={false} />
                  <h2>Ghostnote</h2>
                  <span className="about-version">Version {VERSION}</span>
                  <p>Your free, open-source studio for beats, melodies and mixes.</p>
                  <p>MIT or Apache-2.0</p>
                  <p className="about-links">
                    {LINKS.map((href) => (
                      <ExternalLink key={href} href={href} />
                    ))}
                  </p>
                  <p className="about-sponsor">
                    <ExternalLink
                      href={SPONSOR}
                      label={
                        <>
                          <Heart size={13} aria-hidden="true" /> Sponsor on GitHub
                        </>
                      }
                    />
                  </p>
                </div>
              ) : tab === "plugins" ? (
                <div className="about-oss">
                  <p className="about-text">
                    Ghostnote can download these free plugins from <strong>Get free plugins</strong>. They are made by
                    other people and keep their own licenses; Ghostnote only downloads and loads them.
                  </p>
                  <ul>
                    {OPEN_SOURCE_PLUGINS.map((p) => (
                      <li key={p.name}>
                        <div className="about-oss-main">
                          <ExternalLink href={p.source} label={p.name} />
                          <span className="about-oss-kind">{p.kind}</span>
                        </div>
                        <span className="about-oss-license">{p.license}</span>
                      </li>
                    ))}
                  </ul>
                </div>
              ) : (
                renderChangelog(changelog)
              )}
            </div>
            <div className="gitreq-foot">
              <span className="gitreq-hint" />
              <button type="button" className="gitreq-btn default" onClick={() => setTab(null)}>
                Close
              </button>
            </div>
          </div>
        </div>
      )}
    </>
  );
};
