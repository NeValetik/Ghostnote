import { defineDialog } from "../dialogs/dialogStore";
import { TempoDialog, type TempoDialogContext } from "./TempoDialog";

export const tempoDialogs = (ctx: TempoDialogContext) => [
  defineDialog({
    id: "tempo",
    title: "Tempo and time signature",
    keywords: "bpm speed meter 3/4 6/8 waltz темп размер скорость такт вальс",
    fields: [
      { id: "start", label: "Tempo and signature at the start of the song", keywords: "bpm speed meter темп размер в начале песни" },
      { id: "changes", label: "Changes of tempo and signature", keywords: "tempo map ritardando faster slower смена темпа смена размера быстрее медленнее карта темпа" },
    ],
    render: ({ close }) => <TempoDialog ctx={ctx} onClose={close} />,
  }),
];
