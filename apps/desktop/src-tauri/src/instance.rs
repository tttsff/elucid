//! One Elucid at a time.
//!
//! A second start hands its request to the one that runs and ends. That also
//! makes `elucid --voice` something a desktop shortcut can be bound to.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Come to the front.
    Show,
    /// Voice mode on, or off when it is on.
    Voice,
    Project(PathBuf),
}

impl Request {
    pub fn from_args(voice: bool, project: Option<&str>) -> Self {
        match project {
            _ if voice => Self::Voice,
            Some(path) => {
                let path = PathBuf::from(path);
                Self::Project(path.canonicalize().unwrap_or(path))
            }
            None => Self::Show,
        }
    }

    fn encode(&self) -> String {
        match self {
            Self::Show => "show".to_owned(),
            Self::Voice => "voice".to_owned(),
            Self::Project(path) => format!("project {}", path.display()),
        }
    }

    fn decode(line: &str) -> Option<Self> {
        match line.trim_end_matches('\n') {
            "show" => Some(Self::Show),
            "voice" => Some(Self::Voice),
            other => other
                .strip_prefix("project ")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(Self::Project),
        }
    }
}

#[cfg(unix)]
mod socket {
    use super::Request;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    /// Only in a folder that belongs to this user alone.
    pub fn path() -> Option<PathBuf> {
        let folder = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .or_else(|| cfg!(target_os = "macos").then(std::env::temp_dir))?;
        folder.is_dir().then(|| folder.join("elucid-desktop.sock"))
    }

    pub fn hand_over(path: &Path, request: &Request) -> bool {
        let Ok(mut stream) = UnixStream::connect(path) else {
            return false;
        };
        let limit = Some(Duration::from_secs(2));
        let _ = stream.set_read_timeout(limit);
        let _ = stream.set_write_timeout(limit);
        if writeln!(stream, "{}", request.encode()).is_err() {
            return false;
        }
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).is_ok() && answer.trim() == "ok"
    }

    pub fn serve(path: &Path, handle: impl Fn(Request) + Send + 'static) -> std::io::Result<()> {
        // Nobody answered on it: it was left behind.
        let _ = std::fs::remove_file(path);
        let listener = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        std::thread::Builder::new()
            .name("elucid-instance".to_owned())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut line = String::new();
                    let mut reader = BufReader::new(&stream);
                    if reader.read_line(&mut line).is_ok()
                        && let Some(request) = Request::decode(&line)
                    {
                        let _ = writeln!(&stream, "ok");
                        handle(request);
                    }
                }
            })?;
        Ok(())
    }
}

/// True when a running Elucid took the request.
pub fn hand_over(request: &Request) -> bool {
    #[cfg(unix)]
    {
        socket::path().is_some_and(|path| socket::hand_over(&path, request))
    }
    #[cfg(not(unix))]
    {
        let _ = request;
        false
    }
}

/// Take requests from later starts.
pub fn serve(handle: impl Fn(Request) + Send + 'static) {
    #[cfg(unix)]
    if let Some(path) = socket::path()
        && let Err(error) = socket::serve(&path, handle)
    {
        eprintln!("elucid: later starts cannot reach this window: {error}");
    }
    #[cfg(not(unix))]
    drop(handle);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_survive_the_trip_and_nonsense_does_not() {
        for request in [
            Request::Show,
            Request::Voice,
            Request::Project(PathBuf::from("/home/me/my shop")),
        ] {
            assert_eq!(Request::decode(&request.encode()), Some(request));
        }
        assert_eq!(Request::decode("project relative/path"), None);
        assert_eq!(Request::decode("rm -rf"), None);
        assert_eq!(Request::from_args(true, None), Request::Voice);
        assert_eq!(Request::from_args(false, None), Request::Show);
    }

    #[cfg(unix)]
    #[test]
    fn a_second_start_reaches_the_first() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("elucid.sock");
        assert!(
            !socket::hand_over(&path, &Request::Voice),
            "nobody is there"
        );
        let (sender, receiver) = std::sync::mpsc::channel();
        socket::serve(&path, move |request| {
            let _ = sender.send(request);
        })
        .unwrap();
        assert!(socket::hand_over(&path, &Request::Voice));
        assert_eq!(
            receiver
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap(),
            Request::Voice
        );
    }
}
