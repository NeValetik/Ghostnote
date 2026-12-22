//! Freezing an instrument: it is rendered to a file in the background, and the file plays in its
//! place. The plugin is closed meanwhile; what it was set to is kept until it comes back.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc;

use engine::{ExportFormat, Project, RenderChannel, finish_frozen, freeze_project, frozen_sampler_params, same_performance};
use plugins_builtin::{SAMPLER_ID, SampleData};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{AppState, DawState, update_channel_ids};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Plugins are made and dropped on the main thread.
pub(crate) fn on_main<T: Send + 'static>(app: &AppHandle, run: impl FnOnce(&mut DawState) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let state = handle.state::<AppState>();
        let result = state.daw.lock().map_err(err).and_then(|mut daw| run(&mut daw));
        let _ = tx.send(result);
    })
    .map_err(err)?;
    rx.recv().map_err(err)?
}

fn frozen_path(dir: &Path, name: &str) -> PathBuf {
    let clean: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).collect();
    let clean = match clean.trim().trim_matches('.') {
        "" => "Channel",
        c => c,
    };
    (1..).map(|n| dir.join(format!("Frozen {clean} {n}.wav"))).find(|p| !p.exists()).expect("some number is free")
}

/// Replaces an instrument by a recording of what it plays in the song. One that is frozen already
/// is recorded again. Sends `freeze-progress` (0..1) meanwhile. `None` if it was cancelled.
#[tauri::command(async)]
pub fn freeze_channel(app: AppHandle, channel_id: u32) -> Result<Option<Project>, String> {
    let (then, sample_rate, mut channels) = on_main(&app, move |daw| daw.start_freeze(channel_id))?;

    let cancel = app.state::<AppState>().daw.lock().map_err(err)?.export_cancel.clone();
    let song = freeze_project(&then, channel_id);
    let mut last = 0.0f32;
    let rendered = engine::render_song(&song, &mut channels, sample_rate, |p| {
        if p - last >= 0.02 {
            last = p;
            let _ = app.emit("freeze-progress", p);
        }
        !cancel.load(Ordering::Relaxed)
    });
    let cancelled = cancel.load(Ordering::Relaxed);
    let written = rendered.and_then(|mut audio| {
        let gain = finish_frozen(&mut audio, &song);
        let dir = crate::recording::sounds_dir(&app)?.join("Frozen");
        std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
        let name = song.channels.iter().find(|c| c.id == channel_id).map_or("", |c| &c.name);
        let path = frozen_path(&dir, name);
        engine::write_audio(&path, &audio, ExportFormat::Wav { bits: 24 })?;
        let sample = plugins_builtin::decode_file(&path)?;
        Ok((path, sample, gain))
    });

    on_main(&app, move |daw| {
        drop(channels);
        daw.exporting = false;
        if cancelled {
            if let Ok((path, ..)) = &written {
                let _ = std::fs::remove_file(path);
            }
            return Ok(None);
        }
        let (path, sample, gain) = written?;
        if !same_performance(&then, &daw.project, channel_id) {
            let _ = std::fs::remove_file(&path);
            return Err("The song changed while it was being frozen. Freeze it again".into());
        }
        daw.place_frozen(channel_id, &path, sample, gain)?;
        Ok(Some(daw.project.clone()))
    })
    .inspect(|_| {
        let state = app.state::<AppState>();
        if let Ok(daw) = state.daw.lock() {
            update_channel_ids(&state, &daw.project);
        }
    })
}

/// Brings a frozen instrument back. `channel_id` is the instrument or its recording.
#[tauri::command]
pub fn unfreeze_channel(state: State<AppState>, channel_id: u32) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(err)?;
    daw.unfreeze(channel_id)?;
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}

impl DawState {
    /// What is needed to render the instrument: the project as it is now, the sample rate, and
    /// a second instance of its plugin.
    fn start_freeze(&mut self, channel_id: u32) -> Result<(Project, f32, Vec<RenderChannel>), String> {
        if self.exporting {
            return Err("Wait until the running export or freeze is done".into());
        }
        if self.project.frozen_behind(channel_id).is_some() {
            return Err("This is a frozen recording already".into());
        }
        let then = self.project.clone();
        let song = freeze_project(&then, channel_id);
        let ch = song.channels.iter().find(|c| c.id == channel_id).ok_or("That channel is gone")?;
        if !engine::SongSchedule::build(&song).events.get(&channel_id).is_some_and(|e| !e.is_empty()) {
            return Err(format!("{} plays nothing on the playlist, so there is nothing to freeze", ch.name));
        }
        if self.safe_mode && ch.plugin_id.starts_with("ext.") {
            return Err("VST plugins are off in safe mode".into());
        }
        let sample_rate = self.engine.sample_rate();
        let plugin = self.render_instance(ch, &song.tempo_map().tempos(), sample_rate)?;
        self.exporting = true;
        self.export_cancel.store(false, Ordering::Relaxed);
        Ok((then, sample_rate, vec![RenderChannel { channel_id, plugin }]))
    }

    /// Puts the recording in the instrument's place, or in that of its older recording.
    fn place_frozen(&mut self, channel_id: u32, path: &Path, sample: SampleData, gain_db: f32) -> Result<(), String> {
        let key = path.to_string_lossy().into_owned();
        self.sample_cache.insert(key.clone(), sample);
        let defaults = self.params_for_plugin(SAMPLER_ID).into_iter().map(|p| (p.id, p.name, p.default_value));
        let params = frozen_sampler_params(defaults, gain_db);
        let mut project = self.project.clone();
        project.unfreeze(channel_id);
        project.freeze(channel_id, key, params).ok_or("This channel can't be frozen")?;
        self.apply_project(project);
        Ok(())
    }

    pub(crate) fn unfreeze(&mut self, channel_id: u32) -> Result<(), String> {
        let mut project = self.project.clone();
        let source = project.frozen_behind(channel_id).unwrap_or(channel_id);
        project.unfreeze(source).ok_or("This channel isn't frozen")?;
        self.apply_project(project);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::ArrangementClip;

    /// Freezes like the command does, and returns the loudest sample of the recording.
    fn freeze(daw: &mut DawState, id: u32, dir: &Path) -> f32 {
        let (then, rate, mut channels) = daw.start_freeze(id).unwrap();
        let song = freeze_project(&then, id);
        let mut audio = engine::render_song(&song, &mut channels, rate, |_| true).unwrap();
        daw.exporting = false;
        let gain = finish_frozen(&mut audio, &song);
        let path = frozen_path(dir, "Test");
        engine::write_audio(&path, &audio, ExportFormat::Wav { bits: 24 }).unwrap();
        daw.place_frozen(id, &path, plugins_builtin::decode_file(&path).unwrap(), gain).unwrap();
        audio.left.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    fn vst_bytes(daw: &DawState, id: u32) -> Vec<u8> {
        match daw.editors.get(&id).and_then(|e| e.get_state()) {
            Some(vst_host::PluginState::Vst3(bytes)) => bytes,
            _ => Vec::new(),
        }
    }

    /// Needs an audio output and a VST3 instrument: `GHOSTNOTE_TEST_VST3=/path/to/Synth.vst3`.
    #[test]
    #[ignore]
    fn an_instrument_rests_while_frozen_and_comes_back_as_it_was() {
        let dir = std::env::temp_dir().join(format!("ghostnote-freeze-app-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut daw = DawState::new();
        let mut p = Project::starter();
        p.arrangement = vec![ArrangementClip { id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 1.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 }];
        let id = p.channels[0].id;
        p.patterns[0].ensure_track(id).steps[0].active = true;
        if let Some(path) = std::env::var_os("GHOSTNOTE_TEST_VST3") {
            p.channels[0].plugin_id = "ext.vst3.test".into();
            p.channels[0].param_values.clear();
            p.channels[0].plugin_path = Some(path.to_string_lossy().into_owned());
        }
        daw.project = p;
        daw.sync_all_with(Vec::new());
        let vst = daw.editors.contains_key(&id);
        if vst {
            // Something only the plugin's own window would change.
            daw.editors[&id].set_param(0, 0.123);
        }
        assert_eq!(vst, std::env::var_os("GHOSTNOTE_TEST_VST3").is_some(), "the plugin loads");
        let before = vst_bytes(&daw, id);
        assert_eq!(before.is_empty(), !vst);

        assert!(freeze(&mut daw, id, &dir) > 0.01, "silent");
        assert!(!daw.editors.contains_key(&id), "the plugin is closed");
        assert!(freeze(&mut daw, id, &dir) > 0.01, "silent the second time");
        assert_eq!(daw.project.channels.iter().filter(|c| c.name.ends_with("(frozen)")).count(), 1);
        let recording = daw.project.channels[0].frozen.unwrap();
        assert!(daw.start_freeze(recording).is_err());
        daw.unfreeze(recording).unwrap();
        assert_eq!(daw.editors.contains_key(&id), vst);
        assert_eq!(vst_bytes(&daw, id), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn file_names_are_safe() {
        let dir = Path::new("no-such-folder");
        assert_eq!(frozen_path(dir, "Lead 1/2"), dir.join("Frozen Lead 1_2 1.wav"));
        assert_eq!(frozen_path(dir, " .. "), dir.join("Frozen Channel 1.wav"));
    }
}
