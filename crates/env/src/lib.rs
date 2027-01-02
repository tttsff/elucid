//! Keep the AppImage runtime's environment out of child processes.
//!
//! An AppImage's `AppRun` exports variables such as `LD_LIBRARY_PATH`, `PATH`,
//! `PYTHONHOME` and `PYTHONPATH` pointing inside the mount (and sometimes the
//! `/tmp/.mount_*` directory itself disappears on the next update). System
//! tools that Elucid starts (tesseract, grim, ffmpeg, python3, git, shells in
//! terminals, ...) must use the system libraries and Python instead: the
//! libraries bundled for the app can collide with the system's (for example
//! tesseract's libtiff against a bundled libjpeg) and the mount has no Python
//! standard library.
//!
//! The process environment cannot be changed safely in a multithreaded
//! program, so the cleanup is applied to each child `Command` right before it
//! is started.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

/// What should happen to an inherited environment variable for a child.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cleanup {
    /// Keep the inherited value unchanged.
    Keep,
    /// Remove the variable from the child's environment.
    Remove,
    /// Replace the value in the child's environment.
    Set(OsString),
}

/// Compute how one environment value should change when it points into the
/// AppImage mount at `appdir`.
///
/// AppImage variables are either single paths (`PYTHONHOME`) or `PATH`-style
/// lists (`LD_LIBRARY_PATH`, `PATH`, `XDG_DATA_DIRS`). Entries that start with
/// `appdir` are dropped; the rest stay.
pub fn cleaned_value(appdir: &Path, value: &OsStr) -> Cleanup {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        let bytes = value.as_bytes();
        let mut kept: Vec<&[u8]> = Vec::new();
        let mut removed = false;
        for entry in bytes.split(|byte| *byte == b':') {
            let path = Path::new(OsStr::from_bytes(entry));
            if path.starts_with(appdir) {
                removed = true;
            } else {
                kept.push(entry);
            }
        }
        if !removed {
            return Cleanup::Keep;
        }
        if kept.is_empty() {
            return Cleanup::Remove;
        }
        let mut joined = Vec::new();
        for (index, entry) in kept.iter().enumerate() {
            if index > 0 {
                joined.push(b':');
            }
            joined.extend_from_slice(entry);
        }
        Cleanup::Set(OsString::from_vec(joined))
    }
    #[cfg(not(unix))]
    {
        let _ = (appdir, value);
        Cleanup::Keep
    }
}

/// Apply the AppImage cleanup to one inherited value.
pub fn clean_value(value: &OsStr) -> Cleanup {
    match std::env::var_os("APPDIR") {
        Some(appdir) => cleaned_value(PathBuf::from(appdir).as_path(), value),
        None => Cleanup::Keep,
    }
}

/// Environment changes a child process needs when Elucid runs from an AppImage.
/// Returns `(name, Some(value))` to set and `(name, None)` to remove.
pub fn appimage_cleanup() -> Vec<(OsString, Option<OsString>)> {
    let Some(appdir) = std::env::var_os("APPDIR") else {
        return Vec::new();
    };
    cleanup_for(std::env::vars_os(), PathBuf::from(appdir).as_path())
}

fn cleanup_for<I>(vars: I, appdir: &Path) -> Vec<(OsString, Option<OsString>)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    let mut changes = Vec::new();
    for (name, value) in vars {
        match cleaned_value(appdir, &value) {
            Cleanup::Keep => {}
            Cleanup::Remove => changes.push((name, None)),
            Cleanup::Set(cleaned) => changes.push((name, Some(cleaned))),
        }
    }
    changes
}

/// Apply the AppImage cleanup to a child command.
pub fn sanitize(command: &mut Command) {
    for (name, value) in appimage_cleanup() {
        match value {
            Some(value) => {
                command.env(name, value);
            }
            None => {
                command.env_remove(name);
            }
        }
    }
}

/// A `Command` that runs with the system environment even inside an AppImage.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    sanitize(&mut command);
    command
}

#[cfg(test)]
mod tests {
    use super::{Cleanup, cleaned_value, cleanup_for};
    use std::ffi::{OsStr, OsString};
    use std::path::Path;

    const APPDIR: &str = "/tmp/.mount_ElucidXXXX";

    #[test]
    fn single_paths_into_the_mount_are_removed() {
        let appdir = Path::new(APPDIR);
        assert_eq!(
            cleaned_value(appdir, OsStr::new("/tmp/.mount_ElucidXXXX/usr/")),
            Cleanup::Remove
        );
        assert_eq!(
            cleaned_value(
                appdir,
                OsStr::new("/tmp/.mount_ElucidXXXX/usr/share/pyshared/")
            ),
            Cleanup::Remove
        );
        assert_eq!(
            cleaned_value(appdir, OsStr::new("/usr/lib/python3.14")),
            Cleanup::Keep
        );
        assert_eq!(
            cleaned_value(appdir, OsStr::new("/tmp/elsewhere")),
            Cleanup::Keep
        );
    }

    #[test]
    fn path_lists_keep_only_system_entries() {
        let appdir = Path::new(APPDIR);
        assert_eq!(
            cleaned_value(
                appdir,
                OsStr::new("/tmp/.mount_ElucidXXXX/usr/bin/:/usr/bin:/bin")
            ),
            Cleanup::Set(OsString::from("/usr/bin:/bin"))
        );
        assert_eq!(
            cleaned_value(
                appdir,
                OsStr::new("/tmp/.mount_ElucidXXXX/usr/lib:/usr/lib:/lib")
            ),
            Cleanup::Set(OsString::from("/usr/lib:/lib"))
        );
        assert_eq!(
            cleaned_value(appdir, OsStr::new("/tmp/.mount_ElucidXXXX/usr/lib")),
            Cleanup::Remove
        );
        assert_eq!(
            cleaned_value(appdir, OsStr::new("/usr/bin:/bin")),
            Cleanup::Keep
        );
    }

    #[test]
    fn cleanup_only_touches_variables_that_point_into_the_mount() {
        let changes = cleanup_for(
            vec![
                (
                    OsString::from("PATH"),
                    OsString::from("/tmp/.mount_ElucidXXXX/usr/bin:/usr/bin"),
                ),
                (
                    OsString::from("PYTHONHOME"),
                    OsString::from("/tmp/.mount_ElucidXXXX/usr/"),
                ),
                (OsString::from("HOME"), OsString::from("/home/elam")),
            ],
            Path::new(APPDIR),
        );
        assert_eq!(
            changes,
            vec![
                (OsString::from("PATH"), Some(OsString::from("/usr/bin"))),
                (OsString::from("PYTHONHOME"), None),
            ]
        );
    }
}
