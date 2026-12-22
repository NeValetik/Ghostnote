import { formatShortcut } from "../actions/keybindings";

/** What a step waits for, read from the screen. Nothing is ever done for the user. */
export interface StepGoal {
  selector: string;
  /** Wait for one more match than there was when the step opened, not just for any. */
  more?: boolean;
}

export interface GuideStep {
  title: string;
  text: string;
  /** CSS selector of the part to point at. Without one the card stands alone. */
  target?: string;
  /** Command to run when the step opens, to bring its target on screen. */
  command?: string;
  goal?: StepGoal;
}

export interface Guide {
  id: string;
  title: string;
  summary: string;
  level: "basic" | "advanced";
  steps: GuideStep[];
}

const undo = formatShortcut("Mod+Z");
const redo = formatShortcut("Mod+Shift+Z");
const save = formatShortcut("Mod+S");

export const GUIDES: Guide[] = [
  {
    id: "first-beat",
    title: "Your first beat",
    summary: "Put drums on the grid and hear them loop.",
    level: "basic",
    steps: [
      {
        title: "The channel rack",
        text: "Each row is an instrument. The buttons on the right are steps: they play from left to right, again and again.",
        target: ".channel-rack-window",
        command: "view.showRack",
      },
      {
        title: "Place a few steps",
        text: "Click steps in the first row to switch them on. A kick on every fourth step makes a steady beat.",
        target: ".rack-row",
        command: "view.showRack",
        goal: { selector: ".step-btn.active", more: true },
      },
      {
        title: "Listen",
        text: "Press Play, or Space. Keep it running and change steps: you hear the change on the next round.",
        target: ".transport",
        goal: { selector: ".tr-btn.play.active" },
      },
      {
        title: "Set the tempo",
        text: "Drag the number up or down, or scroll over it.",
        target: ".tr-readout.bpm",
      },
      {
        title: "Add an instrument",
        text: "Use this row to add a sound to the rack. You can also drag samples in from the browser.",
        target: ".rack-plus-btn",
        command: "view.showRack",
      },
    ],
  },
  {
    id: "melody",
    title: "A melody in the piano roll",
    summary: "Draw notes, stay in a scale and tidy the timing.",
    level: "basic",
    steps: [
      {
        title: "The piano roll",
        text: "It shows the notes of the channel selected in the rack: higher is a higher note, further right is later.",
        target: ".piano-roll-window .pane-head",
        command: "view.showPianoRoll",
      },
      {
        title: "Pick a tool",
        text: "With Draw, click the grid to add a note, drag a note to move it and drag its end to change its length. The eraser deletes.",
        target: ".piano-roll-window .edit-tools",
        command: "view.showPianoRoll",
      },
      {
        title: "Highlight a scale",
        text: "Choose a scale here and its notes are marked on the grid and the keys, so it is easier to stay in key.",
        target: '.piano-roll-window .tb-select[title^="Highlight"]',
        command: "view.showPianoRoll",
      },
      {
        title: "Tidy the timing",
        text: "Quantize moves notes to the nearest line of the grid: the selected ones, or all of them when none are selected.",
        target: '.piano-roll-window [title^="Quantize"]',
        command: "view.showPianoRoll",
      },
      {
        title: "Play it yourself",
        text: "The letter rows of the computer keyboard play the selected channel: Z to M and Q to I. The [ and ] keys change the octave. This button turns it on and off.",
        target: '.icon-btn[title="Computer keyboard as piano"]',
      },
    ],
  },
  {
    id: "arrange",
    title: "From a loop to a song",
    summary: "Place patterns on the playlist and play the whole song.",
    level: "basic",
    steps: [
      {
        title: "Patterns",
        text: "What you made in the rack is a pattern. The list on the left of the playlist holds all of them; click one to edit it.",
        target: ".playlist-window .picker-item",
        command: "view.showPlaylist",
      },
      {
        title: "Place it in the song",
        text: "Drag a pattern onto a track, or click an empty spot on a track with the Draw tool.",
        target: ".playlist-window .edit-tools",
        command: "view.showPlaylist",
        goal: { selector: ".playlist-window .pl-clip", more: true },
      },
      {
        title: "Make a variation",
        text: "Clone the pattern here and change a few steps in the copy. Two or three versions already make a verse and a chorus.",
        target: '.channel-rack-window .icon-btn[title="Clone pattern"]',
        command: "view.showRack",
      },
      {
        title: "Play the song",
        text: "PAT loops the current pattern, SONG plays the playlist. The L key switches between them.",
        target: ".mode-switch",
      },
    ],
  },
  {
    id: "mix-export",
    title: "Mix and export",
    summary: "Balance the sounds and save the song as a file.",
    level: "basic",
    steps: [
      {
        title: "The mixer",
        text: "Each channel goes through a mixer track. Drag the faders until nothing drowns out the rest. M mutes a track, S plays it alone.",
        target: ".mixer-window .pane-head",
        command: "view.showMixer",
      },
      {
        title: "Add an effect",
        text: "Click an empty slot to add an effect to the selected mixer track. Effects run from slot 1 down to 8.",
        target: ".mixer-fx-rack .fx-slot-row",
        command: "view.showMixer",
        goal: { selector: ".fx-slot-row.has-fx", more: true },
      },
      {
        title: "Save your work",
        text: `Press ${save}, or use File > Save. The song is one .gnote file, in a folder you choose.`,
        target: ".tb-menu-item:first-child",
      },
      {
        title: "Export",
        text: "File > Export song makes a WAV or MP3, or stems with one WAV per mixer track. It exports the playlist, so place your patterns there first. It runs in the background, so you can keep working.",
        target: ".tb-menu-item:first-child",
      },
    ],
  },
  {
    id: "automation",
    title: "Move a knob over time",
    summary: "Automation clips for fades, sweeps and drops.",
    level: "advanced",
    steps: [
      {
        title: "Create an automation clip",
        text: "Right-click a fader, a pan or a knob and choose Create automation clip. This button on the playlist does the same from a list.",
        target: '.playlist-window .icon-btn[title^="Add an automation clip"]',
        command: "view.showPlaylist",
        goal: { selector: ".auto-clip", more: true },
      },
      {
        title: "Shape the curve",
        text: "Click the clip to edit its curve below the playlist. Add points and drag them; from each point the value can go in a line, a smooth curve or a jump.",
        target: ".auto-clip",
        command: "view.showPlaylist",
      },
      {
        title: "Hear it",
        text: "Automation plays with the song, not with a single pattern, so switch to SONG first.",
        target: ".mode-switch",
      },
    ],
  },
  {
    id: "recording",
    title: "Record a voice or an instrument",
    summary: "Microphone, count-in, takes and voice effects.",
    level: "advanced",
    steps: [
      {
        title: "Set up the microphone",
        text: "The small arrow opens the recording settings: microphone, level, count-in, hearing yourself and voice effects. Use headphones when you turn on hearing yourself.",
        target: ".rec-more",
      },
      {
        title: "Record",
        text: "Press Record, or Shift+R. Ghostnote counts in and records onto the playlist in time with the song. Space ends the take. Recording needs the desktop app.",
        target: ".tr-btn.rec",
      },
      {
        title: "Choose the track",
        text: "Press the ● next to a track's name to record there. Takes on one track share the same mixer track and effects.",
        target: ".playlist-window",
        command: "view.showPlaylist",
      },
      {
        title: "Keep the best take",
        text: "After a take, a small bar offers to listen, record again or discard it. To sing the same bars many times and pick one, set Repeat bars in the recording settings.",
        target: ".rec-controls",
      },
    ],
  },
  {
    id: "undo-versions",
    title: "Undo and versions",
    summary: "Step back from a mistake, or try an idea in a branch.",
    level: "advanced",
    steps: [
      {
        title: "Undo anything",
        text: `${undo} takes back the last change anywhere in the project, ${redo} brings it back.`,
        target: ".tb-menu-item:nth-child(2)",
      },
      {
        title: "The list of changes",
        text: "Edit history lists what you changed since the project was opened. Click a line to go to that moment.",
        target: ".edit-history",
        command: "view.showEdits",
      },
      {
        title: "Save a version",
        text: "File > Save version keeps the song under a name you give. Unlike undo, versions stay in the .gnote file after you close it.",
        target: ".tb-menu-item:first-child",
      },
      {
        title: "Open or restore a version",
        text: "Click a version to open it and look around, or to restore it. Restoring deletes nothing from the history.",
        target: ".sc",
        command: "view.showHistory",
      },
      {
        title: "Try an idea in a branch",
        text: "A branch is a separate line of versions. Make one, change what you like, and switch back here when you want the original.",
        target: ".sc-branch",
        command: "view.showHistory",
      },
    ],
  },
  {
    id: "effects",
    title: "Effects in depth",
    summary: "Chains, amounts and the equalizer.",
    level: "advanced",
    steps: [
      {
        title: "Pick a mixer track",
        text: "Click a strip to see its effects on the right. M is the master: what you put there works on the whole song.",
        target: ".mixer-window .mixer-strip",
        command: "view.showMixer",
      },
      {
        title: "Build a chain",
        text: "Click an empty slot and choose an effect. The equalizer shows a live spectrum; whole voice chains are in the same list.",
        target: ".fx-slots-list",
        command: "view.showMixer",
      },
      {
        title: "Order and amount",
        text: "Drag an effect to another slot to change the order. The small knob sets how much of the effect is heard, and the light turns it off so you can compare.",
        target: ".fx-slots-list",
        command: "view.showMixer",
      },
      {
        title: "Check the loudness",
        text: "Meters shows the loudness in LUFS, the peaks and the spectrum of the whole song. The numbers move while it plays.",
        target: ".meters",
        command: "view.showMeters",
      },
    ],
  },
];

export const guideById = (id: string): Guide | undefined => GUIDES.find((g) => g.id === id);
