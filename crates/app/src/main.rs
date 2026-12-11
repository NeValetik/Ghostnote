//! Depeche Studio — Cross-platform Rust DAW with Step Sequencer, Piano Roll,
//! and DSPF open-source plugin host.

mod channel_rack;
mod piano_roll;
mod theme;
mod widgets;

use std::collections::HashMap;
use std::path::PathBuf;

use dspf_host::{ParamInfo, PluginRegistry};
use eframe::egui;
use egui::{Color32, CornerRadius, Sense, Stroke, StrokeKind, vec2};
use engine::{AudioChannelInit, AudioEngine, Channel, EngineCommand, Project};

use channel_rack::{ChannelRackAction, show_channel_rack};
use piano_roll::{PianoRollAction, PianoRollState};
use widgets::TransportIcon;

fn main() -> eframe::Result {
    env_logger::init();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Depeche Studio")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([1020.0, 660.0]),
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
        // Select Bass Synth by default so Piano Roll immediately shows a musical pattern
        let selected_channel_id = project
            .channels
            .iter()
            .find(|c| c.name.contains("Bass"))
            .or_else(|| project.channels.first())
            .map(|c| c.id)
            .unwrap_or(1);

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
                format!("Loaded {external_loaded} external DSPF plugin(s) — press Space to play")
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
                let params = inst.params().to_vec();
                self.param_cache.insert(ch.plugin_id.clone(), params);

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
                    Ok(_) => self.status_message = format!("Saved {}", path.display()),
                    Err(err) => self.status_message = format!("Save failed: {err}"),
                },
                Err(err) => self.status_message = format!("Serialize failed: {err}"),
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
                    Err(err) => self.status_message = format!("Invalid project file: {err}"),
                },
                Err(err) => self.status_message = format!("Read failed: {err}"),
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
                ChannelRackAction::SetPatternSteps(len) => {
                    self.project.active_pattern_mut().set_num_steps(len);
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
                        [self.project.channels.len() % theme::CHANNEL_PALETTE.len()];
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
            .exact_height(54.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_SURFACE)
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_HAIRLINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Brand mark
                    let (mark_rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter()
                        .circle_filled(mark_rect.center(), 4.5, theme::ACCENT_CORAL);
                    ui.label(
                        egui::RichText::new("DEPECHE")
                            .size(13.5)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new("STUDIO")
                            .size(13.5)
                            .color(theme::TEXT_DIM),
                    );

                    ui.add_space(12.0);

                    // Transport Controls Module
                    egui::Frame::new()
                        .fill(theme::BG_WELL)
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_HAIRLINE))
                        .inner_margin(egui::Margin::symmetric(4, 3))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if widgets::transport_icon_button(
                                ui,
                                if is_playing {
                                    TransportIcon::Pause
                                } else {
                                    TransportIcon::Play
                                },
                                is_playing,
                                theme::ACCENT_MINT,
                                vec2(32.0, 26.0),
                                "Play / Pause (Space)",
                            )
                            .clicked()
                            {
                                self.engine.send(EngineCommand::SetPlaying(!is_playing));
                            }

                            if widgets::transport_icon_button(
                                ui,
                                TransportIcon::Stop,
                                false,
                                theme::ACCENT_CORAL,
                                vec2(30.0, 26.0),
                                "Stop and rewind to bar 1",
                            )
                            .clicked()
                            {
                                self.engine.send(EngineCommand::Stop);
                            }

                            if widgets::transport_icon_button(
                                ui,
                                TransportIcon::Metronome,
                                self.project.metronome,
                                theme::ACCENT_AMBER,
                                vec2(30.0, 26.0),
                                "Toggle Metronome Click",
                            )
                            .clicked()
                            {
                                self.project.metronome = !self.project.metronome;
                                self.engine
                                    .send(EngineCommand::SetMetronome(self.project.metronome));
                            }
                        });

                    ui.add_space(6.0);

                    // Digital LCD Readout Module (Position + BPM + Swing)
                    egui::Frame::new()
                        .fill(theme::BG_WELL)
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_HAIRLINE))
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;

                            let step_int = playhead_step.floor() as usize;
                            let bar = step_int / 16 + 1;
                            let beat = (step_int % 16) / 4 + 1;
                            let sixteenth = (step_int % 4) + 1;

                            ui.label(
                                egui::RichText::new(format!("{bar:02}:{beat}:{sixteenth}"))
                                    .monospace()
                                    .size(14.5)
                                    .strong()
                                    .color(theme::ACCENT_CORAL),
                            );

                            ui.label(egui::RichText::new("|").color(theme::BORDER_SUBTLE));

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(
                                    egui::RichText::new("BPM")
                                        .size(10.0)
                                        .strong()
                                        .color(theme::TEXT_DIM),
                                );
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut self.project.bpm)
                                            .range(40.0..=240.0)
                                            .speed(0.4)
                                            .fixed_decimals(1),
                                    )
                                    .changed()
                                {
                                    self.engine.send(EngineCommand::SetBpm(self.project.bpm));
                                }
                            });

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(
                                    egui::RichText::new("SWING")
                                        .size(10.0)
                                        .strong()
                                        .color(theme::TEXT_DIM),
                                );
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
                            });
                        });

                    ui.add_space(6.0);

                    // Pattern Selector Capsule
                    egui::Frame::new()
                        .fill(theme::BG_WELL)
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_HAIRLINE))
                        .inner_margin(egui::Margin::symmetric(6, 3))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(
                                egui::RichText::new("PAT")
                                    .size(10.0)
                                    .strong()
                                    .color(theme::TEXT_DIM),
                            );
                            for idx in 0..self.project.patterns.len() {
                                let active = self.project.active_pattern == idx;
                                if widgets::pill_button(
                                    ui,
                                    &format!("{}", idx + 1),
                                    active,
                                    theme::ACCENT_CORAL,
                                    Color32::from_rgb(16, 18, 22),
                                    vec2(24.0, 24.0),
                                )
                                .clicked()
                                    && !active
                                {
                                    self.project.active_pattern = idx;
                                    self.engine.send(EngineCommand::UpdatePattern(
                                        self.project.active_pattern().clone(),
                                    ));
                                }
                            }
                        });

                    // Right-aligned Master Output + File buttons
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Open").clicked() {
                            self.load_project_dialog();
                        }
                        if ui.button("Save").clicked() {
                            self.save_project_dialog();
                        }

                        ui.add_space(8.0);

                        widgets::segmented_vu_meter(
                            ui,
                            self.peak_l_smooth,
                            self.peak_r_smooth,
                            104.0,
                            24.0,
                        );

                        let master_tip = format!(
                            "Master Volume: {:.0}% (double-click to reset)",
                            self.project.master_volume * 100.0
                        );
                        if widgets::rotary_knob(
                            ui,
                            &mut self.project.master_volume,
                            0.0,
                            1.25,
                            0.85,
                            28.0,
                            theme::ACCENT_MINT,
                            false,
                            &master_tip,
                        )
                        .changed()
                        {
                            self.engine
                                .send(EngineCommand::SetMasterVolume(self.project.master_volume));
                        }

                        ui.label(
                            egui::RichText::new("MASTER")
                                .size(10.0)
                                .strong()
                                .color(theme::TEXT_DIM),
                        );
                    });
                });
            });
    }

    fn show_inspector_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("plugin_inspector")
            .exact_width(276.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_SURFACE)
                    .inner_margin(egui::Margin::same(12))
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_HAIRLINE)),
            )
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new("INSTRUMENT RACK")
                        .size(11.0)
                        .strong()
                        .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(8.0);

                let selected_idx = self
                    .project
                    .channels
                    .iter()
                    .position(|c| c.id == self.selected_channel_id);

                if let Some(idx) = selected_idx {
                    let ch = &mut self.project.channels[idx];
                    let ch_id = ch.id;
                    let plugin_id = ch.plugin_id.clone();
                    let ch_color = Color32::from_rgb(ch.color[0], ch.color[1], ch.color[2]);

                    // Plugin Identity Card
                    egui::Frame::new()
                        .fill(theme::BG_ELEVATED)
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_HAIRLINE))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (dot, _) = ui.allocate_exact_size(vec2(9.0, 9.0), Sense::hover());
                                ui.painter().circle_filled(dot.center(), 4.5, ch_color);
                                ui.add(
                                    egui::TextEdit::singleline(&mut ch.name)
                                        .desired_width(140.0)
                                        .frame(false),
                                );
                            });

                            ui.add_space(4.0);

                            if let Some(reg) = self.registry.find(&plugin_id) {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(&reg.metadata.name)
                                            .size(12.0)
                                            .strong()
                                            .color(theme::TEXT_PRIMARY),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let (tag_text, tag_col) = if reg.is_external {
                                                ("DSPF EXT", theme::ACCENT_AMBER)
                                            } else {
                                                ("BUILT-IN", theme::TEXT_DIM)
                                            };
                                            let (r, _) = ui.allocate_exact_size(
                                                vec2(56.0, 16.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect(
                                                r,
                                                CornerRadius::same(3),
                                                theme::BG_WELL,
                                                Stroke::new(1.0_f32, theme::BORDER_HAIRLINE),
                                                StrokeKind::Inside,
                                            );
                                            ui.painter().text(
                                                r.center(),
                                                egui::Align2::CENTER_CENTER,
                                                tag_text,
                                                egui::FontId::monospace(8.5),
                                                tag_col,
                                            );
                                        },
                                    );
                                });
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{}  ·  v{}",
                                        reg.metadata.vendor, reg.metadata.version
                                    ))
                                    .size(10.5)
                                    .color(theme::TEXT_DIM),
                                );
                            }
                        });

                    ui.add_space(10.0);

                    // 2-Column Rotary Knob Rack for Plugin Parameters
                    if let Some(params) = self.param_cache.get(&plugin_id).cloned() {
                        ui.label(
                            egui::RichText::new("PARAMETERS")
                                .size(10.0)
                                .strong()
                                .color(theme::TEXT_DIM),
                        );
                        ui.add_space(4.0);

                        egui::ScrollArea::vertical()
                            .id_salt("inspector_params_rack")
                            .max_height((ui.available_height() - 125.0).max(160.0))
                            .show(ui, |ui| {
                                egui::Grid::new("param_knob_grid")
                                    .num_columns(2)
                                    .spacing(vec2(8.0, 8.0))
                                    .show(ui, |ui| {
                                        for (i, p) in params.iter().enumerate() {
                                            let mut val =
                                                ch.get_param_value(p.id).unwrap_or(p.default_value);

                                            egui::Frame::new()
                                                .fill(theme::BG_WELL)
                                                .corner_radius(CornerRadius::same(6))
                                                .stroke(Stroke::new(1.0_f32, theme::BORDER_HAIRLINE))
                                                .inner_margin(egui::Margin::symmetric(8, 7))
                                                .show(ui, |ui| {
                                                    ui.set_width(104.0);
                                                    ui.vertical_centered(|ui| {
                                                        ui.label(
                                                            egui::RichText::new(&p.name)
                                                                .size(10.5)
                                                                .color(theme::TEXT_SECONDARY),
                                                        );
                                                        ui.add_space(3.0);
                                                        let param_tip = format!(
                                                            "{}: {:.1} {} (drag vertically, double-click to reset)",
                                                            p.name, val, p.unit
                                                        );
                                                        if widgets::rotary_knob(
                                                            ui,
                                                            &mut val,
                                                            p.min,
                                                            p.max,
                                                            p.default_value,
                                                            38.0,
                                                            ch_color,
                                                            false,
                                                            &param_tip,
                                                        )
                                                        .changed()
                                                        {
                                                            ch.set_param_value(p.id, val);
                                                            self.engine.send(
                                                                EngineCommand::SetChannelParam {
                                                                    channel_id: ch_id,
                                                                    param_id: p.id,
                                                                    value: val,
                                                                },
                                                            );
                                                        }
                                                        ui.add_space(2.0);
                                                        let formatted = if (p.max - p.min) <= 10.0 {
                                                            format!("{val:.1} {}", p.unit)
                                                        } else {
                                                            format!("{val:.0} {}", p.unit)
                                                        };
                                                        ui.label(
                                                            egui::RichText::new(formatted.trim())
                                                                .monospace()
                                                                .size(10.0)
                                                                .color(theme::TEXT_PRIMARY),
                                                        );
                                                    });
                                                });

                                            if i % 2 == 1 {
                                                ui.end_row();
                                            }
                                        }
                                    });
                            });
                    }
                }

                // Bottom DSPF Host Info Card
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    egui::Frame::new()
                        .fill(theme::BG_WELL)
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_HAIRLINE))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let ext_count =
                                self.registry.list().iter().filter(|p| p.is_external).count();
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "DSPF HOST v{}",
                                        dspf_api::DSPF_ABI_VERSION
                                    ))
                                    .monospace()
                                    .size(10.0)
                                    .strong()
                                    .color(theme::TEXT_SECONDARY),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(format!("{ext_count} external"))
                                                .monospace()
                                                .size(10.0)
                                                .color(if ext_count > 0 {
                                                    theme::ACCENT_MINT
                                                } else {
                                                    theme::TEXT_DIM
                                                }),
                                        );
                                    },
                                );
                            });

                            ui.add_space(3.0);
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} · {} Hz",
                                    self.engine.device_name,
                                    self.engine.telemetry().sample_rate()
                                ))
                                .size(10.0)
                                .color(theme::TEXT_DIM),
                            );
                            ui.add_space(6.0);
                            if ui
                                .add_sized(
                                    vec2(ui.available_width(), 24.0),
                                    egui::Button::new("Rescan plugins/ Folder"),
                                )
                                .clicked()
                            {
                                self.rescan_plugins();
                            }
                        });
                });
            });
    }
}

impl eframe::App for DepecheApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let is_playing = self.engine.telemetry().is_playing();
        let playhead_step = self.engine.telemetry().playhead_step();
        let (peak_l, peak_r) = self.engine.telemetry().peaks();

        self.peak_l_smooth = peak_l.max(self.peak_l_smooth * 0.86);
        self.peak_r_smooth = peak_r.max(self.peak_r_smooth * 0.86);

        if !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            self.engine.send(EngineCommand::SetPlaying(!is_playing));
        }

        if is_playing || self.peak_l_smooth > 0.005 || self.peak_r_smooth > 0.005 {
            ctx.request_repaint();
        }

        self.show_transport_bar(ctx, playhead_step, is_playing);
        self.show_inspector_panel(ctx);

        // Minimal Status Bar
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(24.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_WELL)
                    .inner_margin(egui::Margin::symmetric(14, 4))
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_HAIRLINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&self.status_message)
                            .size(10.5)
                            .color(theme::TEXT_SECONDARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("plugins: {}", self.plugins_dir.display()))
                                .monospace()
                                .size(10.0)
                                .color(theme::TEXT_DIM),
                        );
                    });
                });
            });

        // Central Workspace: Channel Rack Card (top) + Piano Roll Card (bottom)
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_CANVAS)
                    .inner_margin(egui::Margin::same(10)),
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

                ui.add_space(10.0);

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
