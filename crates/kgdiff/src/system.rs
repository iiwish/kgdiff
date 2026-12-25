//! **Experimental.** This module may change in a minor release: the embedding interface of the
//! `kgdiff` crate still has the shape of its JavaScript origin, and no external host uses it yet.
//! It joins the semver promise once the Python bindings have used it
//! (see `docs/versioning.md`, "Experimental APIs").
//!
//! The real [`CliIo`]: the process's streams and environment, the file system,
//! the platform's opener and the viewer bundles compiled into kgdiff.

use std::borrow::Cow;
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use kgdiff_report::{MISSING_VIEWER_HINT, embedded_viewer};

use crate::errors::system_error_code;
use crate::io::{CliIo, Env, FileStat, StdinError, ViewerBundle, ViewerMissing, path_str};

/// The process as kgdiff sees it.
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct SystemIo;

impl Env for SystemIo {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var_os(name).map(|v| v.to_string_lossy().into_owned())
    }
}

fn write_all(mut out: impl Write, text: &str) {
    let result = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    // `kgdiff … | head` closes the pipe early: stop quietly, as other command-line tools do.
    if result
        .as_ref()
        .is_err_and(|e| e.kind() == io::ErrorKind::BrokenPipe)
    {
        std::process::exit(0);
    }
}

/// One line of `input` for [`CliIo::read_stdin_line`]: at most `max_bytes` kept, the rest of a
/// longer line read and dropped.
pub(crate) fn read_line(
    input: &mut impl BufRead,
    max_bytes: u64,
) -> Result<Option<Vec<u8>>, StdinError> {
    let mut line = Vec::new();
    let mut too_large = false;
    loop {
        let chunk = input.fill_buf().map_err(StdinError::Io)?;
        if chunk.is_empty() {
            break;
        }
        let (take, done) = match chunk.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (chunk.len(), false),
        };
        if !too_large {
            line.extend_from_slice(&chunk[..take]);
            if u64::try_from(line.len()).unwrap_or(u64::MAX) > max_bytes.saturating_add(2) {
                too_large = true;
                line.clear();
            }
        }
        input.consume(take);
        if done {
            break;
        }
    }
    if too_large {
        return Err(StdinError::TooLarge);
    }
    if line.is_empty() {
        return Ok(None);
    }
    if line.last() == Some(&b'\n') {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    }
    Ok(Some(line))
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Hex digits from the operating system's randomness (`RandomState` keys) and a counter.
fn random_hex(digits: usize) -> String {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let value = RandomState::new().hash_one((n, now, std::process::id()));
    let text = format!("{value:016x}");
    text[..digits.min(16)].to_owned()
}

/// Letters and digits, as `mkdtemp` picks them.
fn random_name(len: usize) -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut value = RandomState::new().hash_one((n, std::process::id()));
    (0..len)
        .map(|_| {
            let c = CHARS[usize::try_from(value % 62).unwrap_or(0)];
            value /= 62;
            char::from(c)
        })
        .collect()
}

/// Whether `path` (links followed) is something other than a regular file or a directory: a
/// character device such as `/dev/null`, a FIFO, a socket. Renaming over one is refused or
/// would replace the device node, so it is written in place.
fn is_special_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| !m.is_file() && !m.is_dir()) || is_windows_device(path)
}

/// Whether `path` is a device or a pipe on Windows (`NUL`, `CON`, `\\.\pipe\…`). Windows
/// refuses to say more about one: `fs::metadata` fails with "Incorrect function" and
/// `fs::canonicalize` with "The parameter is incorrect", though it opens and takes what is
/// written. A device has such a name in every directory (`C:\out\NUL` is `NUL`).
#[cfg(windows)]
fn is_windows_device(path: &Path) -> bool {
    winapi_util::Handle::from_path_any(path)
        .and_then(|handle| winapi_util::file::typ(&handle))
        .is_ok_and(|kind| kind.is_char() || kind.is_pipe())
}

#[cfg(not(windows))]
fn is_windows_device(_path: &Path) -> bool {
    false
}

/// What [`CliIo::stat`] says of a Windows device, which has no volume, index or size: an
/// identity no file has, the same for one name however its path is written.
fn windows_device_stat(path: &Path) -> FileStat {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.file_name()
        .unwrap_or_default()
        .to_ascii_uppercase()
        .hash(&mut hasher);
    FileStat {
        dev: u64::MAX,
        ino: hasher.finish(),
        size: 0,
        modified: None,
    }
}

/// Atomic replace: write `.<name>.<random>.tmp` next to `path` (created exclusively), copy the
/// permissions of the file it replaces, then rename it over `path`; the temporary file is
/// removed on failure. A `path` that exists and is not a regular file or a directory
/// (`/dev/null`, a FIFO) is opened and written directly instead.
fn write_file_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if is_special_file(path) {
        let mut file = fs::OpenOptions::new().write(true).open(path)?;
        return file.write_all(data).and_then(|()| file.flush());
    }
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}.tmp", random_hex(12)));
    let temp = path.with_file_name(name);
    let attempt = || -> io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o666);
        let mut file = options.open(&temp)?;
        file.write_all(data)?;
        drop(file);
        if let Ok(existing) = fs::metadata(path) {
            fs::set_permissions(&temp, existing.permissions())?;
        }
        fs::rename(&temp, path)
    };
    attempt().inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

#[cfg(unix)]
fn identity(path: &Path, metadata: &fs::Metadata) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let _ = path;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn identity(path: &Path, _metadata: &fs::Metadata) -> io::Result<(u64, u64)> {
    let handle = winapi_util::Handle::from_path_any(path)?;
    let info = winapi_util::file::information(&handle)?;
    Ok((info.volume_serial_number(), info.file_index()))
}

#[cfg(not(any(unix, windows)))]
fn identity(_path: &Path, _metadata: &fs::Metadata) -> io::Result<(u64, u64)> {
    Ok((0, 0))
}

/// `canonicalize` without Windows' `\\?\` prefix, as `realpath` writes paths.
fn display_path(path: PathBuf) -> PathBuf {
    if cfg!(windows)
        && let Some(text) = path.to_str()
    {
        if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{unc}").into();
        }
        if let Some(local) = text.strip_prefix(r"\\?\") {
            return local.into();
        }
    }
    path
}

/// Keep the DLL entry point fixed. Pass a single file URI so even a path with
/// spaces, commas or literal %NAME% needs no quoting or shell expansion.
fn windows_open_command(system_root: &Path, path: &str) -> io::Result<Command> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "invalid Windows report path");
    let path = path.replace('\\', "/");
    let (mut uri, rest) = if let Some(unc) = path.strip_prefix("//") {
        let (host, share) = unc.split_once('/').ok_or_else(invalid)?;
        if matches!(host, "" | "." | "..") || share.is_empty() || share.starts_with('/') {
            return Err(invalid());
        }
        (String::from("file://"), unc)
    } else if let [drive, b':', b'/', ..] = path.as_bytes()
        && drive.is_ascii_alphabetic()
    {
        (format!("file:///{}:/", char::from(*drive)), &path[3..])
    } else {
        return Err(invalid());
    };
    for byte in rest.bytes() {
        match byte {
            0..=31 | b'<' | b'>' | b':' | b'"' | b'|' | b'?' | b'*' => return Err(invalid()),
            b'/' | b'-' | b'.' | b'_' | b'~' | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' => {
                uri.push(char::from(byte));
            }
            _ => {
                use std::fmt::Write as _;
                write!(uri, "%{byte:02X}").expect("writing to a string cannot fail");
            }
        }
    }
    let mut command = Command::new(system_root.join("System32").join("rundll32.exe"));
    command.arg("url.dll,FileProtocolHandler").arg(uri);
    Ok(command)
}

/// The command that opens a file with the default application.
fn open_command(path: &str) -> io::Result<Command> {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot")
            .filter(|root| Path::new(root).is_absolute())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "missing Windows system root")
            })?;
        return windows_open_command(Path::new(&root), path);
    }
    let mut command = Command::new(if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    });
    command.arg(path);
    Ok(command)
}

impl CliIo for SystemIo {
    fn write_stdout(&mut self, text: &str) {
        write_all(io::stdout().lock(), text);
    }

    fn write_stderr(&mut self, text: &str) {
        write_all(io::stderr().lock(), text);
    }

    fn read_stdin_line(&mut self, max_bytes: u64) -> Result<Option<Vec<u8>>, StdinError> {
        read_line(&mut io::stdin().lock(), max_bytes)
    }

    fn read_stdin(&mut self, max_bytes: u64) -> Result<Vec<u8>, StdinError> {
        let mut data = Vec::new();
        io::stdin()
            .lock()
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut data)
            .map_err(StdinError::Io)?;
        if u64::try_from(data.len()).unwrap_or(u64::MAX) > max_bytes {
            return Err(StdinError::TooLarge);
        }
        Ok(data)
    }

    fn read_file(&mut self, path: &Path) -> io::Result<Vec<u8>> {
        // Windows refuses to open a directory as a file: name it as Node does.
        if cfg!(windows) && fs::metadata(path).is_ok_and(|m| m.is_dir()) {
            return Err(io::Error::from(io::ErrorKind::IsADirectory));
        }
        fs::read(path)
    }

    fn write_file(&mut self, path: &Path, data: &[u8]) -> io::Result<()> {
        write_file_atomic(path, data)
    }

    fn stat(&mut self, path: &Path) -> io::Result<Option<FileStat>> {
        match fs::metadata(path) {
            Ok(metadata) => {
                let (dev, ino) = identity(path, &metadata)?;
                Ok(Some(FileStat {
                    dev,
                    ino,
                    size: metadata.len(),
                    modified: metadata.modified().ok(),
                }))
            }
            Err(error) if matches!(system_error_code(&error), Some("ENOENT" | "ENOTDIR")) => {
                Ok(None)
            }
            Err(_) if is_windows_device(path) => Ok(Some(windows_device_stat(path))),
            Err(error) => Err(error),
        }
    }

    #[cfg(unix)]
    fn is_null_device(&self, path: &Path) -> bool {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        fs::metadata(path).is_ok_and(|file| {
            file.file_type().is_char_device()
                && fs::metadata("/dev/null").is_ok_and(|null| {
                    null.file_type().is_char_device() && file.rdev() == null.rdev()
                })
        })
    }

    #[cfg(windows)]
    fn is_null_device(&self, path: &Path) -> bool {
        path.file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("NUL"))
            && winapi_util::Handle::from_path_any(path)
                .and_then(|handle| winapi_util::file::typ(&handle))
                .is_ok_and(|kind| kind.is_char())
    }

    fn realpath(&mut self, path: &Path) -> io::Result<PathBuf> {
        match fs::canonicalize(path) {
            Err(_) if is_windows_device(path) => Ok(path.to_owned()),
            other => other.map(display_path),
        }
    }

    fn cwd(&self) -> PathBuf {
        std::env::current_dir()
            .map(display_path)
            .unwrap_or_else(|_| ".".into())
    }

    fn is_tty(&self) -> bool {
        io::stdout().is_terminal()
    }

    fn stderr_is_tty(&self) -> bool {
        io::stderr().is_terminal()
    }

    fn stdin_is_tty(&self) -> bool {
        io::stdin().is_terminal()
    }

    fn columns(&self) -> Option<usize> {
        if !self.is_tty() {
            return None;
        }
        terminal_size::terminal_size_of(io::stdout()).map(|(w, _)| usize::from(w.0))
    }

    fn runtime(&self) -> Option<String> {
        let platform = match std::env::consts::OS {
            "macos" => "darwin",
            "windows" => "win32",
            other => other,
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            "x86" => "ia32",
            other => other,
        };
        Some(format!("{platform} {arch}, native"))
    }

    fn now(&mut self) -> io::Result<SystemTime> {
        Ok(SystemTime::now())
    }

    fn make_temp_dir(&mut self) -> io::Result<PathBuf> {
        let base = display_path(std::env::temp_dir());
        loop {
            let dir = base.join(format!("kgdiff-{}", random_name(6)));
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            match builder.create(&dir) {
                Ok(()) => return Ok(dir),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn open_file(&mut self, path: &Path) -> io::Result<()> {
        let mut command = open_command(path_str(path)?)?;
        let program = command.get_program().to_string_lossy().into_owned();
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match command.spawn() {
            Ok(_) => Ok(()),
            // `spawn xdg-open ENOENT`, as Node reports it.
            Err(error) => {
                let code = system_error_code(&error).unwrap_or("UNKNOWN");
                Err(io::Error::new(
                    error.kind(),
                    format!("spawn {program} {code}"),
                ))
            }
        }
    }

    fn viewer_bundle(&mut self, part: ViewerBundle) -> Result<Cow<'static, str>, ViewerMissing> {
        let (what, specifier) = match part {
            ViewerBundle::Main => ("standalone viewer bundle", "@kgdiff/viewer/standalone"),
            ViewerBundle::Compute => ("viewer compute add-on", "@kgdiff/viewer/standalone/compute"),
        };
        let source = embedded_viewer().and_then(|b| match part {
            ViewerBundle::Main => Some(b.main),
            ViewerBundle::Compute => b.compute,
        });
        source.map(Cow::Borrowed).ok_or_else(|| {
            ViewerMissing::new(format!("The HTML report needs the {what} ({specifier}), which this kgdiff was built without."), Some(MISSING_VIEWER_HINT.to_owned()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_opener_passes_one_literal_file_uri() {
        let root = Path::new(r"C:\Windows");
        for (path, uri) in [
            (
                r"C:\reports\-%TEMP% & #1,图.html",
                "file:///C:/reports/-%25TEMP%25%20%26%20%231%2C%E5%9B%BE.html",
            ),
            (r"\\server\share\%20.html", "file://server/share/%2520.html"),
            ("D:/-report.html", "file:///D:/-report.html"),
        ] {
            let command = windows_open_command(root, path).unwrap();
            assert_eq!(
                command.get_program(),
                root.join("System32").join("rundll32.exe")
            );
            assert!(command.get_args().eq(["url.dll,FileProtocolHandler", uri]));
        }
    }

    #[test]
    fn windows_opener_rejects_invalid_paths_and_switches() {
        let root = Path::new(r"C:\Windows");
        for path in [
            r#"C:\reports\a"b.html"#,
            r"C:\reports\a|b.html",
            "C:\\a\nb.html",
            "/select,report.html",
            "-report.html",
            "C:report.html",
            r"\\.\pipe\report",
            "https://example.org/report.html",
        ] {
            assert_eq!(
                windows_open_command(root, path).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{path}"
            );
        }
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn opener_rejects_non_utf8_paths() {
        #[cfg(unix)]
        let path = {
            use std::os::unix::ffi::OsStrExt;
            PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/\xff.html"))
        };
        #[cfg(windows)]
        let path = {
            use std::os::windows::ffi::OsStringExt;
            PathBuf::from(std::ffi::OsString::from_wide(&[67, 58, 92, 0xd800]))
        };
        assert_eq!(
            SystemIo.open_file(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}
