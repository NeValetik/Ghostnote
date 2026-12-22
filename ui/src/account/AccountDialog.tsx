import React, { useState } from "react";
import { DialogShell } from "../dialogs/DialogShell";
import { accountActions, useAccount } from "./accountStore";
import { Avatar } from "./Avatar";
import { NAME_MAX, PROFILE_COLORS, type Profile } from "./provider";
import "./account.css";

const ProfileForm: React.FC<{ profile: Profile | null; onDone: () => void; onError: (e: unknown) => void }> = ({
  profile,
  onDone,
  onError,
}) => {
  const [name, setName] = useState(profile?.name ?? "");
  const [color, setColor] = useState(profile?.color ?? PROFILE_COLORS[0]);
  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    const draft = { name, color };
    (profile ? accountActions.update(profile.id, draft) : accountActions.create(draft)).then(onDone, onError);
  };
  return (
    <form className="acc-form" onSubmit={submit}>
      <label className="acc-field" data-field="name">
        <span>Name</span>
        <input type="text" value={name} maxLength={NAME_MAX} placeholder="e.g. your artist name" onChange={(e) => setName(e.target.value)} />
      </label>
      <div className="acc-field" data-field="color" role="group" aria-label="Color">
        <span>Color</span>
        <div className="acc-colors">
          {PROFILE_COLORS.map((c, i) => (
            <button
              key={c}
              type="button"
              className={c === color ? "on" : ""}
              style={{ background: c }}
              aria-label={`Color ${i + 1}`}
              aria-pressed={c === color}
              onClick={() => setColor(c)}
            />
          ))}
        </div>
      </div>
      <div className="acc-actions">
        <button type="submit" className="gitreq-btn default" disabled={!name.trim()}>
          {profile ? "Save changes" : "Create profile"}
        </button>
        <button type="button" className="gitreq-btn" onClick={onDone}>
          Cancel
        </button>
      </div>
    </form>
  );
};

export const AccountDialog: React.FC<{ close: () => void }> = ({ close }) => {
  const { profiles, current, kind } = useAccount();
  /** The profile being edited, or "new". */
  const [editing, setEditing] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const fail = (e: unknown) => setError(e instanceof Error ? e.message : String(e));
  const act = (work: Promise<unknown>) => {
    setError(null);
    work.catch(fail);
  };
  const form = profiles.length === 0 ? "new" : editing;
  const done = () => {
    setError(null);
    if (profiles.length === 0 && form === "new") close();
    setEditing(null);
  };

  return (
    <DialogShell title="Profile" onClose={close} width={460}>
      {kind === "device" && (
        <p className="acc-note">
          Profiles are stored on this computer only. There is no cloud account yet, so nothing is synced, and there is no
          password. Your name is written into the versions you save.
        </p>
      )}
      <ul className="acc-list">
        {profiles.map((p) => (
          <li key={p.id} className={p.id === current?.id ? "current" : ""}>
            <Avatar profile={p} size={28} />
            <span className="acc-name">
              <strong>{p.name}</strong>
              {p.id === current?.id && <span>In use</span>}
            </span>
            {removing === p.id ? (
              <>
                <button
                  className="gitreq-btn"
                  onClick={() => {
                    setRemoving(null);
                    act(accountActions.remove(p.id));
                  }}
                >
                  Remove {p.name}
                </button>
                <button className="gitreq-btn" onClick={() => setRemoving(null)}>
                  Keep
                </button>
              </>
            ) : (
              <>
                {p.id === current?.id ? (
                  <button className="gitreq-btn" data-field="signout" onClick={() => act(accountActions.signOut())}>
                    Sign out
                  </button>
                ) : (
                  <button className="gitreq-btn" onClick={() => act(accountActions.signIn(p.id))}>
                    Use
                  </button>
                )}
                <button className="gitreq-btn" onClick={() => setEditing(p.id)}>
                  Edit
                </button>
                <button className="gitreq-btn" onClick={() => setRemoving(p.id)}>
                  Remove…
                </button>
              </>
            )}
          </li>
        ))}
      </ul>
      {form ? (
        <ProfileForm key={form} profile={profiles.find((p) => p.id === form) ?? null} onDone={done} onError={fail} />
      ) : (
        <button className="gitreq-btn" data-field="new" onClick={() => setEditing("new")}>
          New profile…
        </button>
      )}
      {error && (
        <div className="gitreq-error" role="alert">
          {error}
        </div>
      )}
    </DialogShell>
  );
};
