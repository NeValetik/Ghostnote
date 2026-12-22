import React from "react";
import { Check, ChevronRight } from "lucide-react";
import { DialogShell } from "../dialogs/DialogShell";
import { defineDialog, openDialog, type DialogDef } from "../dialogs/dialogStore";
import { GUIDES, type Guide } from "./guides";
import { startGuide, useGuides } from "./guideStore";
import "./guides.css";

const LEVELS = [
  { level: "basic", title: "Basics" },
  { level: "advanced", title: "Going further" },
] as const;

const GuideRow: React.FC<{ guide: Guide; close: () => void }> = ({ guide, close }) => {
  const progress = useGuides().progress[guide.id];
  const status = progress?.done ? (
    <>
      <Check size={12} /> Done
    </>
  ) : progress ? (
    `Step ${progress.step + 1} of ${guide.steps.length}`
  ) : (
    `${guide.steps.length} steps`
  );
  return (
    <button
      className="guide-row"
      data-field={guide.id}
      onClick={() => {
        close();
        startGuide(guide.id);
      }}
    >
      <span className="guide-row-text">
        <strong>{guide.title}</strong>
        <span>{guide.summary}</span>
      </span>
      <span className="guide-row-status">{status}</span>
      <ChevronRight size={14} aria-hidden="true" />
    </button>
  );
};

const GuidesDialog: React.FC<{ close: () => void }> = ({ close }) => (
  <DialogShell title="Guides" onClose={close} width={520} hint="A guide goes on from the step where you left it.">
    {LEVELS.map(({ level, title }) => (
      <section key={level} className="guide-group">
        <h3>{title}</h3>
        {GUIDES.filter((g) => g.level === level).map((g) => (
          <GuideRow key={g.id} guide={g} close={close} />
        ))}
      </section>
    ))}
  </DialogShell>
);

const WelcomeDialog: React.FC<{ close: () => void }> = ({ close }) => {
  const { progress } = useGuides();
  const basics = GUIDES.filter((g) => g.level === "basic");
  const next = basics.find((g) => !progress[g.id]?.done) ?? basics[0];
  const begun = basics.some((g) => progress[g.id]);
  return (
    <DialogShell
      title="Welcome to Ghostnote"
      onClose={close}
      width={460}
      hint="You can come back to the guides from Settings."
      footer={
        <button className="gitreq-btn" onClick={close}>
          Close
        </button>
      }
    >
      <p className="guide-lead">Short guides point at the real controls, and you can use them as you go.</p>
      <div className="guide-choices">
        <button
          className="guide-choice primary"
          data-field="basics"
          onClick={() => {
            close();
            startGuide(next.id);
          }}
        >
          <strong>{begun ? "Continue with the basics" : "Start with the basics"}</strong>
          <span>
            {next.title}. {next.summary}
          </span>
        </button>
        <button
          className="guide-choice"
          data-field="advanced"
          onClick={() => {
            close();
            void openDialog("guides", { field: GUIDES.find((g) => g.level === "advanced")?.id });
          }}
        >
          <strong>I know my way around a DAW</strong>
          <span>See the guides for automation, recording, versions and effects.</span>
        </button>
      </div>
    </DialogShell>
  );
};

const FIELD_WORDS: Record<string, string> = {
  "first-beat": "drums steps start бит барабаны первый",
  melody: "notes piano roll мелодия ноты",
  arrange: "playlist song аранжировка песня плейлист",
  "mix-export": "mixer export wav mp3 микшер сведение экспорт",
  automation: "curve knob автоматизация кривая",
  recording: "microphone voice take запись микрофон голос",
  "undo-versions": "history branch отмена версии история ветка",
  effects: "equalizer chain эффекты эквалайзер цепочка",
};

export const guideDialogs: DialogDef[] = [
  defineDialog({
    id: "guides",
    title: "Guides",
    keywords: "tutorial onboarding help learn гайды обучение помощь уроки",
    fields: GUIDES.map((g) => ({ id: g.id, label: g.title, keywords: FIELD_WORDS[g.id] })),
    render: ({ close }) => <GuidesDialog close={close} />,
  }),
  defineDialog({
    id: "welcome",
    title: "Welcome",
    keywords: "onboarding start приветствие начало",
    fields: [
      { id: "basics", label: "Start with the basics", keywords: "основы начать" },
    ],
    render: ({ close }) => <WelcomeDialog close={close} />,
  }),
];
