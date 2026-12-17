use std::path::PathBuf;

/// Everything that can go wrong reading or writing a project folder.
#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path}: invalid JSON: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("{path}: invalid TOML: {message}")]
    Toml { path: PathBuf, message: String },
    #[error("{} is not a Ghostnote project folder (no ghostnote.toml)", .0.display())]
    NotAProject(PathBuf),
    #[error("this project uses format {found}, but this version of Ghostnote only understands format {supported} and older; update Ghostnote")]
    UnsupportedFormat { found: u32, supported: u32 },
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, ProjectError>;

pub(crate) fn io_at(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> ProjectError {
    let path = path.into();
    move |source| ProjectError::Io { path, source }
}
