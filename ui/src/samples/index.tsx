import { defineDialog } from "../dialogs/dialogStore";
import { SAMPLER_ID, type Project } from "../types";
import { SampleEditor } from "./SampleEditor";

/** What the app gives the sample editor. */
export interface SampleDialogContext {
  project: Project;
  selectedChannelId: number;
  /** The same handler the channel's knobs use. */
  onChannelParam: (channelId: number, paramId: number, value: number) => void;
  /** Shows a project the backend changed. */
  onProject: (project: Project) => void;
  onSelectChannel: (channelId: number) => void;
  /** Plays the channel's sound once. */
  onAudition: (channelId: number) => void;
  setHint: (text: string) => void;
}

/** The sample editor, for the selected sampler channel or the one in `args.channelId`. */
export const sampleDialogs = (ctx: SampleDialogContext) => [
  defineDialog<{ channelId: number }>({
    id: "sample",
    title: "Sample editor",
    keywords: "sampler audio waveform wav семпл сэмпл редактор звук",
    fields: [
      { id: "start", label: "Sample start", keywords: "trim crop начало обрезать" },
      { id: "end", label: "Sample end", keywords: "trim crop конец обрезать" },
      { id: "fadeIn", label: "Sample fade in", keywords: "нарастание" },
      { id: "fadeOut", label: "Sample fade out", keywords: "затухание" },
      { id: "reverse", label: "Reverse sample", keywords: "backwards реверс наоборот задом" },
      { id: "loop", label: "Loop sample", keywords: "repeat sustain петля зациклить повтор" },
      { id: "cutoff", label: "Sample filter cutoff", keywords: "low-pass lowpass фильтр срез" },
      { id: "resonance", label: "Sample filter resonance", keywords: "q peak резонанс фильтр" },
      { id: "stretch", label: "Time-stretch sample", keywords: "warp follow tempo растяжение растянуть темп" },
      { id: "tempo", label: "Sample's original tempo", keywords: "bpm source темп оригинала" },
      { id: "length", label: "Sample length", keywords: "ratio percent speed длина скорость" },
      { id: "slice", label: "Slice sample to pattern", keywords: "chop cut hits transients нарезать слайсы паттерн" },
    ],
    prepare: (args) => {
      const id = args?.channelId ?? ctx.selectedChannelId;
      const channel = ctx.project.channels.find((c) => c.id === id);
      if (channel?.plugin_id === SAMPLER_ID && channel.sample_path) return { channelId: id };
      ctx.setHint("Select a channel that plays a sample first");
      return null;
    },
    render: ({ args, close }) => <SampleEditor ctx={ctx} channelId={args.channelId} onClose={close} />,
  }),
];
