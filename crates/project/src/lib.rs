//! Git-native project folders for Ghostnote.
//!
//! * [`folder`] saves and loads a [`engine::Project`] as a folder of small, deterministic files
//!   (see `docs/GIT_NATIVE.md` for the layout).
//! * [`git`] wraps the system `git` for status, checkpoints, history, branches and restoring.
//! * [`ignore`] writes the `.gitignore` and `.gitattributes` every project gets.

pub mod document;
pub mod error;
pub mod files;
pub mod folder;
pub mod git;
pub mod ignore;
pub mod install;
pub mod launcher;
pub mod registry;
pub mod resolve;

pub use document::Document;
pub use error::{ProjectError, Result};
pub use folder::{LoadReport, SaveReport, is_project_dir, load, save};
pub use launcher::{LAUNCHER_EXT, ensure_launcher, is_launcher, project_dir_for};
