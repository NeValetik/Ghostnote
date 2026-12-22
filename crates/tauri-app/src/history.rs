//! Undo and redo. The interface keeps the list of past states (`ui/src/history`); this puts one of
//! them back. Only what differs is sent to the engine, so playback goes on and plugins that did
//! not change are not loaded again.

use engine::{Channel, EffectSlot, EngineCommand, FX_SLOTS, Project, RecordPhase};
use ghostnote_project::StateOwner;
use tauri::State;

use super::{AppState, DawState, ParamInfoDto, Resting, update_channel_ids};

/// What a channel plays: when this differs, its instrument has to be loaded again.
fn same_source(a: &Channel, b: &Channel) -> bool {
    a.plugin_id == b.plugin_id && a.sample_path == b.sample_path && a.plugin_path == b.plugin_path
}

/// Whether the channel has an instrument running: a frozen one doesn't.
fn runs(channels: &[Channel], ch: &Channel) -> bool {
    !ch.frozen.is_some_and(|by| channels.iter().any(|c| c.id == by))
}

/// The parameter changes that lead from `now` to `then`. One that `then` doesn't mention goes back
/// to its default.
fn param_changes(now: &[(u32, f32)], then: &[(u32, f32)], defaults: &[ParamInfoDto]) -> Vec<(u32, f32)> {
    let value = |list: &[(u32, f32)], id: u32| list.iter().find(|(i, _)| *i == id).map(|(_, v)| *v);
    let mut out: Vec<(u32, f32)> = then.iter().copied().filter(|&(id, v)| value(now, id) != Some(v)).collect();
    for &(id, v) in now {
        if value(then, id).is_none() {
            if let Some(d) = defaults.iter().find(|p| p.id == id).filter(|p| p.default_value != v) {
                out.push((id, d.default_value));
            }
        }
    }
    out
}

impl DawState {
    fn apply_channels(&mut self, now: &[Channel], then: &[Channel]) {
        for old in now {
            if !runs(now, old) {
                continue;
            }
            if !then.iter().any(|c| c.id == old.id && same_source(c, old) && runs(then, c)) {
                // It comes back as it was, with what only its own window can set.
                if let Some(state) = self.editors.get(&old.id).and_then(|e| e.get_state()).filter(|_| old.frozen.is_none()) {
                    let resting = Resting { plugin_id: old.plugin_id.clone(), state, params: old.param_values.clone() };
                    self.resting.insert(old.id, resting);
                }
                self.release_editor(old.id);
                self.engine.send(EngineCommand::RemoveChannel(old.id));
            }
        }
        for ch in then {
            if !runs(then, ch) {
                continue;
            }
            let Some(old) = now.iter().find(|c| c.id == ch.id && same_source(c, ch) && runs(now, c)) else {
                if let Some(init) = self.instantiate_for_channel(ch) {
                    self.engine.send(EngineCommand::AddChannel(init));
                }
                continue;
            };
            if (old.volume, old.pan, old.muted, old.solo) != (ch.volume, ch.pan, ch.muted, ch.solo) {
                self.engine.send(EngineCommand::SetChannelMix {
                    channel_id: ch.id,
                    volume: ch.volume,
                    pan: ch.pan,
                    muted: ch.muted,
                    solo: ch.solo,
                });
            }
            if old.mixer_track != ch.mixer_track {
                self.engine.send(EngineCommand::SetChannelRoute { channel_id: ch.id, mixer_track: ch.mixer_track });
            }
            if old.param_values != ch.param_values {
                let defaults = self.params_for_plugin(&ch.plugin_id);
                for (param_id, value) in param_changes(&old.param_values, &ch.param_values, &defaults) {
                    self.engine.send(EngineCommand::SetChannelParam { channel_id: ch.id, param_id, value });
                    if let Some(editor) = self.editors.get(&ch.id) {
                        editor.set_param(param_id, value);
                    }
                }
            }
        }
    }

    fn apply_effect(&mut self, bus: usize, slot: usize, now: Option<&EffectSlot>, then: Option<&EffectSlot>) {
        match (now, then) {
            (None, None) => {}
            (Some(a), Some(b)) if a.plugin_id == b.plugin_id && a.plugin_path == b.plugin_path => {
                if a.enabled != b.enabled {
                    self.engine.send(EngineCommand::SetFxEnabled { bus, slot, enabled: b.enabled });
                }
                if a.mix != b.mix {
                    self.engine.send(EngineCommand::SetFxMix { bus, slot, mix: b.mix });
                }
                if a.param_values != b.param_values {
                    let defaults = self.params_for_plugin(&b.plugin_id);
                    for (param_id, value) in param_changes(&a.param_values, &b.param_values, &defaults) {
                        self.engine.send(EngineCommand::SetFxParam { bus, slot, param_id, value });
                        if let Some(editor) = self.fx_editors.get(&(bus, slot)) {
                            editor.set_param(param_id, value);
                        }
                    }
                }
            }
            (_, then) => {
                // What was there may come back with a redo.
                let owner = StateOwner::Effect(bus, slot);
                let left = now.and_then(|fx| Some(Resting { plugin_id: fx.plugin_id.clone(), state: self.live_state(owner)?, params: fx.param_values.clone() }));
                self.release_fx_editor(bus, slot);
                let plugin = then.and_then(|fx| self.load_fx(bus, slot, fx).ok());
                // What `then` is to be set to stays when it couldn't be loaded.
                if let Some(left) = left.filter(|_| then.is_none() || plugin.is_some()) {
                    self.resting_fx.insert(owner, left);
                }
                let (enabled, mix) = then.map_or((false, 1.0), |fx| (fx.enabled, fx.mix));
                self.engine.send(EngineCommand::SetFxSlot { bus, slot, plugin, enabled, mix });
            }
        }
    }

    /// Makes `then` the open project, changing only what is different.
    pub(crate) fn apply_project(&mut self, mut then: Project) {
        then.normalize();
        then.active_pattern = then.active_pattern.min(then.patterns.len() - 1);
        // Ids are never handed out twice, not even after an undo.
        then.next_channel_id = then.next_channel_id.max(self.project.next_channel_id);
        then.next_note_id = then.next_note_id.max(self.project.next_note_id);
        let now = std::mem::replace(&mut self.project, then.clone());

        if now.bpm != then.bpm {
            self.engine.send(EngineCommand::SetBpm(then.bpm));
        }
        if now.swing != then.swing {
            self.engine.send(EngineCommand::SetSwing(then.swing));
        }
        if now.master_volume != then.master_volume {
            self.engine.send(EngineCommand::SetMasterVolume(then.master_volume));
        }
        if now.metronome != then.metronome {
            self.engine.send(EngineCommand::SetMetronome(then.metronome));
        }
        self.apply_channels(&now.channels, &then.channels);
        // Another tempo, stretch or slicing gives the samplers other audio.
        self.refresh_samples();
        for (index, insert) in then.mixer.iter().enumerate() {
            let old = &now.mixer[index];
            if (old.volume, old.pan, old.muted, old.solo) != (insert.volume, insert.pan, insert.muted, insert.solo) {
                self.engine.send(EngineCommand::SetInsertMix { index, insert: insert.clone() });
            }
            for slot in 0..FX_SLOTS {
                let old = old.effects.get(slot).and_then(Option::as_ref);
                self.apply_effect(index + 1, slot, old, insert.effects[slot].as_ref());
            }
        }
        for slot in 0..FX_SLOTS {
            let old = now.master_effects.get(slot).and_then(Option::as_ref);
            self.apply_effect(0, slot, old, then.master_effects[slot].as_ref());
        }
        self.sync_routing();
        self.sync_active_pattern();
    }
}

/// Puts the project back to an earlier (or later) state.
#[tauri::command]
pub fn history_apply(state: State<AppState>, project: Project) -> Result<Project, String> {
    if state.telemetry.record_phase() != RecordPhase::Off {
        return Err("Stop recording before undoing".into());
    }
    if project.patterns.is_empty() {
        return Err("That state has no patterns".into());
    }
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.apply_project(project);
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(id: u32, default_value: f32) -> ParamInfoDto {
        ParamInfoDto { id, name: String::new(), unit: String::new(), min: 0.0, max: 1.0, default_value }
    }

    #[test]
    fn only_changed_parameters_are_sent_and_forgotten_ones_go_back_to_default() {
        let defaults = [param(1, 0.5), param(2, 0.5), param(3, 0.25)];
        let now = [(1, 0.5), (2, 0.9), (3, 0.8)];
        assert_eq!(param_changes(&now, &[(1, 0.5), (2, 0.1)], &defaults), [(2, 0.1), (3, 0.25)]);
        assert!(param_changes(&now, &now, &defaults).is_empty());
    }
}
