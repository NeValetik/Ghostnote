import React from "react";
import { initials, type Profile } from "./provider";
import "./account.css";

export const Avatar: React.FC<{ profile: Profile; size: number }> = ({ profile, size }) => (
  <span
    className="acc-avatar"
    style={{ width: size, height: size, background: profile.color, fontSize: Math.round(size * 0.42) }}
    aria-hidden="true"
  >
    {initials(profile.name)}
  </span>
);
