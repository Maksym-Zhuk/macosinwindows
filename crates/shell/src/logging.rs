//! Logs go to `%LOCALAPPDATA%\macosinwindows\logs\shell.log`: an installed
//! shell has no console. A debug build writes to the console too.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::writer::{BoxMakeWriter, MakeWriterExt as _};

/// A log this large is set aside when the shell starts.
const LIMIT: u64 = 1024 * 1024;

fn directory() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join(r"macosinwindows\logs"))
}

/// Opens the log for appending, keeping one earlier one once it has grown.
fn open(directory: &Path, limit: u64) -> io::Result<File> {
    fs::create_dir_all(directory)?;
    let path = directory.join("shell.log");
    if fs::metadata(&path).is_ok_and(|found| found.len() > limit) {
        fs::rename(&path, directory.join("shell.old.log"))?;
    }
    OpenOptions::new().create(true).append(true).open(path)
}

pub fn init() {
    let filter = || EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let file = directory().map(|directory| open(&directory, LIMIT));
    let writer = match file {
        Some(Ok(file)) if cfg!(debug_assertions) => {
            BoxMakeWriter::new(Mutex::new(file).and(io::stderr))
        }
        Some(Ok(file)) => BoxMakeWriter::new(Mutex::new(file)),
        _ => BoxMakeWriter::new(io::stderr),
    };
    tracing_subscriber::fmt()
        .with_env_filter(filter())
        .with_ansi(false)
        .with_writer(writer)
        .init();

    // A panic is otherwise only printed, which without a console is nowhere.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("{info}");
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    #[test]
    fn a_full_log_is_set_aside() {
        let directory = std::env::temp_dir().join(format!("shell-log-{}", std::process::id()));
        open(&directory, 4)
            .unwrap()
            .write_all(b"first run")
            .unwrap();
        open(&directory, 4).unwrap().write_all(b"next").unwrap();
        let read = |name: &str| fs::read_to_string(directory.join(name)).unwrap();
        assert_eq!(read("shell.old.log"), "first run");
        assert_eq!(read("shell.log"), "next");
        fs::remove_dir_all(&directory).unwrap();
    }
}
