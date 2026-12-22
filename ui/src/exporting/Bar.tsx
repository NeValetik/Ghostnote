import React from "react";

export const percent = (p: number) => `${Math.round(p * 100)}%`;

export const Bar: React.FC<{ progress: number }> = ({ progress }) => (
  <span className="export-progress" role="progressbar" aria-label="Export" aria-valuenow={Math.round(progress * 100)} aria-valuemin={0} aria-valuemax={100}>
    <span className="export-progress-fill" style={{ width: `${Math.max(2, progress * 100)}%` }} />
  </span>
);
