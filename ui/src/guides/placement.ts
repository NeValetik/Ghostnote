export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}
export interface Size {
  width: number;
  height: number;
}

const overlap = (a: Box, b: Box) =>
  Math.max(0, Math.min(a.left + a.width, b.left + b.width) - Math.max(a.left, b.left)) *
  Math.max(0, Math.min(a.top + a.height, b.top + b.height) - Math.max(a.top, b.top));

/**
 * Where the card goes: beside the target, where it covers none of it, and always inside the window.
 * A target too big to stand beside gets the corner that hides the least of it.
 */
export function placeCard(target: Box | null, card: Size, view: Size, gap = 14, margin = 12): { left: number; top: number } {
  const maxLeft = Math.max(margin, view.width - card.width - margin);
  const maxTop = Math.max(margin, view.height - card.height - margin);
  const inX = (x: number) => Math.min(maxLeft, Math.max(margin, x));
  const inY = (y: number) => Math.min(maxTop, Math.max(margin, y));
  if (!target) return { left: inX((view.width - card.width) / 2), top: inY((view.height - card.height) / 2) };

  const centerX = inX(target.left + target.width / 2 - card.width / 2);
  const centerY = inY(target.top + target.height / 2 - card.height / 2);
  const spots = [
    { left: centerX, top: inY(target.top + target.height + gap) },
    { left: inX(target.left + target.width + gap), top: centerY },
    { left: inX(target.left - card.width - gap), top: centerY },
    { left: centerX, top: inY(target.top - card.height - gap) },
    { left: maxLeft, top: maxTop },
    { left: margin, top: maxTop },
    { left: maxLeft, top: margin },
    { left: margin, top: margin },
  ];
  let best = spots[0];
  let least = Infinity;
  for (const spot of spots) {
    const hidden = overlap({ ...spot, ...card }, target);
    if (hidden < least) [best, least] = [spot, hidden];
  }
  return best;
}
