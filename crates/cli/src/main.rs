//! `ghostnote`: render, export, inspect and check Ghostnote projects from a terminal or a script,
//! and run an MCP server for agents. No window and no audio device are needed.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use ghostnote_cli::ops::{self, Headless, RenderOptions};
use ghostnote_cli::{mcp, output};
use serde::Serialize;

/// `println!` to the output we kept for ourselves (see [`output`]).
macro_rules! say {
    ($($arg:tt)*) => {
        // A closed pipe, as in `ghostnote info x | head -1`, is no reason to fail.
        writeln!(output::writer(), $($arg)*).unwrap_or(())
    };
}

#[derive(Parser)]
#[command(name = "ghostnote", version, about = "Render, export and check Ghostnote projects without opening the app", long_about = None)]
struct Cli {
    /// Folder with DSPF plugins and VST3/VST2 plugins.
    #[arg(long, global = true, env = "GHOSTNOTE_PLUGINS", default_value = "plugins", value_name = "DIR")]
    plugins_dir: PathBuf,
    /// Print machine-readable JSON instead of text.
    #[arg(long, global = true)]
    json: bool,
    /// No progress output.
    #[arg(short, long, global = true)]
    quiet: bool,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show what is in a project.
    Info { project: PathBuf },
    /// Check that a project loads and everything it uses can be played. Exits 1 on errors.
    Validate { project: PathBuf },
    /// Render the arrangement to a .wav or .mp3 file.
    Render {
        project: PathBuf,
        /// Output file; the extension picks the format.
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        sample_rate: Option<u32>,
        /// WAV bit depth: 16, 24 or 32 (float).
        #[arg(long)]
        bits: Option<u16>,
        /// MP3 bitrate: 128, 160, 192, 224, 256 or 320.
        #[arg(long)]
        kbps: Option<u16>,
        /// Replace the output if it exists.
        #[arg(short, long)]
        force: bool,
    },
    /// Export one WAV per mixer track, all the same length.
    Stems {
        project: PathBuf,
        /// Folder for the stems.
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        sample_rate: Option<u32>,
        #[arg(long)]
        bits: Option<u16>,
        #[arg(short, long)]
        force: bool,
    },
    /// Measure the loudness of the rendered song (LUFS, peak) without writing a file.
    Loudness {
        project: PathBuf,
        #[arg(long)]
        sample_rate: Option<u32>,
    },
    /// Export or import Standard MIDI files.
    #[command(subcommand)]
    Midi(MidiCmd),
    /// List the plugins the project needs and whether each can be downloaded.
    Plugins { project: PathBuf },
    /// Download the project's missing open-source plugins (each checked against a pinned SHA-256).
    Install {
        project: PathBuf,
        /// Plugin ids; by default every plugin that can be downloaded.
        ids: Vec<String>,
    },
    /// Run an MCP server on standard input and output, for AI agents and other MCP clients.
    Mcp,
}

#[derive(Subcommand)]
enum MidiCmd {
    /// Write the song, or one pattern, as a .mid file.
    Export {
        project: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        /// Only this pattern (1-based).
        #[arg(long)]
        pattern: Option<usize>,
        #[arg(short, long)]
        force: bool,
    },
    /// Add a .mid file to the project as a new pattern, then save the project.
    Import {
        project: PathBuf,
        file: PathBuf,
        /// Show what would be imported without changing the project.
        #[arg(long)]
        dry_run: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Err(e) = output::claim() {
        eprintln!("warning: plugins may write into this program's output: {e}");
    }
    match run(&cli) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("ghostnote: {message}");
            ExitCode::from(1)
        }
    }
}

/// Prints a progress percentage to stderr when it is a terminal and output is not quiet.
fn progress(cli: &Cli, label: &'static str) -> impl FnMut(f32) {
    let show = !cli.quiet && !cli.json && std::io::stderr().is_terminal();
    let mut last = -1i32;
    move |p: f32| {
        let pct = (p * 100.0) as i32;
        if show && pct != last {
            last = pct;
            eprint!("\r{label} {pct:>3}%");
            let _ = std::io::stderr().flush();
            if pct >= 100 {
                eprintln!();
            }
        }
    }
}

fn print_json<T: Serialize>(v: &T) {
    say!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn lufs(v: Option<f32>) -> String {
    v.map_or("silence".into(), |x| format!("{x:.1} LUFS"))
}

fn warn(cli: &Cli, warnings: &[String]) {
    if !cli.json {
        for w in warnings {
            eprintln!("warning: {w}");
        }
    }
}

fn run(cli: &Cli) -> Result<ExitCode, String> {
    let plugins = cli.plugins_dir.as_path();
    match &cli.command {
        Cmd::Info { project } => {
            let l = ops::load_project(project)?;
            let info = ops::info(&l);
            if cli.json {
                print_json(&info);
            } else {
                say!("{}  {} BPM", info.name, info.bpm);
                say!("{} channels, {} patterns, {} clips, {} automation clips", info.channels.len(), info.patterns.len(), info.clips, info.automation_clips);
                say!("song: {:.1} bars, {:.0} s", info.bars, info.seconds);
                for c in &info.channels {
                    let flags = format!("{}{}", if c.muted { " muted" } else { "" }, if c.solo { " solo" } else { "" });
                    say!("  {:>2}  {:<18} {}{}", c.id, c.name, c.plugin, flags);
                }
                warn(cli, &info.warnings);
            }
        }
        Cmd::Validate { project } => {
            let l = ops::load_project(project)?;
            let v = ops::validate(&l, &Headless::new(plugins));
            if cli.json {
                print_json(&v);
            } else if v.issues.is_empty() {
                say!("ok: nothing to fix");
            } else {
                for i in &v.issues {
                    say!("{}: {}", i.level, i.message);
                }
                say!("{}", if v.ok { "ok, with warnings" } else { "not ready to render" });
            }
            return Ok(if v.ok { ExitCode::SUCCESS } else { ExitCode::from(1) });
        }
        Cmd::Render { project, output, sample_rate, bits, kbps, force } => {
            let l = ops::load_project(project)?;
            let opts = RenderOptions::for_file(output, *sample_rate, *bits, *kbps)?;
            let s = ops::render(&l, &mut Headless::new(plugins), output, opts, *force, &mut progress(cli, "rendering"))?;
            if cli.json {
                print_json(&s);
            } else {
                say!("wrote {} ({:.1} s, {} Hz)", s.file, s.seconds, s.sample_rate);
                say!("loudness {}, peak {}", lufs(s.loudness.integrated_lufs), s.loudness.peak_dbfs.map_or("-inf dBFS".into(), |p| format!("{p:.1} dBFS")));
                warn(cli, &s.warnings);
            }
        }
        Cmd::Stems { project, output, sample_rate, bits, force } => {
            let l = ops::load_project(project)?;
            let s = ops::stems(&l, &mut Headless::new(plugins), output, sample_rate.unwrap_or(44_100), bits.unwrap_or(24), *force, &mut progress(cli, "stems"))?;
            if cli.json {
                print_json(&s);
            } else {
                say!("wrote {} stems to {} ({:.1} s each)", s.stems.len(), s.folder, s.seconds);
                for st in &s.stems {
                    say!("  {}", st.file);
                }
                warn(cli, &s.warnings);
            }
        }
        Cmd::Loudness { project, sample_rate } => {
            let l = ops::load_project(project)?;
            let (r, warnings) = ops::loudness(&l, &mut Headless::new(plugins), sample_rate.unwrap_or(44_100), &mut progress(cli, "measuring"))?;
            if cli.json {
                print_json(&serde_json::json!({ "loudness": r, "warnings": warnings }));
            } else {
                say!("integrated  {}", lufs(r.integrated_lufs));
                say!("momentary   {:.1} LUFS max", r.momentary_max_lufs);
                say!("short-term  {:.1} LUFS max", r.short_term_max_lufs);
                say!("peak        {}", r.peak_dbfs.map_or("-inf dBFS".into(), |p| format!("{p:.1} dBFS")));
                warn(cli, &warnings);
            }
        }
        Cmd::Midi(MidiCmd::Export { project, output, pattern, force }) => {
            let l = ops::load_project(project)?;
            let s = ops::midi_export(&l, output, *pattern, *force)?;
            if cli.json {
                print_json(&s);
            } else {
                say!("wrote {} ({} bytes)", s.file, s.bytes);
            }
        }
        Cmd::Midi(MidiCmd::Import { project, file, dry_run }) => {
            let mut l = ops::load_project(project)?;
            let s = ops::midi_import(&mut l, &mut Headless::new(plugins), file, !dry_run)?;
            if cli.json {
                print_json(&s);
            } else {
                say!("{} pattern {} with {} instrument(s): {}", if s.saved { "added" } else { "would add" }, s.pattern, s.channels.len(), s.channels.join(", "));
                warn(cli, &s.warnings);
            }
        }
        Cmd::Plugins { project } => {
            let l = ops::load_project(project)?;
            let needs = ops::plugin_needs(&l, &Headless::new(plugins))?;
            if cli.json {
                print_json(&needs);
            } else {
                for n in &needs {
                    let status = format!("{:?}", n.status).to_lowercase();
                    say!("{:<12} {:<34} {}", status, n.id, n.note.as_deref().unwrap_or(""));
                }
            }
            let missing = needs.iter().any(|n| n.status != ghostnote_project::resolve::Status::Installed);
            return Ok(if missing { ExitCode::from(1) } else { ExitCode::SUCCESS });
        }
        Cmd::Install { project, ids } => {
            let l = ops::load_project(project)?;
            let h = Headless::new(plugins);
            let wanted: Vec<String> = if ids.is_empty() {
                ops::plugin_needs(&l, &h)?
                    .into_iter()
                    .filter(|n| n.status == ghostnote_project::resolve::Status::Downloadable)
                    .map(|n| n.id)
                    .collect()
            } else {
                ids.clone()
            };
            if wanted.is_empty() {
                say!("nothing to download");
                return Ok(ExitCode::SUCCESS);
            }
            let show = !cli.quiet && !cli.json;
            let out = ops::plugin_install(&l, &h, &wanted, &mut |id, done, total| {
                if show && std::io::stderr().is_terminal() {
                    eprint!("\r{id}: {:.0} MB{}   ", done as f64 / 1e6, total.map_or(String::new(), |t| format!(" / {:.0} MB", t as f64 / 1e6)));
                }
            })?;
            if cli.json {
                print_json(&out);
            } else {
                for o in &out {
                    match (&o.path, &o.error) {
                        (Some(p), _) => say!("\ninstalled {} -> {p}", o.name),
                        (_, Some(e)) => say!("\nfailed {}: {e}", o.name),
                        _ => {}
                    }
                }
            }
            return Ok(if out.iter().all(|o| o.ok) { ExitCode::SUCCESS } else { ExitCode::from(1) });
        }
        Cmd::Mcp => {
            let stdin = std::io::stdin();
            mcp::serve(stdin.lock(), output::writer(), Path::new(plugins)).map_err(|e| e.to_string())?;
        }
    }
    Ok(ExitCode::SUCCESS)
}
