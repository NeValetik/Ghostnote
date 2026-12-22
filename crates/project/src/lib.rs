//! Ghostnote projects on disk.
//!
//! * [`document`] is the project format: one `.gnote` file holding the song, its samples and its
//!   version history (see `docs/PROJECT_FORMAT.md`).
//! * [`folder`] serializes a [`engine::Project`] as a set of small, deterministic files. It is what a
//!   `.gnote` file stores, and it also reads the folder projects older versions of Ghostnote made.

pub mod document;
pub mod error;
pub mod files;
pub mod folder;
pub mod install;
pub mod registry;
pub mod resolve;
pub mod states;

pub use document::Document;
pub use error::{ProjectError, Result};
pub use states::{SavedState, StateOwner};
pub use folder::{LoadReport, SaveReport, is_project_dir, load, save};
