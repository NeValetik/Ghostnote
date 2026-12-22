//! Groups, sends and sidechains: where each mixer track goes and what its effects listen to. The
//! rules are the engine's (`engine::routing`); these commands refuse whatever breaks them.

use std::sync::Arc;

use engine::routing::MAX_SEND;
use engine::{EngineCommand, InsertSend, MIXER_INSERTS, MixerInsert, Project, Routing, check_routing, takes_sidechain};
use tauri::State;

use super::{AppState, DawState, fx_slot_mut};

fn insert_mut(project: &mut Project, track: u32) -> Result<&mut MixerInsert, String> {
    let index = (track as usize).checked_sub(1);
    index.and_then(|b| project.mixer.get_mut(b)).ok_or_else(|| format!("Mixer track must be 1–{MIXER_INSERTS}"))
}

/// Makes a change to the project's connections, or leaves the project alone if they can't work.
fn change(project: &mut Project, edit: impl FnOnce(&mut Project) -> Result<(), String>) -> Result<(), String> {
    let before = (project.mixer.clone(), project.master_effects.clone());
    let result = edit(project).and_then(|()| check_routing(project));
    if result.is_err() {
        (project.mixer, project.master_effects) = before;
    }
    result
}

impl DawState {
    /// Sends the mixer's connections to the engine. Call after effects moved, too: sidechains
    /// belong to slots there.
    pub(crate) fn sync_routing(&self) {
        self.engine.send(EngineCommand::SetRouting(Arc::new(Routing::new(&self.project))));
    }
}

fn edit(state: &AppState, edit: impl FnOnce(&mut Project) -> Result<(), String>) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    change(&mut daw.project, edit)?;
    daw.sync_routing();
    Ok(daw.project.clone())
}

/// Sends a mixer track into another one, or with `None` to the master.
#[tauri::command]
pub fn set_insert_output(state: State<AppState>, track: u32, output: Option<u32>) -> Result<Project, String> {
    edit(&state, |p| {
        insert_mut(p, track)?.output = output;
        Ok(())
    })
}

/// Puts a mixer track into a new group: a free track with a name.
#[tauri::command]
pub fn create_group(state: State<AppState>, track: u32) -> Result<Project, String> {
    edit(&state, |p| new_group(p, track))
}

fn new_group(p: &mut Project, track: u32) -> Result<(), String> {
    insert_mut(p, track)?;
    // The track itself may be free, but can't be its own group.
    let used: Vec<u32> = p.channels.iter().filter_map(|c| c.mixer_track).chain([track]).collect();
    let fed = |t: u32| p.mixer.iter().any(|m| m.output == Some(t) || m.sends.iter().any(|s| s.target == t));
    let bare = |m: &MixerInsert| m.name.is_none() && m.output.is_none() && m.sends.is_empty() && m.effects.iter().all(Option::is_none);
    let free = (1..=MIXER_INSERTS as u32).rev().find(|t| !used.contains(t) && !fed(*t) && bare(&p.mixer[*t as usize - 1]));
    let group = free.ok_or("Every mixer track is in use")?;
    let name = (1..).map(|n| format!("Group {n}")).find(|n| p.mixer.iter().all(|m| m.name.as_ref() != Some(n)));
    // The group goes where the track went, so a group within a group works.
    let output = p.mixer[track as usize - 1].output.replace(group);
    let insert = &mut p.mixer[group as usize - 1];
    (insert.name, insert.output) = (name, output);
    Ok(())
}

/// Adds a send, or takes it away with a `level` of `None`.
#[tauri::command]
pub fn set_insert_send(state: State<AppState>, track: u32, target: u32, level: Option<f32>) -> Result<Project, String> {
    edit(&state, |p| set_send(p, track, target, level))
}

fn set_send(p: &mut Project, track: u32, target: u32, level: Option<f32>) -> Result<(), String> {
    let sends = &mut insert_mut(p, track)?.sends;
    let level = level.map(|l| if l.is_finite() { l.clamp(0.0, MAX_SEND) } else { 0.0 });
    match (sends.iter_mut().find(|s| s.target == target), level) {
        (Some(send), Some(level)) => send.level = level,
        (None, Some(level)) => sends.push(InsertSend { target, level }),
        (_, None) => sends.retain(|s| s.target != target),
    }
    Ok(())
}

/// Turns a send up or down. Quicker than `set_insert_send`, for dragging its knob.
#[tauri::command]
pub fn set_insert_send_level(state: State<AppState>, track: u32, target: u32, level: f32) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if !insert_mut(&mut daw.project, track)?.sends.iter().any(|s| s.target == target) {
        return Err("There is no such send".into());
    }
    set_send(&mut daw.project, track, target, Some(level))?;
    daw.sync_routing();
    Ok(())
}

/// Names a mixer track. Without a name it goes by the instruments in it.
#[tauri::command]
pub fn set_insert_name(state: State<AppState>, track: u32, name: Option<String>) -> Result<Project, String> {
    edit(&state, |p| {
        insert_mut(p, track)?.name = name.map(|n| n.trim().chars().take(40).collect()).filter(|n: &String| !n.is_empty());
        Ok(())
    })
}

/// Makes an effect listen to a mixer track, or with `None` to its own input again.
#[tauri::command]
pub fn set_fx_sidechain(state: State<AppState>, bus: usize, slot: usize, source: Option<u32>) -> Result<Project, String> {
    edit(&state, |p| {
        let fx = fx_slot_mut(p, bus, slot)?.as_mut().ok_or("There is no effect in that slot")?;
        if source.is_some() && !takes_sidechain(&fx.plugin_id) {
            return Err(format!("{} can't listen to another track", fx.name));
        }
        fx.sidechain = source;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_that_cant_work_leaves_the_project_alone() {
        let mut p = Project::starter();
        p.normalize();
        change(&mut p, |p| set_send(p, 1, 2, Some(0.5))).unwrap();
        assert!(change(&mut p, |p| set_send(p, 2, 1, Some(0.5))).is_err());
        assert!(p.mixer[1].sends.is_empty());
        change(&mut p, |p| set_send(p, 1, 2, Some(9.0))).unwrap();
        assert_eq!(p.mixer[0].sends, [InsertSend { target: 2, level: MAX_SEND }]);
        change(&mut p, |p| set_send(p, 1, 2, None)).unwrap();
        assert!(p.mixer[0].sends.is_empty());
    }

    #[test]
    fn a_new_group_takes_a_free_track_and_nests() {
        let mut p = Project::blank();
        p.normalize();
        change(&mut p, |p| new_group(p, 1)).unwrap();
        assert_eq!((p.mixer[0].output, p.mixer[15].name.as_deref()), (Some(16), Some("Group 1")));
        change(&mut p, |p| new_group(p, 1)).unwrap();
        assert_eq!((p.mixer[0].output, p.mixer[14].output), (Some(15), Some(16)));
        assert_eq!(p.mixer[14].name.as_deref(), Some("Group 2"));
        assert_eq!(p.free_mixer_track(), Some(1), "groups are not free");
    }
}
