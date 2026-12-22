import { useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "../bridge";
import { LocalAccountProvider, type AccountProvider, type Profile, type ProfileDraft } from "./provider";

interface AccountState {
  kind: AccountProvider["kind"];
  profiles: Profile[];
  current: Profile | null;
}

/** The one place that decides where accounts live. */
const provider: AccountProvider = new LocalAccountProvider(localStorage);

let state: AccountState = { kind: provider.kind, profiles: [], current: null };
const listeners = new Set<() => void>();

async function refresh() {
  const [profiles, current] = await Promise.all([provider.list(), provider.current()]);
  state = { kind: provider.kind, profiles, current };
  listeners.forEach((l) => l());
  // New versions of a song carry this name.
  if (isTauri) await invoke("set_version_author", { name: current?.name ?? "" }).catch(() => {});
}

async function change<T>(work: Promise<T>): Promise<T> {
  const result = await work;
  await refresh();
  return result;
}

export const accountActions = {
  refresh,
  signIn: (id: string) => change(provider.signIn(id)),
  signOut: () => change(provider.signOut()),
  create: (draft: ProfileDraft) => change(provider.create(draft)),
  update: (id: string, draft: ProfileDraft) => change(provider.update(id, draft)),
  remove: (id: string) => change(provider.remove(id)),
};

void refresh();

export function useAccount(): AccountState {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => state,
  );
}
