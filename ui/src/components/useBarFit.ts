import { useLayoutEffect, type RefObject } from "react";

/** Steps of the title bar, each giving up the least useful thing that is left. See `data-fit` in styles.css. */
const STEPS = 6;

/**
 * Keeps the title bar inside the window, so its last buttons (minimize, maximize, close) are never cut off.
 * It tries one step after the other and stops at the first that fits, whatever the font, zoom or new buttons.
 */
export function useBarFit(ref: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const bar = ref.current;
    if (!bar) return;
    // The columns never get narrower than their content, so what doesn't fit pushes the last one out.
    const fits = () => {
      const last = bar.lastElementChild;
      const end = bar.getBoundingClientRect().right - parseFloat(getComputedStyle(bar).paddingRight);
      return !last || last.getBoundingClientRect().right <= end + 0.5;
    };
    const fit = () => {
      const steps: number[] = [];
      bar.dataset.fit = "";
      while (!fits() && steps.length < STEPS) {
        steps.push(steps.length + 1);
        bar.dataset.fit = steps.join(" ");
      }
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(bar);
    for (const part of Array.from(bar.children)) observer.observe(part);
    return () => observer.disconnect();
  }, [ref]);
}
