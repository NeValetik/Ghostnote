/** Who is using Ghostnote. */
export interface Profile {
  id: string;
  name: string;
  /** Avatar background, one of `PROFILE_COLORS`. */
  color: string;
}

export type ProfileDraft = Pick<Profile, "name" | "color">;

/**
 * Where accounts come from. The app only talks to this, so accounts kept on a server can replace
 * the local ones without touching the interface.
 */
export interface AccountProvider {
  /** `device`: the profiles never leave this computer. */
  readonly kind: "device" | "cloud";
  list(): Promise<Profile[]>;
  current(): Promise<Profile | null>;
  signIn(id: string): Promise<Profile>;
  signOut(): Promise<void>;
  create(draft: ProfileDraft): Promise<Profile>;
  update(id: string, draft: ProfileDraft): Promise<Profile>;
  remove(id: string): Promise<void>;
}

export const NAME_MAX = 60;
export const PROFILE_COLORS = ["#8c8c8c", "#b0776a", "#a8935c", "#7d9a72", "#6a93a8", "#8a80b8", "#ab7596"];

/** One or two letters for the avatar. */
export function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  const letters = words.length > 1 ? [words[0], words[words.length - 1]] : words;
  return letters.map((w) => [...w][0]).join("").toUpperCase() || "?";
}

function clean(draft: ProfileDraft): ProfileDraft {
  const name = [...draft.name.trim().replace(/\s+/g, " ")].slice(0, NAME_MAX).join("");
  if (!name) throw new Error("Give the profile a name");
  return { name, color: PROFILE_COLORS.includes(draft.color) ? draft.color : PROFILE_COLORS[0] };
}

const KEY = "ghostnote.profiles.v1";

interface Saved {
  profiles: Profile[];
  current: string | null;
}

/** Profiles kept on this computer. They have no password: anyone at the computer could go around it. */
export class LocalAccountProvider implements AccountProvider {
  readonly kind = "device";
  private readonly storage: Pick<Storage, "getItem" | "setItem">;

  constructor(storage: Pick<Storage, "getItem" | "setItem">) {
    this.storage = storage;
  }

  private read(): Saved {
    try {
      const raw = JSON.parse(this.storage.getItem(KEY) ?? "{}") as Partial<Saved>;
      const profiles = (Array.isArray(raw.profiles) ? raw.profiles : []).filter(
        (p) => typeof p?.id === "string" && typeof p.name === "string" && typeof p.color === "string",
      );
      return { profiles, current: profiles.some((p) => p.id === raw.current) ? (raw.current ?? null) : null };
    } catch {
      return { profiles: [], current: null };
    }
  }

  private write(saved: Saved) {
    try {
      this.storage.setItem(KEY, JSON.stringify(saved));
    } catch {
      throw new Error("The profile could not be stored on this computer");
    }
  }

  private find(saved: Saved, id: string): Profile {
    const profile = saved.profiles.find((p) => p.id === id);
    if (!profile) throw new Error("That profile no longer exists");
    return profile;
  }

  async list() {
    return this.read().profiles;
  }

  async current() {
    const saved = this.read();
    return saved.profiles.find((p) => p.id === saved.current) ?? null;
  }

  async signIn(id: string) {
    const saved = this.read();
    const profile = this.find(saved, id);
    this.write({ ...saved, current: id });
    return profile;
  }

  async signOut() {
    this.write({ ...this.read(), current: null });
  }

  async create(draft: ProfileDraft) {
    const saved = this.read();
    const profile = { id: crypto.randomUUID(), ...clean(draft) };
    this.write({ profiles: [...saved.profiles, profile], current: profile.id });
    return profile;
  }

  async update(id: string, draft: ProfileDraft) {
    const saved = this.read();
    const profile = { ...this.find(saved, id), ...clean(draft) };
    this.write({ ...saved, profiles: saved.profiles.map((p) => (p.id === id ? profile : p)) });
    return profile;
  }

  async remove(id: string) {
    const saved = this.read();
    this.find(saved, id);
    this.write({
      profiles: saved.profiles.filter((p) => p.id !== id),
      current: saved.current === id ? null : saved.current,
    });
  }
}
