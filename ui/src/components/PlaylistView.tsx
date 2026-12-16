import React, { useEffect, useRef, useState } from "react";
import type { Project, Telemetry } from "../types";
import { PatternShadow } from "./PatternShadow";

interface PlaylistClip {
  id: number;
  track: number;
  bar: number;
  patternIndex: number;
  lengthBars: number;
}

interface PlaylistViewProps {
  project: Project;
  telemetryRef: React.MutableRefObject<Telemetry>;
  onSelectPattern: (idx: number) => void;
  onSwitchToPianoRoll: () => void;
  onSetHint: (text: string) => void;
}

const TOTAL_TRACKS = 8;
const TOTAL_BARS = 16;

export const PlaylistView: React.FC<PlaylistViewProps> = ({
  project,
  telemetryRef,
  onSelectPattern,
  onSwitchToPianoRoll,
  onSetHint,
}) => {
  const [clips, setClips] = useState<PlaylistClip[]>([
    { id: 1, track: 0, bar: 0, patternIndex: 0, lengthBars: 2 },
    { id: 2, track: 0, bar: 2, patternIndex: 0, lengthBars: 2 },
    { id: 3, track: 1, bar: 4, patternIndex: 1, lengthBars: 2 },
  ]);
  const [mutedTracks, setMutedTracks] = useState<Set<number>>(new Set());
  const playheadRef = useRef<HTMLDivElement>(null);
  const nextIdRef = useRef(10);

  useEffect(() => {
    let raf = 0;
    const tick = () => {
      const t = telemetryRef.current;
      const ph = playheadRef.current;
      if (ph) {
        const barPos = (t.playhead_step / 16) % TOTAL_BARS;
        ph.style.left = `${(barPos / TOTAL_BARS) * 100}%`;
        ph.classList.toggle("playing", t.is_playing);
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [telemetryRef]);

  const toggleTrackMute = (idx: number) => {
    setMutedTracks((prev) => {
      const next = new Set(prev);
      if (next.has(idx)) next.delete(idx);
      else next.add(idx);
      return next;
    });
  };

  const handleCellClick = (track: number, bar: number) => {
    const existing = clips.find(
      (c) => c.track === track && bar >= c.bar && bar < c.bar + c.lengthBars
    );
    if (existing) {
      setClips((prev) => prev.filter((c) => c.id !== existing.id));
    } else {
      setClips((prev) => [
        ...prev,
        {
          id: nextIdRef.current++,
          track,
          bar,
          patternIndex: project.active_pattern,
          lengthBars: 2,
        },
      ]);
      onSetHint(`Placed ${project.patterns[project.active_pattern]?.name} on track ${track + 1}, bar ${bar + 1}`);
    }
  };

  return (
    <section className="pane playlist-window">
      <div className="pane-head">
        <div className="pane-title-group">
          <span className="pane-title">Arrangement</span>
        </div>

        <div className="pane-controls">
          <div className="seg">
            <button className="active">Playlist</button>
            <button onClick={onSwitchToPianoRoll} title="Piano roll (F7)">
              Piano roll
            </button>
          </div>
        </div>
      </div>

      <div className="playlist-body">
        {/* Pattern picker */}
        <div className="playlist-picker">
          <div className="picker-list">
            {project.patterns.map((pat, idx) => (
              <button
                key={pat.name + idx}
                className={`picker-item ${idx === project.active_pattern ? "active" : ""}`}
                onClick={() => onSelectPattern(idx)}
              >
                <span className="picker-bar" />
                <span className="picker-main">
                  <span className="picker-name">{pat.name}</span>
                  <PatternShadow
                    pattern={pat}
                    channels={project.channels}
                    className="picker-shadow"
                  />
                </span>
              </button>
            ))}
          </div>
        </div>

        {/* Track Headers + Timeline Grid */}
        <div className="playlist-grid-shell">
          <div className="playlist-ruler">
            <div className="playlist-track-head-spacer" />
            <div className="playlist-bars-ruler">
              {Array.from({ length: TOTAL_BARS }, (_, bar) => (
                <div key={bar} className="ruler-bar-num">
                  {bar + 1}
                </div>
              ))}
            </div>
          </div>

          <div className="playlist-rows-scroll">
            <div className="playlist-rows">
              {Array.from({ length: TOTAL_TRACKS }, (_, trIdx) => {
                const muted = mutedTracks.has(trIdx);
                const rowClips = clips.filter((c) => c.track === trIdx);
                return (
                  <div key={trIdx} className={`pl-row ${muted ? "muted" : ""}`}>
                    <div className="pl-track-header">
                      <span className="pl-track-name">Track {trIdx + 1}</span>
                      <button
                        className={`mute-led ${!muted ? "on" : "off"}`}
                        onClick={() => toggleTrackMute(trIdx)}
                        title={muted ? "Unmute track" : "Mute track"}
                      />
                    </div>

                    <div className="pl-lane">
                      {Array.from({ length: TOTAL_BARS }, (_, bar) => (
                        <div
                          key={bar}
                          className={`pl-cell ${bar % 4 === 0 ? "bar-start" : ""}`}
                          onClick={() => handleCellClick(trIdx, bar)}
                        />
                      ))}

                      {rowClips.map((clip) => {
                        const pat = project.patterns[clip.patternIndex];
                        return (
                          <div
                            key={clip.id}
                            className="pl-clip"
                            style={{
                              left: `${(clip.bar / TOTAL_BARS) * 100}%`,
                              width: `${(clip.lengthBars / TOTAL_BARS) * 100}%`,
                            }}
                            onContextMenu={(e) => {
                              e.preventDefault();
                              setClips((prev) => prev.filter((c) => c.id !== clip.id));
                            }}
                            onClick={(e) => {
                              e.stopPropagation();
                              onSelectPattern(clip.patternIndex);
                            }}
                            title="Click to select pattern · Right-click to remove clip"
                          >
                            <div className="pl-clip-head">{pat?.name ?? "Pattern"}</div>
                            {pat && (
                              <PatternShadow
                                pattern={pat}
                                channels={project.channels}
                                lengthSteps={clip.lengthBars * 16}
                                className="pl-clip-shadow"
                              />
                            )}
                          </div>
                        );
                      })}
                    </div>
                  </div>
                );
              })}

              {/* Playhead */}
              <div className="pl-playhead-overlay">
                <div className="pl-playhead-line" ref={playheadRef} />
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
};
