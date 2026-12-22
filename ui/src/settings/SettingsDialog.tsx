import React, { useEffect, useMemo, useRef, useState } from "react";
import { Braces, Filter, Keyboard, RotateCcw, Search } from "lucide-react";
import { DialogShell } from "../dialogs/DialogShell";
import { defineDialog, openDialog } from "../dialogs/dialogStore";
import { searchItems } from "../actions/search";
import { SETTINGS, SETTING_LINKS, applySettingsText, resetSetting, resetSettings, setSetting, settingsText, useChangedSettings, useSetting, type SettingDef, type SettingId } from "./settings";
import { accentSwatch } from "./accent";
import "./settings.css";

const ids = Object.keys(SETTINGS) as SettingId[];
const sections: string[] = [...new Set([...ids.map((id) => SETTINGS[id].section), ...SETTING_LINKS.map((l) => l.section)])];
const linkItems = SETTING_LINKS.map((l) => ({ link: l, title: l.label, group: l.section, keywords: `${l.description} ${l.keywords}` }));
const items = ids.map((id) => ({ id, title: SETTINGS[id].label, group: SETTINGS[id].section, keywords: `${id} ${SETTINGS[id].description} ${SETTINGS[id].keywords ?? ""}` }));

const Control: React.FC<{ id: SettingId; labelId: string }> = ({ id, labelId }) => {
  const def: SettingDef = SETTINGS[id];
  const value = useSetting(id) as boolean | number | string;
  const change = (v: boolean | number | string) => setSetting(id, v as never);
  if (def.type === "toggle") {
    return (
      <button role="switch" aria-checked={value as boolean} aria-labelledby={labelId} className={`switch ${value ? "on" : ""}`} onClick={() => change(!value)}>
        <span />
      </button>
    );
  }
  if (def.type === "choice" && def.swatches) {
    return (
      <div className="set-swatches" role="group" aria-labelledby={labelId}>
        {def.options.map((o) => (
          <button key={o.value} aria-pressed={value === o.value} aria-label={o.label} title={o.label} style={{ background: accentSwatch(o.value) }} onClick={() => change(o.value)} />
        ))}
      </div>
    );
  }
  if (def.type === "choice") {
    return (
      <div className="seg" role="group" aria-labelledby={labelId}>
        {def.options.map((o) => (
          <button key={o.value} className={value === o.value ? "active" : ""} aria-pressed={value === o.value} onClick={() => change(o.value)}>
            {o.label}
          </button>
        ))}
      </div>
    );
  }
  return (
    <span className="set-number">
      <input
        type="number"
        aria-labelledby={labelId}
        key={String(value)}
        defaultValue={value as number}
        min={def.min}
        max={def.max}
        step={def.step}
        onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
        onBlur={(e) => {
          const n = e.target.valueAsNumber;
          const clean = Number.isFinite(n) ? Math.max(def.min, Math.min(def.max, Math.round(n))) : (value as number);
          e.target.value = String(clean);
          change(clean);
        }}
      />
      {def.unit}
    </span>
  );
};

const Row: React.FC<{ id: SettingId; changed: boolean; showSection: boolean }> = ({ id, changed, showSection }) => (
  <div className={`set-row ${changed ? "changed" : ""}`} data-field={id}>
    <div>
      <div className="set-label" id={`set-${id}`}>
        {showSection && <span className="set-in">{SETTINGS[id].section}: </span>}
        {SETTINGS[id].label}
        {changed && (
          <button className="icon-btn set-reset" title="Back to default" aria-label={`Reset ${SETTINGS[id].label}`} onClick={() => resetSetting(id)}>
            <RotateCcw size={12} />
          </button>
        )}
      </div>
      <div className="set-text">{SETTINGS[id].description}</div>
    </div>
    <Control id={id} labelId={`set-${id}`} />
  </div>
);

const LinkRow: React.FC<{ link: (typeof SETTING_LINKS)[number]; showSection: boolean; onOpen: () => void }> = ({ link, showSection, onOpen }) => (
  <div className="set-row" data-field={link.id}>
    <div>
      <div className="set-label">
        {showSection && <span className="set-in">{link.section}: </span>}
        {link.label}
      </div>
      <div className="set-text">{link.description}</div>
    </div>
    <button className="gitreq-btn" onClick={onOpen}>
      {link.button}
    </button>
  </div>
);

/** The settings as text, to copy to another computer or paste from one. */
const JsonView: React.FC<{ onDone: () => void }> = ({ onDone }) => {
  const [text, setText] = useState(settingsText);
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <div className="set-json">
      <p className="set-text">Only settings that differ from the defaults are listed.</p>
      <textarea
        autoFocus
        value={text}
        spellCheck={false}
        aria-label="Settings as JSON"
        aria-invalid={problem !== null}
        onChange={(e) => {
          setText(e.target.value);
          setProblem(null);
        }}
      />
      <div className="set-json-foot">
        <span role="alert">{problem}</span>
        <button className="gitreq-btn" onClick={onDone}>
          Cancel
        </button>
        <button
          className="gitreq-btn default"
          onClick={() => {
            const error = applySettingsText(text);
            if (error) setProblem(error);
            else onDone();
          }}
        >
          Apply
        </button>
      </div>
    </div>
  );
};

const SettingsDialog: React.FC<{ onClose: () => void }> = ({ onClose }) => {
  const changed = useChangedSettings();
  const [query, setQuery] = useState("");
  const [onlyChanged, setOnlyChanged] = useState(false);
  const [json, setJson] = useState(false);
  const [current, setCurrent] = useState(sections[0]);
  const listRef = useRef<HTMLDivElement>(null);

  const searching = query.trim() !== "";
  const shown = useMemo(
    () => (searching ? searchItems(items, query) : items).map((i) => i.id).filter((id) => !onlyChanged || changed.includes(id)),
    [query, onlyChanged, changed],
  );
  const links = useMemo(() => (onlyChanged ? [] : (searching ? searchItems(linkItems, query) : linkItems).map((i) => i.link)), [query, onlyChanged, searching]);
  const found = shown.length + links.length;
  const count = (section: string) => shown.filter((id) => SETTINGS[id].section === section).length + links.filter((l) => l.section === section).length;
  /** Settings make way: a guide points at the controls behind them. */
  const follow = (dialog: string) => {
    onClose();
    void openDialog(dialog);
  };

  // The tree follows the list.
  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const onScroll = () => {
      const heads = [...list.querySelectorAll<HTMLElement>("[data-section]")];
      const at = list.scrollTop + list.clientHeight >= list.scrollHeight - 2 ? heads[heads.length - 1] : heads.filter((h) => h.offsetTop <= list.scrollTop + 24).pop();
      if (at && list.scrollTop > 0) setCurrent(at.dataset.section!);
      else if (heads[0]) setCurrent(heads[0].dataset.section!);
    };
    list.addEventListener("scroll", onScroll, { passive: true });
    return () => list.removeEventListener("scroll", onScroll);
  }, [json, searching]);

  const goTo = (section: string) => {
    const list = listRef.current;
    const head = list?.querySelector<HTMLElement>(`[data-section="${section}"]`);
    if (list && head) list.scrollTop = head.offsetTop;
    setCurrent(section);
  };

  return (
    <DialogShell
      title="Settings"
      width={860}
      className="settings"
      onClose={onClose}
      hint={changed.length > 0 ? `${changed.length} changed. Changes apply straight away.` : "Changes apply straight away."}
      footer={
        <button className="gitreq-btn" disabled={changed.length === 0} onClick={resetSettings}>
          Reset all
        </button>
      }
    >
      <div className="set-top">
        <label className="set-search">
          <Search size={14} aria-hidden="true" />
          <input autoFocus value={query} placeholder="Search settings" spellCheck={false} disabled={json} onChange={(e) => setQuery(e.target.value)} />
          {searching && <span className="set-found">{found} found</span>}
        </label>
        <button className={`icon-btn ${onlyChanged ? "on" : ""}`} aria-pressed={onlyChanged} disabled={json} title="Show only changed settings" aria-label="Show only changed settings" onClick={() => setOnlyChanged((v) => !v)}>
          <Filter size={14} />
        </button>
        <button className="icon-btn" title="Keyboard shortcuts" aria-label="Keyboard shortcuts" onClick={() => void openDialog("shortcuts")}>
          <Keyboard size={14} />
        </button>
        <button className={`icon-btn ${json ? "on" : ""}`} aria-pressed={json} title="Edit as JSON" aria-label="Edit as JSON" onClick={() => setJson((v) => !v)}>
          <Braces size={14} />
        </button>
      </div>
      {json ? (
        <JsonView onDone={() => setJson(false)} />
      ) : (
        <div className="set-main">
          <nav className="set-tree" aria-label="Sections">
            {sections.map((s) => (
              <button key={s} className={s === current && !searching ? "active" : ""} disabled={count(s) === 0} onClick={() => goTo(s)}>
                <span>{s}</span>
                {searching && count(s) > 0 && <span>{count(s)}</span>}
              </button>
            ))}
          </nav>
          <div className="set-list" ref={listRef}>
            {searching && links.map((l) => <LinkRow key={l.id} link={l} showSection onOpen={() => follow(l.dialog)} />)}
            {searching
              ? shown.map((id) => <Row key={id} id={id} changed={changed.includes(id)} showSection />)
              : sections
                  .filter((s) => count(s) > 0)
                  .map((s) => (
                    <section key={s} className="set-section" data-section={s}>
                      <h3>{s}</h3>
                      {shown
                        .filter((id) => SETTINGS[id].section === s)
                        .map((id) => (
                          <Row key={id} id={id} changed={changed.includes(id)} showSection={false} />
                        ))}
                      {links
                        .filter((l) => l.section === s)
                        .map((l) => (
                          <LinkRow key={l.id} link={l} showSection={false} onOpen={() => follow(l.dialog)} />
                        ))}
                    </section>
                  ))}
            {found === 0 && <div className="cmd-empty">{searching ? `Nothing matches “${query}”` : "Everything is at its default"}</div>}
          </div>
        </div>
      )}
    </DialogShell>
  );
};

export const settingsDialogs = [
  defineDialog({
    id: "settings",
    title: "Settings",
    keywords: "preferences options настройки параметры",
    fields: ids.map((id) => ({ id, label: SETTINGS[id].label, keywords: `${SETTINGS[id].section} ${SETTINGS[id].keywords ?? ""}` })),
    render: ({ close }) => <SettingsDialog onClose={close} />,
  }),
];
