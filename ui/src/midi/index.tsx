import { defineDialog } from "../dialogs/dialogStore";
import { MidiControlsDialog, type MidiDialogContext } from "./MidiControlsDialog";

export { useMidiControls } from "./useMidiControls";

export const midiDialogs = (ctx: MidiDialogContext) => [
  defineDialog({
    id: "midi-controls",
    title: "MIDI controls",
    keywords: "learn map mapping controller knob fader cc assign миди контроллер привязка привязать ручку назначить обучение фейдер",
    fields: [{ id: "learn", label: "Learn a MIDI control", keywords: "assign map cc knob привязать назначить ручку фейдер обучить миди" }],
    render: ({ close }) => <MidiControlsDialog ctx={ctx} onClose={close} />,
  }),
];
