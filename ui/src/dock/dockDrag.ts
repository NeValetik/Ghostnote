/**
 * Moving docked windows with the pointer.
 *
 * Dockview moves its tabs with HTML5 drag and drop, which never reaches the page in the desktop app:
 * Tauri takes those events for files dropped from the system (see `dnd.ts`). So its own dragging is
 * switched off and a tab, or the empty part of a title bar, is followed with pointer events instead.
 */
import type { DockviewApi, DockviewGroupPanel, IDockviewPanel } from "dockview-react";

type Side = "left" | "right" | "top" | "bottom";
interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}
/** Where a drop would go, and the box that shows it. */
type Target =
  | { kind: "edge"; side: Side; box: Box }
  | { kind: "split"; group: DockviewGroupPanel; side: Side; box: Box }
  | { kind: "tabs"; group: DockviewGroupPanel; index: number; box: Box; line?: boolean };

const START_DISTANCE = 5;
/** This close to the border of the workspace, a window docks along the whole side. */
const EDGE = 16;
/** How far past that border still counts, so the pointer needn't stop exactly on it. */
const OUTSIDE = 24;
/** The part of the workspace a window docked at its border takes. */
const EDGE_PART = 0.3;
/** Windows that can't be used in a narrow column, and the width a stack with one of them gets. */
const ROOMY = ["rack", "editor", "mixer", "device", "meters"];
const ROOMY_WIDTH = 540;
/** The part of a window, at each side, that splits it instead of stacking. */
const SPLIT = 0.26;

/** Half (or a third) of `r` at one side. */
export function sideBox(r: Box, side: Side, part: number): Box {
  const width = side === "left" || side === "right" ? r.width * part : r.width;
  const height = side === "top" || side === "bottom" ? r.height * part : r.height;
  return {
    left: side === "right" ? r.left + r.width - width : r.left,
    top: side === "bottom" ? r.top + r.height - height : r.top,
    width,
    height,
  };
}

/** The side of `r` the point is near, as a part of its size, or null in the middle. */
export function nearSide(r: Box, x: number, y: number, part: number): Side | null {
  const d: [Side, number][] = [
    ["left", (x - r.left) / r.width],
    ["right", (r.left + r.width - x) / r.width],
    ["top", (y - r.top) / r.height],
    ["bottom", (r.top + r.height - y) / r.height],
  ];
  const [side, distance] = d.reduce((a, b) => (b[1] < a[1] ? b : a));
  return distance < part ? side : null;
}

const titleOf = (g: DockviewGroupPanel) => g.activePanel?.title ?? "window";
const inside = (r: Box, x: number, y: number) => x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height;

/** What will happen on a drop, in words. */
function describeTarget(t: Target | null): string {
  if (!t) return "Stays where it is";
  if (t.kind === "edge") return { left: "Along the left side", right: "Along the right side", top: "Along the top", bottom: "Along the bottom" }[t.side];
  if (t.kind === "tabs") return `Tab in ${titleOf(t.group)}`;
  return `${{ left: "Left of", right: "Right of", top: "Above", bottom: "Below" }[t.side]} ${titleOf(t.group)}`;
}

/** The window under the pointer, other than a floating one that is being moved over it. */
function groupAt(api: DockviewApi, x: number, y: number, skip: DockviewGroupPanel | null): DockviewGroupPanel | undefined {
  const hits = api.groups.filter((g) => g !== skip && inside(g.element.getBoundingClientRect(), x, y));
  return hits.find((g) => g.api.location.type === "floating") ?? hits[0];
}

interface Drag {
  from: DockviewGroupPanel;
  panel: IDockviewPanel | null;
  /** A floating window moved by its title bar: it only docks at the arrows, a tab bar or the border. */
  floating: boolean;
}

function targetAt(api: DockviewApi, root: HTMLElement, x: number, y: number, { from, panel, floating }: Drag, compass: Compass): Target | null {
  const r = root.getBoundingClientRect();
  if (x < r.left - OUTSIDE || x > r.right + OUTSIDE || y < r.top - OUTSIDE || y > r.bottom + OUTSIDE) return null;
  const whole = !panel || from.panels.length === 1;
  const onlyWindow = whole && api.groups.filter((g) => g.api.location.type === "grid").length === 1 && from.api.location.type === "grid";

  const group = groupAt(api, x, y, floating ? from : null);
  const own = group === from;
  // Splitting needs a docked window, and a window can't be put beside itself.
  const splits = !!group && group.api.location.type === "grid" && !(own && whole);
  compass.show(group && !(own && whole) ? group : null, splits, !own);

  const edge: Side | null =
    x - r.left < EDGE ? "left" : r.right - x < EDGE ? "right" : y - r.top < EDGE / 2 ? "top" : r.bottom - y < EDGE ? "bottom" : null;
  if (edge) return onlyWindow ? null : { kind: "edge", side: edge, box: sideBox(r, edge, EDGE_PART) };
  if (!group || (own && whole)) return null;

  const g = group.element.getBoundingClientRect();
  const split = (side: Side): Target => ({ kind: "split", group, side, box: sideBox(g, side, 0.5) });
  const stack = (): Target => ({ kind: "tabs", group, index: group.panels.length, box: g });

  const arrow = compass.at(x, y);
  if (arrow) return arrow === "center" ? stack() : split(arrow);

  const header = group.element.querySelector(".dv-tabs-and-actions-container")?.getBoundingClientRect();
  if (header && y <= header.bottom) {
    const tabs = [...group.element.querySelectorAll(".dv-tab")].map((t) => t.getBoundingClientRect());
    const index = tabs.filter((t) => t.left + t.width / 2 < x).length;
    const at = index < tabs.length ? tabs[index].left - 3 : (tabs[tabs.length - 1]?.right ?? g.left) + 1;
    return { kind: "tabs", group, index, line: true, box: { left: at, top: header.top + 4, width: 3, height: header.height - 8 } };
  }
  if (floating) return null;
  const body: Box = header ? { left: g.left, top: header.bottom, width: g.width, height: g.bottom - header.bottom } : g;
  const side = splits ? nearSide(body, x, y, SPLIT) : null;
  if (side) return split(side);
  return own ? null : stack();
}

type Spot = Side | "center";
interface Compass {
  show: (group: DockviewGroupPanel | null, splits: boolean, stacks: boolean) => void;
  at: (x: number, y: number) => Spot | null;
  mark: (spot: Spot | null) => void;
  /** Its place on the screen while it is shown. */
  box: () => Box | null;
  remove: () => void;
}

const CELL = 34;
const SPOTS: [Spot, number, number][] = [
  ["top", 1, 0],
  ["left", 0, 1],
  ["center", 1, 1],
  ["right", 2, 1],
  ["bottom", 1, 2],
];

/** The five places around a window it can be dropped at, drawn in its middle. */
function createCompass(): Compass {
  const el = document.createElement("div");
  el.className = "dock-compass";
  const cells = SPOTS.map(([spot, col, row]) => {
    const cell = document.createElement("div");
    cell.dataset.spot = spot;
    cell.style.left = `${col * CELL}px`;
    cell.style.top = `${row * CELL}px`;
    el.append(cell);
    return { spot, col, row, cell };
  });
  let origin = { left: 0, top: 0 };
  let shown = false;
  document.body.append(el);
  return {
    show(group, splits, stacks) {
      const r = group?.element.getBoundingClientRect();
      shown = !!r && r.width > CELL * 3.5 && r.height > CELL * 4;
      el.classList.toggle("shown", shown);
      if (!r) return;
      origin = { left: Math.round(r.left + r.width / 2 - CELL * 1.5), top: Math.round(r.top + r.height / 2 - CELL * 1.5) };
      el.style.left = `${origin.left}px`;
      el.style.top = `${origin.top}px`;
      cells.forEach((c) => (c.cell.hidden = c.spot === "center" ? !stacks : !splits));
    },
    at(x, y) {
      if (!shown) return null;
      const col = Math.floor((x - origin.left) / CELL);
      const row = Math.floor((y - origin.top) / CELL);
      return cells.find((c) => c.col === col && c.row === row && !c.cell.hidden)?.spot ?? null;
    },
    mark: (spot) => cells.forEach((c) => c.cell.classList.toggle("on", c.spot === spot)),
    box: () => (shown ? { ...origin, width: CELL * 3, height: CELL * 3 } : null),
    remove: () => el.remove(),
  };
}

function drop(api: DockviewApi, target: Target, from: DockviewGroupPanel, panel: IDockviewPanel | null) {
  // Moving the only tab moves its window.
  const moved = panel && from.panels.length > 1 ? panel : from;
  // Dockview shares the space out evenly after a move. The windows this one doesn't concern get
  // their size back, small ones last, because those are the ones that were given a size on purpose.
  const keep = api.groups
    .filter((g) => g.api.location.type === "grid" && !(g === from && moved === from) && !(target.kind === "split" && g === target.group))
    .map((g) => ({ group: g, width: g.api.width, height: g.api.height }))
    .sort((a, b) => b.width * b.height - a.width * a.height);
  const before = target.kind === "split" ? { width: target.group.api.width, height: target.group.api.height } : { width: 0, height: 0 };
  if (target.kind === "edge") {
    const direction = ({ left: "left", right: "right", top: "above", bottom: "below" } as const)[target.side];
    moved.api.moveTo({ group: api.addGroup({ direction }), position: "center" });
  } else if (target.kind === "split") {
    moved.api.moveTo({ group: target.group, position: target.side });
  } else {
    let index = target.index;
    // Taking a tab out shifts the ones after it.
    if (panel && target.group === from && from.panels.indexOf(panel) < index) index--;
    moved.api.moveTo({ group: target.group, position: "center", index });
  }
  if (target.kind === "split") {
    const wide = target.side === "left" || target.side === "right";
    target.group.api.setSize(wide ? { width: Math.round(before.width / 2) } : { height: Math.round(before.height / 2) });
  }
  for (const { group, width, height } of keep) {
    if (!api.groups.includes(group)) continue;
    // A window that now spans the workspace has no neighbour on that axis to share with.
    if (width < api.width * 0.5) group.api.setSize({ width });
    // A row that was added takes its height from the others.
    if (height < api.height * 0.5 && !(target.kind === "edge" && (target.side === "top" || target.side === "bottom"))) group.api.setSize({ height });
  }
  // A tool that needs room isn't squeezed into a narrow stack.
  const room = panel ? panel.group : target.kind === "tabs" ? target.group : null;
  if (target.kind === "tabs" && room && room.api.location.type === "grid" && room.panels.some((p) => ROOMY.includes(p.id)) && room.api.width < ROOMY_WIDTH) {
    room.api.setSize({ width: ROOMY_WIDTH });
  }
  if (target.kind === "edge") {
    const wide = target.side === "top" || target.side === "bottom";
    const group = panel ? panel.group : (api.activeGroup ?? from);
    group.api.setSize(wide ? { height: Math.round(api.height * EDGE_PART) } : { width: Math.round(api.width * EDGE_PART) });
  }
}

/** Follows drags that start in the title bars inside `root`. Returns a function that stops it. */
export function enableDockDrag(api: DockviewApi, root: HTMLElement): () => void {
  let cancel = () => {};

  const onDown = (e: PointerEvent) => {
    const el = e.target as HTMLElement;
    if (e.button !== 0 || e.shiftKey || el.closest("button, .dv-sash")) return;
    const tab = el.closest<HTMLElement>(".dv-tab");
    const bar = el.closest<HTMLElement>(".dv-void-container");
    // The empty part of a strip of tabs inside a window (the open piano rolls) moves that window too.
    const strip = el.matches("[data-window-handle]");
    if (!tab && !bar && !strip) return;
    const from = api.groups.find((g) => g.element.contains(el));
    if (!from || api.hasMaximizedGroup()) return;
    const id = tab?.querySelector<HTMLElement>("[data-panel]")?.dataset.panel;
    const panel = tab ? (from.panels.find((p) => p.id === id) ?? null) : null;
    // A floating window follows the pointer. Dockview moves it, when its bar is pressed; its only tab
    // stands for the bar.
    const floating = from.api.location.type === "floating" && (!panel || from.panels.length === 1);
    if (floating && !bar) {
      from.element.querySelector(".dv-void-container")?.dispatchEvent(new PointerEvent("pointerdown", { bubbles: false, button: 0, clientX: e.clientX, clientY: e.clientY, pointerId: e.pointerId }));
    }
    const drag: Drag = { from, panel, floating };

    let ghost: HTMLElement | null = null;
    let where: HTMLElement | null = null;
    let zone: HTMLElement | null = null;
    let compass: Compass | null = null;
    let target: Target | null = null;

    const begin = () => {
      ghost = document.createElement("div");
      ghost.className = "dock-ghost";
      const name = document.createElement("strong");
      name.textContent = (panel ?? from.activePanel)?.title ?? "";
      where = document.createElement("span");
      ghost.append(name, where);
      zone = document.createElement("div");
      document.body.append(zone, ghost);
      compass = createCompass();
      document.body.classList.add("dock-dragging");
      if (!floating) (panel && from.panels.length > 1 ? tab! : from.element).classList.add("dock-moving");
      window.getSelection()?.removeAllRanges();
    };
    const onMove = (ev: PointerEvent) => {
      if (!ghost && Math.hypot(ev.clientX - e.clientX, ev.clientY - e.clientY) < START_DISTANCE) return;
      if (!ghost) begin();
      target = targetAt(api, root, ev.clientX, ev.clientY, drag, compass!);
      compass!.mark(target?.kind === "split" ? target.side : target?.kind === "tabs" && !target.line ? "center" : null);
      where!.textContent = floating && !target ? "Drop on an arrow to dock" : describeTarget(target);
      ghost!.classList.toggle("can-drop", !!target);
      // Kept inside the window, on the side of the pointer that has room.
      const w = ghost!.offsetWidth;
      const h = ghost!.offsetHeight;
      let x = ev.clientX + 16 + w > window.innerWidth ? ev.clientX - 12 - w : ev.clientX + 16;
      let y = Math.min(ev.clientY + 16, window.innerHeight - h - 6);
      // The arrows stay in sight: near them the label goes below, or above when there is no room.
      const c = compass!.box();
      if (c && x < c.left + c.width && x + w > c.left && y < c.top + c.height && y + h > c.top) {
        x = Math.max(6, Math.min(window.innerWidth - w - 6, c.left + (c.width - w) / 2));
        y = c.top + c.height + 8 + h < window.innerHeight ? c.top + c.height + 8 : c.top - 8 - h;
      }
      ghost!.style.transform = `translate3d(${x}px, ${y}px, 0)`;
      zone!.className = `dock-zone ${target ? "shown" : ""} ${target?.kind === "tabs" && target.line ? "line" : ""}`;
      if (target) for (const k of ["left", "top", "width", "height"] as const) zone!.style[k] = `${target.box[k]}px`;
    };
    const end = (dropped: boolean) => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      window.removeEventListener("blur", onCancel);
      window.removeEventListener("keydown", onKey, true);
      cancel = () => {};
      ghost?.remove();
      zone?.remove();
      compass?.remove();
      document.body.classList.remove("dock-dragging");
      root.querySelectorAll(".dock-moving").forEach((m) => m.classList.remove("dock-moving"));
      const to = target;
      // After Dockview has let go of a floating window.
      if (dropped && ghost && to) window.setTimeout(() => drop(api, to, from, panel));
    };
    const onUp = () => end(true);
    const onCancel = () => end(false);
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape" || !ghost) return;
      ev.stopPropagation();
      ev.preventDefault();
      end(false);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    window.addEventListener("blur", onCancel);
    window.addEventListener("keydown", onKey, true);
    cancel = onCancel;
  };

  /** Double-click on a title bar fills the workspace with that window, and again puts it back. */
  const onDouble = (e: MouseEvent) => {
    const el = e.target as HTMLElement;
    if (el.closest("button") || !el.closest(".dv-tab, .dv-void-container")) return;
    const group = api.groups.find((g) => g.element.contains(el));
    if (!group || group.api.location.type !== "grid") return;
    if (group.api.isMaximized()) group.api.exitMaximized();
    else group.api.maximize();
  };

  root.addEventListener("pointerdown", onDown);
  root.addEventListener("dblclick", onDouble);
  return () => {
    cancel();
    root.removeEventListener("pointerdown", onDown);
    root.removeEventListener("dblclick", onDouble);
  };
}
