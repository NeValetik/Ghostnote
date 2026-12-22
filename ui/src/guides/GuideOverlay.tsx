import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Check, X } from "lucide-react";
import { runCommand } from "../actions/commandStore";
import { guideById, type Guide } from "./guides";
import { leaveGuide, nextStep, previousStep, useGuides } from "./guideStore";
import { placeCard, type Box } from "./placement";
import "./guides.css";

const PAD = 5;

/** The first match that is on screen; closed windows can leave hidden ones behind. */
function findTarget(selector: string | undefined): Box | null {
  if (!selector) return null;
  for (const el of document.querySelectorAll(selector)) {
    const r = el.getBoundingClientRect();
    const left = Math.max(0, r.left - PAD);
    const top = Math.max(0, r.top - PAD);
    const width = Math.min(window.innerWidth, r.right + PAD) - left;
    const height = Math.min(window.innerHeight, r.bottom + PAD) - top;
    if (r.width > 0 && r.height > 0 && width > 0 && height > 0) return { left, top, width, height };
  }
  return null;
}

const sameBox = (a: Box | null, b: Box | null) =>
  a === b || (!!a && !!b && a.left === b.left && a.top === b.top && a.width === b.width && a.height === b.height);

const StepView: React.FC<{ guide: Guide; index: number }> = ({ guide, index }) => {
  const step = guide.steps[index];
  const last = index === guide.steps.length - 1;
  const cardRef = useRef<HTMLDivElement>(null);
  const nextRef = useRef<HTMLButtonElement>(null);
  const [box, setBox] = useState<Box | null>(null);
  const [looking, setLooking] = useState(true);
  const [reached, setReached] = useState(false);
  const [pos, setPos] = useState({ left: 0, top: 0 });

  useEffect(() => {
    if (step.command) runCommand(step.command);
    nextRef.current?.focus({ preventScroll: true });
    const { goal } = step;
    const matches = () => (goal ? document.querySelectorAll(goal.selector).length : 0);
    let before = goal?.more ? matches() : 0;
    const look = () => {
      const found = findTarget(step.target);
      setBox((cur) => (sameBox(cur, found) ? cur : found));
      if (!goal) return;
      const now = matches();
      if (now > before) setReached(true);
      // Something was removed: the next one added counts again.
      else before = Math.min(before, now);
    };
    look();
    // Windows can be moved, resized and closed while the guide is up.
    const timer = window.setInterval(look, 150);
    // A window the command opened needs a moment to appear.
    const settle = window.setTimeout(() => setLooking(false), 700);
    window.addEventListener("resize", look);
    return () => {
      window.clearInterval(timer);
      window.clearTimeout(settle);
      window.removeEventListener("resize", look);
    };
  }, [step]);

  const missing = !!step.target && !box && !looking;
  useLayoutEffect(() => {
    const card = cardRef.current;
    if (!card) return;
    const next = placeCard(
      box,
      { width: card.offsetWidth, height: card.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight },
    );
    setPos((cur) => (cur.left === next.left && cur.top === next.top ? cur : next));
  }, [box, missing, reached]);

  return (
    <div className="guide-layer">
      {box && <div className="guide-spot" style={box} />}
      <div
        ref={cardRef}
        className="guide-card"
        style={pos}
        role="dialog"
        aria-label={`${guide.title}: ${step.title}`}
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.stopPropagation();
          leaveGuide();
        }}
      >
        <div className="guide-card-head">
          <span>
            {guide.title} · {index + 1} of {guide.steps.length}
          </span>
          <button className="icon-btn" onClick={leaveGuide} title="Close the guide (Esc)" aria-label="Close the guide">
            <X size={13} />
          </button>
        </div>
        <h3>{step.title}</h3>
        <p>{step.text}</p>
        {missing && <p className="guide-note">This part isn't on screen right now. Open it from the View menu, or go on.</p>}
        {reached && (
          <p className="guide-note guide-reached" role="status">
            <Check size={13} /> Done
          </p>
        )}
        <div className="guide-card-foot">
          <button className="guide-skip" onClick={leaveGuide}>
            Skip guide
          </button>
          <button className="gitreq-btn" onClick={previousStep} disabled={index === 0}>
            Back
          </button>
          <button ref={nextRef} className="gitreq-btn default" onClick={nextStep}>
            {last ? "Finish" : "Next"}
          </button>
        </div>
      </div>
    </div>
  );
};

/**
 * The running guide. It dims the rest of the window but never blocks it: the highlighted part, and
 * any menu it opens, can be used while the card is up.
 */
export const GuideOverlay: React.FC = () => {
  const { active } = useGuides();
  const guide = active && guideById(active.id);
  return guide ? <StepView key={`${guide.id}:${active.step}`} guide={guide} index={active.step} /> : null;
};
