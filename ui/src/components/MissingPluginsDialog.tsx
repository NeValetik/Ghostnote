import React, { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, Check, Copy, Download, Package, X } from "lucide-react";
import { ExternalLink } from "./AboutDialog";
import { vcsApi, type PluginInstallResult, type PluginNeed, type PluginProgress } from "../vcs/vcsApi";

interface Props {
  needs: PluginNeed[];
  /** The "Get free plugins" window: lists every free plugin (installed ones too), not just what a project lacks. */
  catalog?: boolean;
  /** Called after downloads finished, so the app can rescan plugins and hand them to the engine. */
  onInstalled: () => Promise<void>;
  onClose: () => void;
}

const mb = (n: number) => `${(n / 1e6).toFixed(n < 1e7 ? 1 : 0)} MB`;

/**
 * Lists the plugins a project was made with that this computer does not have. Open-source ones
 * can be downloaded (every download is checked against a pinned SHA-256); the rest say what to
 * install yourself. The project keeps working either way: channels stay in place and start
 * playing as soon as their plugin is there.
 */
export const MissingPluginsDialog: React.FC<Props> = ({ needs, catalog = false, onInstalled, onClose }) => {
  const missing = useMemo(() => (catalog ? needs : needs.filter((n) => n.status !== "installed")), [needs, catalog]);
  const downloadable = missing.filter((n) => n.status === "downloadable");
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<Record<string, PluginProgress>>({});
  const [results, setResults] = useState<Record<string, PluginInstallResult>>({});
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  /** What the running download covers, so rows left out of it do not say "Waiting…". */
  const [queued, setQueued] = useState<Set<string>>(new Set());
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useEffect(() => {
    let off: (() => void) | undefined;
    let dead = false;
    void vcsApi.onPluginProgress((p) => setProgress((cur) => ({ ...cur, [p.id]: p }))).then((u) => {
      if (dead) u();
      else off = u;
    });
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !busy && closeRef.current();
    window.addEventListener("keydown", onKey);
    return () => {
      dead = true;
      off?.();
      window.removeEventListener("keydown", onKey);
    };
  }, [busy]);

  const remaining = missing.filter((n) => n.status !== "installed" && !results[n.id]?.ok);
  const pending = downloadable.filter((n) => !results[n.id]?.ok);
  const done = downloadable.length > 0 && pending.length === 0;

  /** Installs the given plugins: one row's button passes its own id, "Download all" passes every pending one. */
  const download = async (ids: string[]) => {
    if (ids.length === 0) return;
    setQueued(new Set(ids));
    setBusy(true);
    setError(null);
    try {
      const out = await (catalog ? vcsApi.installCatalogPlugins(ids) : vcsApi.installPlugins(ids));
      setResults((cur) => ({ ...cur, ...Object.fromEntries(out.map((r) => [r.id, r])) }));
      if (out.some((r) => r.ok)) await onInstalled();
    } catch (e) {
      setError(typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const copy = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(text);
      setTimeout(() => setCopied((c) => (c === text ? null : c)), 1500);
    } catch {
      /* the link is selectable text, too */
    }
  };

  const statusOf = (n: PluginNeed): { text: string; tone: "ok" | "bad" | "dim" } => {
    const r = results[n.id];
    if (n.status === "installed" || r?.ok) return { text: "Installed", tone: "ok" };
    if (r && !r.ok) return { text: "Failed", tone: "bad" };
    const p = progress[n.id];
    if (busy && p) return { text: p.total ? `${Math.round((p.downloaded / p.total) * 100)}%` : mb(p.downloaded), tone: "dim" };
    if (busy && n.status === "downloadable" && queued.has(n.id)) return { text: "Waiting…", tone: "dim" };
    return n.status === "downloadable" ? { text: "Can download", tone: "dim" } : { text: "Install yourself", tone: "dim" };
  };

  return (
    <div className="gitreq-backdrop">
      <div className="gitreq plugreq" role="dialog" aria-modal="true" aria-labelledby="plugreq-title">
        <div className="gitreq-titlebar">
          <span className="gitreq-titlebar-mark" aria-hidden="true" />
          Ghostnote
          <button className="plugreq-x" onClick={onClose} disabled={busy} aria-label="Close" title="Close">
            <X size={13} />
          </button>
        </div>

        <div className="gitreq-main">
          <span className="gitreq-ico" aria-hidden="true">
            {catalog ? <Package size={26} strokeWidth={1.75} /> : <AlertTriangle size={26} strokeWidth={1.75} />}
          </span>
          <div className="gitreq-content">
            <h2 id="plugreq-title" className="gitreq-title">
              {catalog
                ? "Free open-source plugins"
                : remaining.length === 0
                  ? "All plugins are installed"
                  : `This project needs ${remaining.length === 1 ? "a plugin" : `${remaining.length} plugins`} you do not have`}
            </h2>
            <p className="gitreq-text">
              {catalog
                ? "Synths and effects with open licenses, downloaded from each project's own release page."
                : "Channels that use them stay in the project and play as soon as the plugin is there."}
              {downloadable.length > 0 && " Downloads are checked against a pinned checksum before anything is installed."}
            </p>

            <ul className="plugreq-list">
              {missing.map((n) => {
                const st = statusOf(n);
                const r = results[n.id];
                // The row already names the plugin, so drop the "Name: " the backend puts in front.
                const note = r && !r.ok ? r.error?.replace(`${n.name}: `, "") : n.note;
                return (
                  <li key={n.id} className="plugreq-row">
                    <div className="plugreq-main">
                      <span className="plugreq-name">{n.name}</span>
                      <span className="plugreq-meta">
                        {[n.kind?.toUpperCase(), n.version && `v${n.version}`].filter(Boolean).join(" · ") || n.id}
                      </span>
                    </div>
                    {n.status === "downloadable" && !results[n.id]?.ok && !(busy && queued.has(n.id)) ? (
                      <button
                        className="gitreq-btn plugreq-install"
                        onClick={() => void download([n.id])}
                        disabled={busy}
                        title={`Download and install ${n.name}`}
                      >
                        <Download size={12} />
                        {r && !r.ok ? "Retry" : "Install"}
                      </button>
                    ) : (
                      <span className={`plugreq-status ${st.tone}`}>
                        {st.tone === "ok" && <Check size={12} />}
                        {st.text}
                      </span>
                    )}
                    {note && <div className={`plugreq-note ${r && !r.ok ? "bad" : ""}`}>{note}</div>}
                    {n.status !== "manual" && n.link && (
                      <div className="plugreq-source">
                        <ExternalLink href={n.link} label="Source" />
                      </div>
                    )}
                    {n.status === "manual" && n.link && (
                      <div className="plugreq-link">
                        <code>{n.link}</code>
                        <button className="gitreq-copy" onClick={() => copy(n.link!)} title="Copy link" aria-label={`Copy link for ${n.name}`}>
                          {copied === n.link ? <Check size={13} /> : <Copy size={13} />}
                        </button>
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
            {error && <div className="gitreq-error">{error}</div>}
          </div>
        </div>

        <div className="gitreq-foot">
          <span className="gitreq-hint">
            {downloadable.length === 0
              ? catalog && remaining.length === 0
                ? "Everything available is installed."
                : "Nothing here can be downloaded automatically."
              : "Plugins are saved in Ghostnote's plugins folder."}
          </span>
          <button className="gitreq-btn" onClick={onClose} disabled={busy}>
            {done || catalog ? "Close" : "Not Now"}
          </button>
          {pending.length > 0 && (
            <button
              className={`gitreq-btn ${catalog ? "" : "default"}`}
              onClick={() => void download(pending.map((n) => n.id))}
              disabled={busy}
              autoFocus={!catalog}
            >
              <Download size={12} />
              {busy ? "Downloading…" : pending.length === 1 ? "Install" : `Install all ${pending.length}`}
            </button>
          )}
        </div>
      </div>
    </div>
  );
};
