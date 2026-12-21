import type { Project } from "./types";

const MIN_BARS = 32;
const MIN_TRACKS = 8;

/** Bars on the playlist grid for a song that ends at bar `end`: always at least 8 empty ones after it. */
export const playlistBars = (end: number) => Math.max(MIN_BARS, Math.ceil((end + 8) / 16) * 16);

/** Rows on the playlist when `last` is the lowest one in use (-1 for none): always an empty one below it. */
export const playlistTracks = (last: number) => Math.max(MIN_TRACKS, last + 2);

/** The grid a project needs, counting its patterns and its automation. */
export function playlistSize(project: Pick<Project, "arrangement" | "automation">) {
  const clips = [...project.arrangement, ...(project.automation ?? [])];
  return {
    bars: playlistBars(clips.reduce((m, c) => Math.max(m, c.bar + c.length_bars), 0)),
    tracks: playlistTracks(clips.reduce((m, c) => Math.max(m, c.track), -1)),
  };
}
