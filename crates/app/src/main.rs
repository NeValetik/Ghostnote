//! Depeche Studio — Cross-platform Rust DAW with Step Sequencer, Piano Roll,
//! and DSPF open-source plugin host.

mod channel_rack;
mod piano_roll;
mod theme;

use std::collections::HashMap;
use std::path::PathBuf;

use dspf_host::{ParamInfo, PluginRegistry};
use eframe::egui;
use egui::{Color32, CornerRadius, Rect, Sense, Stroke, pos2, vec2};
use engine::{AudioChannelInit, AudioEngine, Channel, EngineCommand, Project};

use channel_rack::{ChannelRackAction, show_channel_rack};
use piano_roll::{PianoRollAction, PianoRollState};

fn main() -> eframe::Result {
    env_logger::init();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Depeche Studio")
            .with_inner_size([1320.0, 820.0])
            .with_min_inner_size([960.0, 620.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Depeche Studio",
        native_options,
        Box::new(|cc| {
            theme::apply_studio_theme(&cc.egui_ctx);
            Ok(Box::new(DepecheApp::new()))
        }),
    )
}

struct DepecheApp {
    project: Project,
    registry: PluginRegistry,
    engine: AudioEngine,
    selected_channel_id: u32,
    piano_roll: PianoRollState,
    /// Cached parameter schemas per plugin ID for the Inspector panel.
    param_cache: HashMap<String, Vec<ParamInfo>>,
    plugins_dir: PathBuf,
    status_message: String,
    peak_l_smooth: f32,
    peak_r_smooth: f32,
}

impl DepecheApp {
    fn new() -> Self {
        let mut registry = PluginRegistry::new();
        plugins_builtin::register_builtins(&mut registry);

        let plugins_dir = resolve_plugins_dir();
        let _ = std::fs::create_dir_all(&plugins_dir);
        let scan_results = registry.scan_directory(&plugins_dir);
        let external_loaded = scan_results.iter().filter(|r| r.is_ok()).count();

        let project = Project::starter();
        let selected_channel_id = project.channels.first().map(|c| c.id).unwrap_or(1);

        let engine = AudioEngine::start(
            project.active_pattern().clone(),
            project.bpm,
            project.master_volume,
        );

        let mut app = Self {
            project,
            registry,
            engine,
            selected_channel_id,
            piano_roll: PianoRollState::default(),
            param_cache: HashMap::new(),
            plugins_dir,
            status_message: if external_loaded > 0 {
                format!("Loaded {external_loaded} external DSPF plugin(s)")
            } else {
                "Ready — press Space to play".into()
            },
            peak_l_smooth: 0.0,
            peak_r_smooth: 0.0,
        };

        app.sync_all_channels_to_engine();
        app.engine
            .send(EngineCommand::SetSwing(app.project.swing));
        app.engine
            .send(EngineCommand::SetMetronome(app.project.metronome));
        app
    }

    fn instantiate_for_channel(&mut self, ch: &Channel) -> Option<AudioChannelInit> {
        let sr = self.engine.sample_rate;
        match self.registry.instantiate(&ch.plugin_id, sr) {
            Ok(mut inst) => {
                // Cache parameter schema
                let params = inst.params().to_vec();
                self.param_cache.insert(ch.plugin_id.clone(), params);

                // Apply saved parameter values
                for &(pid, val) in &ch.param_values {
                    inst.set_param(pid, val);
                }

                Some(AudioChannelInit {
                    channel_id: ch.id,
                    plugin: inst,
                    volume: ch.volume,
                    pan: ch.pan,
                    muted: ch.muted,
                    solo: ch.solo,
                })
            }
            Err(err) => {
                self.status_message = format!("Plugin error ({}): {err}", ch.plugin_id);
                None
            }
        }
    }

    fn sync_all_channels_to_engine(&mut self) {
        let channels = self.project.channels.clone();
        let mut inits = Vec::new();
        for ch in &channels {
            if let Some(init) = self.instantiate_for_channel(ch) {
                inits.push(init);
            }
        }
        self.engine.send(EngineCommand::ReplaceAllChannels(inits));
        self.engine
            .send(EngineCommand::UpdatePattern(self.project.active_pattern().clone()));
    }

    fn rescan_plugins(&mut self) {
        let results = self.registry.scan_directory(&self.plugins_dir);
        let ok_count = results.iter().filter(|r| r.is_ok()).count();
        let err_count = results.iter().filter(|r| r.is_err()).count();
        self.status_message = if err_count > 0 {
            format!("Scanned plugins/: {ok_count} loaded, {err_count} failed")
        } else {
            format!("Scanned plugins/: {ok_count} external DSPF plugin(s) available")
        };
    }

    fn save_project_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Depeche Studio Project", &["dsp", "json"])
            .set_file_name(format!("{}.dsp", self.project.name.replace(' ', "_")))
            .save_file()
        {
            match self.project.to_json() {
                Ok(json) => match std::fs::write(&path, json) {
                    Ok(_) => {
                        self.status_message = format!("Saved {}", path.display());
                    }
                    Err(err) => {
                        self.status_message = format!("Save failed: {err}");
                    }
                },
                Err(err) => {
                    self.status_message = format!("Serialize failed: {err}");
                }
            }
        }
    }

    fn load_project_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Depeche Studio Project", &["dsp", "json"])
            .pick_file()
        {
            match std::fs::read_to_string(&path) {
                Ok(text) => match Project::from_json(&text) {
                    Ok(proj) => {
                        self.project = proj;
                        self.selected_channel_id = self
                            .project
                            .channels
                            .first()
                            .map(|c| c.id)
                            .unwrap_or(1);
                        self.engine.send(EngineCommand::Stop);
                        self.engine.send(EngineCommand::SetBpm(self.project.bpm));
                        self.engine
                            .send(EngineCommand::SetSwing(self.project.swing));
                        self.engine
                            .send(EngineCommand::SetMasterVolume(self.project.master_volume));
                        self.engine
                            .send(EngineCommand::SetMetronome(self.project.metronome));
                        self.sync_all_channels_to_engine();
                        self.status_message = format!("Opened {}", path.display());
                    }
                    Err(err) => {
                        self.status_message = format!("Invalid project file: {err}");
                    }
                },
                Err(err) => {
                    self.status_message = format!("Read failed: {err}");
                }
            }
        }
    }

    fn handle_channel_rack_actions(&mut self, actions: Vec<ChannelRackAction>) {
        let mut pattern_dirty = false;
        for action in actions {
            match action {
                ChannelRackAction::SelectChannel(id) => {
                    self.selected_channel_id = id;
                }
                ChannelRackAction::ToggleStep => {
                    pattern_dirty = true;
                }
                ChannelRackAction::UpdateMix {
                    channel_id,
                    volume,
                    pan,
                    muted,
                    solo,
                } => {
                    self.engine.send(EngineCommand::SetChannelMix {
                        channel_id,
                        volume,
                        pan,
                        muted,
                        solo,
                    });
                }
                ChannelRackAction::PreviewChannel(id) => {
                    self.engine.send(EngineCommand::PreviewNoteOn {
                        channel_id: id,
                        note: 60,
                        velocity: 0.9,
                    });
                }
                ChannelRackAction::RemoveChannel(id) => {
                    if self.project.channels.len() > 1 {
                        self.project.channels.retain(|c| c.id != id);
                        for pat in &mut self.project.patterns {
                            pat.tracks.retain(|t| t.channel_id != id);
                        }
                        self.engine.send(EngineCommand::RemoveChannel(id));
                        if self.selected_channel_id == id {
                            self.selected_channel_id = self.project.channels[0].id;
                        }
                        pattern_dirty = true;
                    }
                }
                ChannelRackAction::AddChannel(plugin_id) => {
                    let plugin_name = self
                        .registry
                        .find(&plugin_id)
                        .map(|p| p.metadata.name.clone())
                        .unwrap_or_else(|| "Instrument".into());
                    let id = self.project.alloc_channel_id();
                    let color = theme::CHANNEL_PALETTE
                        [(self.project.channels.len()) % theme::CHANNEL_PALETTE.len()];
                    let ch = Channel {
                        id,
                        name: plugin_name,
                        plugin_id,
                        color,
                        volume: 0.80,
                        pan: 0.0,
                        muted: false,
                        solo: false,
                        param_values: Vec::new(),
                    };
                    if let Some(init) = self.instantiate_for_channel(&ch) {
                        self.engine.send(EngineCommand::AddChannel(init));
                        self.project.channels.push(ch);
                        for pat in &mut self.project.patterns {
                            pat.ensure_track(id);
                        }
                        self.selected_channel_id = id;
                        pattern_dirty = true;
                    }
                }
            }
        }
        if pattern_dirty {
            self.engine
                .send(EngineCommand::UpdatePattern(self.project.active_pattern().clone()));
        }
    }

    fn show_transport_bar(&mut self, ctx: &egui::Context, playhead_step: f32, is_playing: bool) {
        egui::TopBottomPanel::top("transport_bar")
            .exact_height(46.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Brand
                    ui.label(
                        egui::RichText::new("DEPECHE STUDIO")
                            .monospace()
                            .size(13.0)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );

                    ui.separator();

                    // Play / Pause
                    let play_btn = egui::Button::new(
                        egui::RichText::new(if is_playing { "PAUSE" } else { "PLAY" })
                            .monospace()
                            .size(11.5)
                            .strong()
                            .color(if is_playing {
                                Color32::BLACK
                            } else {
                                theme::TEXT_PRIMARY
                            }),
                    )
                    .min_size(vec2(58.0, 26.0))
                    .fill(if is_playing {
                        theme::ACCENT_PLAY
                    } else {
                        theme::BG_RAISED
                    });
                    if ui.add(play_btn).on_hover_text("Play / Pause (Space)").clicked() {
                        self.engine.send(EngineCommand::SetPlaying(!is_playing));
                    }

                    // Stop
                    let stop_btn = egui::Button::new(
                        egui::RichText::new("STOP")
                            .monospace()
                            .size(11.5)
                            .strong(),
                    )
                    .min_size(vec2(50.0, 26.0));
                    if ui.add(stop_btn).on_hover_text("Stop and return to step 1").clicked() {
                        self.engine.send(EngineCommand::Stop);
                    }

                    ui.separator();

                    // BPM
                    ui.label(egui::RichText::new("BPM").size(11.0).color(theme::TEXT_MUTED));
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.project.bpm)
                                .range(40.0..=240.0)
                                .speed(0.5)
                                .fixed_decimals(1),
                        )
                        .changed()
                    {
                        self.engine.send(EngineCommand::SetBpm(self.project.bpm));
                    }

                    // Swing
                    ui.label(egui::RichText::new("SWING").size(11.0).color(theme::TEXT_MUTED));
                    let mut swing_pct = self.project.swing * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut swing_pct)
                                .range(0.0..=45.0)
                                .speed(0.5)
                                .fixed_decimals(0)
                                .suffix("%"),
                        )
                        .changed()
                    {
                        self.project.swing = swing_pct / 100.0;
                        self.engine.send(EngineCommand::SetSwing(self.project.swing));
                    }

                    // Metronome
                    let metro_btn = egui::Button::new(
                        egui::RichText::new("CLICK").monospace().size(10.5).color(
                            if self.project.metronome {
                                Color32::BLACK
                            } else {
                                theme::TEXT_MUTED
                            },
                        ),
                    )
                    .fill(if self.project.metronome {
                        theme::ACCENT_AMBER
                    } else {
                        theme::BG_RAISED
                    });
                    if ui.add(metro_btn).on_hover_text("Toggle Metronome").clicked() {
                        self.project.metronome = !self.project.metronome;
                        self.engine
                            .send(EngineCommand::SetMetronome(self.project.metronome));
                    }

                    // Position LED readout
                    let step_int = playhead_step.floor() as usize;
                    let bar = step_int / 16 + 1;
                    let beat = (step_int % 16) / 4 + 1;
                    let sixteenth = (step_int % 4) + 1;
                    let (led_rect, _) = ui.allocate_exact_size(vec2(64.0, 24.0), Sense::hover());
                    ui.painter()
                        .rect_filled(led_rect, CornerRadius::same(2), theme::BG_WELL);
                    ui.painter().text(
                        led_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{bar:02}:{beat}:{sixteenth}"),
                        egui::FontId::monospace(12.0),
                        theme::ACCENT_AMBER,
                    );

                    ui.separator();

                    // Pattern selector
                    ui.label(egui::RichText::new("PAT").size(11.0).color(theme::TEXT_MUTED));
                    for idx in 0..self.project.patterns.len() {
                        let active = self.project.active_pattern == idx;
                        let btn = egui::Button::new(
                            egui::RichText::new(format!("{}", idx + 1))
                                .monospace()
                                .size(11.0)
                                .color(if active {
                                    Color32::BLACK
                                } else {
                                    theme::TEXT_PRIMARY
                                }),
                        )
                        .min_size(vec2(24.0, 24.0))
                        .fill(if active {
                            theme::ACCENT_AMBER
                        } else {
                            theme::BG_RAISED
                        });
                        if ui.add(btn).clicked() && !active {
                            self.project.active_pattern = idx;
                            self.engine.send(EngineCommand::UpdatePattern(
                                self.project.active_pattern().clone(),
                            ));
                        }
                    }

                    // Pattern length (16 / 32 steps)
                    let cur_steps = self.project.active_pattern().num_steps;
                    let next_steps = if cur_steps == 16 { 32 } else { 16 };
                    if ui
                        .button(format!("{cur_steps} steps"))
                        .on_hover_text("Toggle between 16-step (1 bar) and 32-step (2 bars) pattern")
                        .clicked()
                    {
                        self.project.active_pattern_mut().set_num_steps(next_steps);
                        self.engine.send(EngineCommand::UpdatePattern(
                            self.project.active_pattern().clone(),
                        ));
                    }

                    // Right-aligned Master Meter + File menu
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Open").clicked() {
                            self.load_project_dialog();
                        }
                        if ui.button("Save").clicked() {
                            self.save_project_dialog();
                        }
                        ui.separator();

                        // Master stereo meter
                        let (meter_rect, _) =
                            ui.allocate_exact_size(vec2(76.0, 18.0), Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(meter_rect, CornerRadius::same(2), theme::BG_WELL);
                        let half_h = (meter_rect.height() - 5.0) * 0.5;
                        for (row, lvl) in [self.peak_l_smooth, self.peak_r_smooth].iter().enumerate() {
                            let y = meter_rect.top() + 2.0 + row as f32 * (half_h + 1.0);
                            let w = (meter_rect.width() - 4.0) * lvl.clamp(0.0, 1.0);
                            let col = if *lvl > 0.92 {
                                theme::ACCENT_MUTE
                            } else if *lvl > 0.72 {
                                theme::ACCENT_AMBER
                            } else {
                                theme::ACCENT_PLAY
                            };
                            p.rect_filled(
                                Rect::from_min_size(pos2(meter_rect.left() + 2.0, y), vec2(w, half_h)),
                                CornerRadius::same(1),
                                col,
                            );
                        }

                        // Master Volume
                        let mut master_pct = self.project.master_volume * 100.0;
                        if ui
                            .add(
                                egui::DragValue::new(&mut master_pct)
                                    .range(0.0..=120.0)
                                    .speed(0.8)
                                    .fixed_decimals(0)
                                    .suffix("%"),
                            )
                            .on_hover_text("Master Volume")
                            .changed()
                        {
                            self.project.master_volume = master_pct / 100.0;
                            self.engine
                                .send(EngineCommand::SetMasterVolume(self.project.master_volume));
                        }
                        ui.label(egui::RichText::new("OUT").size(10.5).color(theme::TEXT_MUTED));
                    });
                });
            });
    }

    fn show_inspector_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("plugin_inspector")
            .exact_width(250.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .inner_margin(egui::Margin::same(12))
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new("PLUGIN INSPECTOR")
                        .size(11.5)
                        .strong()
                        .color(theme::TEXT_MUTED),
                );
                ui.add_space(6.0);

                let selected_idx = self
                    .project
                    .channels
                    .iter()
                    .position(|c| c.id == self.selected_channel_id);

                if let Some(idx) = selected_idx {
                    let ch = &mut self.project.channels[idx];
                    let ch_id = ch.id;
                    let plugin_id = ch.plugin_id.clone();

                    // Editable channel name
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Name").size(11.0).color(theme::TEXT_MUTED));
                        ui.text_edit_singleline(&mut ch.name);
                    });

                    // Pan slider
                    let mut pan = ch.pan;
                    if ui
                        .add(egui::Slider::new(&mut pan, -1.0..=1.0).text("Pan"))
                        .changed()
                    {
                        ch.pan = pan;
                        self.engine.send(EngineCommand::SetChannelMix {
                            channel_id: ch_id,
                            volume: ch.volume,
                            pan: ch.pan,
                            muted: ch.muted,
                            solo: ch.solo,
                        });
                    }

                    ui.separator();

                    // Plugin metadata card
                    if let Some(reg) = self.registry.find(&plugin_id) {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&reg.metadata.name)
                                    .size(13.0)
                                    .strong()
                                    .color(theme::TEXT_PRIMARY),
                            );
                            let badge = if reg.is_external { "DSPF EXT" } else { "BUILT-IN" };
                            ui.label(
                                egui::RichText::new(badge)
                                    .monospace()
                                    .size(9.5)
                                    .color(if reg.is_external {
                                        theme::ACCENT_AMBER
                                    } else {
                                        theme::TEXT_MUTED
                                    }),
                            );
                        });
                        ui.label(
                            egui::RichText::new(format!(
                                "{}  v{}",
                                reg.metadata.vendor, reg.metadata.version
                            ))
                            .size(10.5)
                            .color(theme::TEXT_MUTED),
                        );
                        ui.label(
                            egui::RichText::new(&reg.metadata.id)
                                .monospace()
                                .size(9.5)
                                .color(theme::TEXT_MUTED),
                        );
                    }

                    ui.add_space(8.0);

                    // Plugin parameters
                    if let Some(params) = self.param_cache.get(&plugin_id).cloned() {
                        egui::ScrollArea::vertical()
                            .id_salt("inspector_params")
                            .max_height(360.0)
                            .show(ui, |ui| {
                                for p in &params {
                                    let mut val = ch
                                        .get_param_value(p.id)
                                        .unwrap_or(p.default_value);
                                    ui.label(
                                        egui::RichText::new(if p.unit.is_empty() {
                                            p.name.clone()
                                        } else {
                                            format!("{} ({})", p.name, p.unit)
                                        })
                                        .size(11.0)
                                        .color(theme::TEXT_MUTED),
                                    );
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut val, p.min..=p.max)
                                                .show_value(true),
                                        )
                                        .changed()
                                    {
                                        ch.set_param_value(p.id, val);
                                        self.engine.send(EngineCommand::SetChannelParam {
                                            channel_id: ch_id,
                                            param_id: p.id,
                                            value: val,
                                        });
                                    }
                                }
                            });
                    }
                }

                // Bottom DSPF plugin host section
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "Audio: {} ({} Hz)",
                            self.engine.device_name,
                            self.engine.telemetry().sample_rate()
                        ))
                        .size(10.0)
                        .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(4.0);
                    if ui.button("Rescan plugins/ Folder").clicked() {
                        self.rescan_plugins();
                    }
                    let ext_count = self.registry.list().iter().filter(|p| p.is_external).count();
                    ui.label(
                        egui::RichText::new(format!(
                            "DSPF Host ABI v{}  |  {} external plugin(s)",
                            dspf_api::DSPF_ABI_VERSION,
                            ext_count
                        ))
                        .size(10.5)
                        .color(theme::TEXT_MUTED),
                    );
                    ui.separator();
                });
            });
    }
}

impl eframe::App for DepecheApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let is_playing = self.engine.telemetry().is_playing();
        let playhead_step = self.engine.telemetry().playhead_step();
        let (peak_l, peak_r) = self.engine.telemetry().peaks();

        // Smooth meter decay
        self.peak_l_smooth = peak_l.max(self.peak_l_smooth * 0.86);
        self.peak_r_smooth = peak_r.max(self.peak_r_smooth * 0.86);

        // Spacebar Play/Pause shortcut (when not editing a text field)
        if !ctx.wants_keyboard_input()
            && ctx.input(|i| i.key_pressed(egui::Key::Space))
        {
            self.engine.send(EngineCommand::SetPlaying(!is_playing));
        }

        // Request continuous repaints while playing or meters active
        if is_playing || self.peak_l_smooth > 0.005 || self.peak_r_smooth > 0.005 {
            ctx.request_repaint();
        }

        self.show_transport_bar(ctx, playhead_step, is_playing);
        self.show_inspector_panel(ctx);

        // Bottom status bar
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(22.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_WELL)
                    .inner_margin(egui::Margin::symmetric(12, 3))
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&self.status_message)
                            .size(10.5)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("Plugins dir: {}", self.plugins_dir.display()))
                                .monospace()
                                .size(10.0)
                                .color(theme::TEXT_MUTED),
                        );
                    });
                });
            });

        // Main central workspace: Channel Rack (top) + Piano Roll (bottom)
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_MAIN)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                let available_plugins: Vec<(String, String, bool)> = self
                    .registry
                    .list()
                    .iter()
                    .map(|p| (p.metadata.id.clone(), p.metadata.name.clone(), p.is_external))
                    .collect();

                let active_pat_idx = self
                    .project
                    .active_pattern
                    .min(self.project.patterns.len().saturating_sub(1));

                let rack_actions = show_channel_rack(
                    ui,
                    &mut self.project.channels,
                    &mut self.project.patterns[active_pat_idx],
                    self.selected_channel_id,
                    playhead_step,
                    is_playing,
                    &available_plugins,
                );
                self.handle_channel_rack_actions(rack_actions);

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                // Piano Roll for the selected channel
                if let Some(selected_ch) = self
                    .project
                    .channels
                    .iter()
                    .find(|c| c.id == self.selected_channel_id)
                    .cloned()
                {
                    let active_pat_idx = self
                        .project
                        .active_pattern
                        .min(self.project.patterns.len().saturating_sub(1));
                    let pr_actions = self.piano_roll.show(
                        ui,
                        &selected_ch,
                        &mut self.project.patterns[active_pat_idx],
                        &mut self.project.next_note_id,
                        playhead_step,
                        is_playing,
                    );
                    let mut pat_dirty = false;
                    for act in pr_actions {
                        match act {
                            PianoRollAction::PatternChanged => pat_dirty = true,
                            PianoRollAction::PreviewNoteOn(note) => {
                                self.engine.send(EngineCommand::PreviewNoteOn {
                                    channel_id: selected_ch.id,
                                    note,
                                    velocity: 0.85,
                                });
                            }
                            PianoRollAction::PreviewNoteOff(note) => {
                                self.engine.send(EngineCommand::PreviewNoteOff {
                                    channel_id: selected_ch.id,
                                    note,
                                });
                            }
                        }
                    }
                    if pat_dirty {
                        self.engine.send(EngineCommand::UpdatePattern(
                            self.project.active_pattern().clone(),
                        ));
                    }
                }
            });
    }
}

fn resolve_plugins_dir() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        let local = cwd.join("plugins");
        if local.exists() {
            return local;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            return parent.join("plugins");
        }
    }
    PathBuf::from("plugins")
}
