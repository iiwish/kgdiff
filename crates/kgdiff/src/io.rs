//! **Experimental.** This module may change in a minor release: the embedding interface of the
//! `kgdiff` crate still has the shape of its JavaScript origin, and no external host uses it yet.
//! It joins the semver promise once the Python bindings have used it
//! (see `docs/versioning.md`, "Experimental APIs").
//!
//! Everything the CLI needs from the outside world, behind a trait so that
//! [`crate::cli::run`] runs in memory in tests (captured streams, in-memory files, a fixed clock,
//! injected viewer bundles) and for real in the binary ([`crate::system::SystemIo`]).
//!
//! The CLI resolves path arguments against [`CliIo::cwd`]
//! ([`crate::paths::resolve`]) before it hands them to the file system methods, which get
//! absolute paths only.

use std::borrow::Cow;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The CLI's lexical path operations and report URLs require UTF-8.
pub(crate) fn path_str(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path is not valid UTF-8"))
}

/// Environment variables.
pub trait Env {
    /// The variable's value, `None` when it is not set.
    fn var(&self, name: &str) -> Option<String>;
}

/// What overwrite checks and size limits need to know about an existing file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileStat {
    /// Device and inode (volume and file index on Windows): equal for the same file under any
    /// name (case variant, link).
    pub dev: u64,
    /// Device and inode: equal for the same file under any name.
    pub ino: u64,
    /// The size in bytes.
    pub size: u64,
    /// Last modification time, when available.
    pub modified: Option<SystemTime>,
}

impl FileStat {
    /// The device, inode and size of a file.
    pub fn new(dev: u64, ino: u64, size: u64) -> FileStat {
        FileStat {
            dev,
            ino,
            size,
            modified: None,
        }
    }
}

/// The viewer bundles an HTML report inlines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ViewerBundle {
    /// The standalone `<kgdiff-viewer>` element.
    Main,
    /// The compute add-on that lays the diff out in the browser.
    Compute,
}

/// Why stdin could not be read.
#[derive(Debug)]
pub enum StdinError {
    /// More than the size limit.
    TooLarge,
    /// Reading failed.
    Io(io::Error),
}

/// A viewer bundle this process does not have: the CLI reports it as a `viewer-missing` error.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ViewerMissing {
    /// What is missing and why.
    pub message: String,
    /// What to do about it, when known.
    pub hint: Option<String>,
}

impl ViewerMissing {
    /// A missing bundle, with what to do about it when known.
    pub fn new(message: impl Into<String>, hint: Option<String>) -> ViewerMissing {
        ViewerMissing {
            message: message.into(),
            hint,
        }
    }
}

/// The CLI's view of the process and the file system.
///
/// A host may implement it. Methods added to it later come with a default implementation, so
/// that an implementation keeps compiling (docs/versioning.md).
pub trait CliIo: Env {
    /// Writes text to stdout.
    fn write_stdout(&mut self, text: &str);
    /// Writes text to stderr.
    fn write_stderr(&mut self, text: &str);
    /// All of stdin; [`StdinError::TooLarge`] beyond `max_bytes`.
    ///
    /// # Errors
    ///
    /// [`StdinError::TooLarge`] beyond `max_bytes`, or [`StdinError::Io`] when reading fails.
    fn read_stdin(&mut self, max_bytes: u64) -> Result<Vec<u8>, StdinError>;
    /// The next line of stdin without its `\n` (and a `\r` before it), `None` at the end of
    /// stdin: how `kgdiff mcp` reads its messages. A line longer than `max_bytes` is read to its
    /// end and dropped, and gives [`StdinError::TooLarge`]. The default implementation reads
    /// nothing: it gives an [`io::ErrorKind::Unsupported`] error.
    ///
    /// # Errors
    ///
    /// [`StdinError::TooLarge`] for a line beyond `max_bytes`, or [`StdinError::Io`] when
    /// reading fails.
    fn read_stdin_line(&mut self, max_bytes: u64) -> Result<Option<Vec<u8>>, StdinError> {
        let _ = max_bytes;
        Err(StdinError::Io(io::Error::new(
            io::ErrorKind::Unsupported,
            "this host does not read stdin line by line",
        )))
    }
    /// A whole file.
    ///
    /// # Errors
    ///
    /// An I/O error when the file cannot be read.
    fn read_file(&mut self, path: &Path) -> io::Result<Vec<u8>>;
    /// Creates or replaces a file atomically: a temporary file in the same directory renamed
    /// over `path` (readers never see a half-written file; a link at `path` is replaced, not
    /// written through). An existing `path` that is neither a regular file nor a directory
    /// (`/dev/null`, a FIFO) is written in place.
    ///
    /// # Errors
    ///
    /// An I/O error when the file cannot be written.
    fn write_file(&mut self, path: &Path, data: &[u8]) -> io::Result<()>;
    /// Stat following links; `None` when nothing exists at `path` (or a component is not a
    /// directory).
    ///
    /// # Errors
    ///
    /// An I/O error other than the file not existing.
    fn stat(&mut self, path: &Path) -> io::Result<Option<FileStat>>;
    /// True only for a null device that discards writes. Hosts without one refuse all
    /// duplicate output paths, even if an ordinary file is named `NUL` or `/dev/null`.
    fn is_null_device(&self, _path: &Path) -> bool {
        false
    }
    /// The canonical absolute path (links resolved); an error when `path` does not exist.
    ///
    /// # Errors
    ///
    /// An I/O error when `path` does not exist or cannot be resolved.
    fn realpath(&mut self, path: &Path) -> io::Result<PathBuf>;
    /// The directory relative paths are resolved against.
    fn cwd(&self) -> PathBuf;
    /// Whether stdout is a terminal.
    fn is_tty(&self) -> bool;
    /// Whether stderr is a terminal (colours of errors and notices).
    fn stderr_is_tty(&self) -> bool;
    /// Whether stdin is a terminal (nothing piped in).
    fn stdin_is_tty(&self) -> bool;
    /// The terminal width of stdout, when known.
    fn columns(&self) -> Option<usize>;
    /// The platform, for bug reports (`darwin arm64, …`); `None` names only the version.
    fn runtime(&self) -> Option<String>;
    /// The current time for the `generatedAt` of reports.
    ///
    /// # Errors
    ///
    /// An I/O error when the clock cannot be read.
    fn now(&mut self) -> io::Result<SystemTime>;
    /// A fresh private directory, for reports opened with `--open` and no `-o`.
    ///
    /// # Errors
    ///
    /// An I/O error when the directory cannot be created.
    fn make_temp_dir(&mut self) -> io::Result<PathBuf>;
    /// Opens a file with the platform's default application (the browser, for HTML).
    ///
    /// # Errors
    ///
    /// An I/O error when the file cannot be opened.
    fn open_file(&mut self, path: &Path) -> io::Result<()>;
    /// The source of a viewer bundle, or a `viewer-missing` error.
    ///
    /// # Errors
    ///
    /// [`ViewerMissing`] when this process does not have the bundle.
    fn viewer_bundle(&mut self, part: ViewerBundle) -> Result<Cow<'static, str>, ViewerMissing>;
}
