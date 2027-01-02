//! Where a server lives, and the checks made before anything is started.

use crate::McpError;
use http::{HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use url::{Host, Url};

const MAX_ARGS: usize = 64;
const MAX_FIELD_BYTES: usize = 8 * 1024;

/// The part of a server the user sees and approves. Secrets are kept apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Transport {
    /// A program on this computer that speaks MCP on its standard streams.
    Stdio { command: String, args: Vec<String> },
    /// A server reached over Streamable HTTP.
    Http { url: String },
}

/// A named secret: an environment variable for a local server, an HTTP header
/// for a remote one.
#[derive(Clone)]
pub struct Secret {
    pub name: String,
    pub value: String,
}

impl Transport {
    pub fn validate(&self) -> Result<(), McpError> {
        match self {
            Self::Stdio { command, args } => {
                if command.trim().is_empty() {
                    return Err(invalid("enter the program that starts the server"));
                }
                if args.len() > MAX_ARGS {
                    return Err(invalid(format!("use at most {MAX_ARGS} arguments")));
                }
                if std::iter::once(command)
                    .chain(args)
                    .any(|text| text.len() > MAX_FIELD_BYTES || text.contains('\0'))
                {
                    return Err(invalid("the command or an argument is not valid"));
                }
                Ok(())
            }
            Self::Http { url } => parse_url(url).map(|_| ()),
        }
    }

    pub fn validate_secret_name(&self, name: &str) -> Result<(), McpError> {
        match self {
            Self::Stdio { .. } => {
                let mut characters = name.chars();
                let valid = characters
                    .next()
                    .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
                    && characters.all(|next| next.is_ascii_alphanumeric() || next == '_')
                    && name.len() <= 128;
                if valid {
                    Ok(())
                } else {
                    Err(invalid(format!(
                        "{name:?} is not a valid environment variable name"
                    )))
                }
            }
            Self::Http { .. } => header_name(name).map(|_| ()),
        }
    }

    pub fn validate_secret_value(&self, name: &str, value: &str) -> Result<(), McpError> {
        let valid = value.len() <= MAX_FIELD_BYTES
            && match self {
                Self::Stdio { .. } => !value.contains('\0'),
                Self::Http { .. } => HeaderValue::from_str(value).is_ok(),
            };
        if valid {
            Ok(())
        } else {
            Err(invalid(format!("the value for {name} is not valid")))
        }
    }
}

fn invalid(message: impl Into<String>) -> McpError {
    McpError::Invalid(message.into())
}

/// Headers can carry credentials, so plain HTTP is only for this computer.
pub(crate) fn parse_url(raw: &str) -> Result<Url, McpError> {
    let raw = raw.trim();
    if raw.len() > MAX_FIELD_BYTES {
        return Err(invalid("the server URL is too long"));
    }
    let url = Url::parse(raw)
        .map_err(|error| invalid(format!("the server URL is not valid: {error}")))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid(
            "put credentials in a header, not in the server URL",
        ));
    }
    let loopback = match url.host() {
        Some(Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => return Err(invalid("the server URL needs a host")),
    };
    match url.scheme() {
        "https" => Ok(url),
        "http" if loopback => Ok(url),
        "http" => Err(invalid(
            "remote servers need https; http works only for localhost",
        )),
        _ => Err(invalid("the server URL must start with https://")),
    }
}

pub(crate) fn header_name(raw: &str) -> Result<HeaderName, McpError> {
    let name = HeaderName::from_bytes(raw.as_bytes())
        .map_err(|_| invalid(format!("{raw:?} is not a valid header name")))?;
    let text = name.as_str();
    let reserved = text.starts_with("mcp-")
        || matches!(
            text,
            "accept"
                | "connection"
                | "content-length"
                | "content-type"
                | "host"
                | "last-event-id"
                | "transfer-encoding"
                | "upgrade"
        );
    if reserved {
        return Err(invalid(format!("the header {raw} is set by Elucid")));
    }
    Ok(name)
}

/// The program to start. Only absolute paths and names on PATH are accepted: a
/// relative path would depend on the working directory.
pub(crate) fn resolve_program(command: &str) -> Result<PathBuf, McpError> {
    let command = command.trim();
    let path = match command.strip_prefix("~/") {
        Some(rest) => home()
            .ok_or_else(|| invalid("the home folder is unknown"))?
            .join(rest),
        None => PathBuf::from(command),
    };
    if path.is_absolute() {
        return if is_executable(&path) {
            Ok(path)
        } else {
            Err(McpError::Start(format!(
                "{} was not found or cannot be run",
                path.display()
            )))
        };
    }
    if path.components().count() > 1 {
        return Err(invalid(
            "use a program name on PATH or a full path, not a relative path",
        ));
    }
    std::env::split_paths(&search_path())
        .filter(|directory| directory.is_absolute())
        .flat_map(|directory| {
            program_names(command)
                .into_iter()
                .map(move |name| directory.join(name))
        })
        .find(|candidate| is_executable(candidate))
        .ok_or_else(|| {
            McpError::Start(format!(
                "{command} was not found on PATH. Install it or enter its full path"
            ))
        })
}

fn program_names(command: &str) -> Vec<String> {
    if cfg!(windows) && Path::new(command).extension().is_none() {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|extension| format!("{command}.{extension}"))
            .collect()
    } else {
        vec![command.to_owned()]
    }
}

/// PATH plus the usual install folders: an app started from a desktop icon
/// often gets a PATH without Homebrew, npm or uv.
fn search_path() -> OsString {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let current = match engine_env::clean_value(&inherited) {
        engine_env::Cleanup::Keep => inherited,
        engine_env::Cleanup::Remove => OsString::new(),
        engine_env::Cleanup::Set(cleaned) => cleaned,
    };
    let mut directories = std::env::split_paths(&current).collect::<Vec<_>>();
    if cfg!(unix) {
        let extra = [
            Some(PathBuf::from("/opt/homebrew/bin")),
            Some(PathBuf::from("/usr/local/bin")),
            home().map(|home| home.join(".local/bin")),
        ];
        for directory in extra.into_iter().flatten() {
            if !directories.contains(&directory) && directory.is_dir() {
                directories.push(directory);
            }
        }
    }
    std::env::join_paths(directories).unwrap_or(current)
}

/// Variables a local server inherits. Everything else, such as API keys in the
/// environment Elucid was started from, stays out.
const INHERITED: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "TZ",
    "TMPDIR",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "USERPROFILE",
    "USERNAME",
    "HOMEDRIVE",
    "HOMEPATH",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "COMSPEC",
    "PATHEXT",
    "PROCESSOR_ARCHITECTURE",
    "TEMP",
    "TMP",
];

pub(crate) fn base_environment() -> Vec<(OsString, OsString)> {
    INHERITED
        .iter()
        .filter_map(|name| std::env::var_os(name).map(|value| (OsString::from(name), value)))
        .chain([("PATH".into(), search_path())])
        .collect()
}

/// Servers start in the home folder. Starting in the open project would let
/// its files decide what runs, for example through `node_modules/.bin`.
pub(crate) fn working_directory() -> PathBuf {
    home()
        .filter(|home| home.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

fn home() -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_need_https_except_on_this_computer() {
        assert!(parse_url("https://mcp.example.com/mcp").is_ok());
        assert!(parse_url("http://127.0.0.1:8080/mcp").is_ok());
        assert!(parse_url("http://localhost:8080").is_ok());
        assert!(parse_url("http://[::1]:8080").is_ok());
        assert!(parse_url("http://mcp.example.com").is_err());
        assert!(parse_url("http://localhost.example.com").is_err());
        assert!(parse_url("https://user:pass@example.com").is_err());
        assert!(parse_url("file:///etc/passwd").is_err());
    }

    #[test]
    fn secret_names_follow_the_transport() {
        let stdio = Transport::Stdio {
            command: "npx".to_owned(),
            args: vec![],
        };
        let http = Transport::Http {
            url: "https://example.com".to_owned(),
        };
        assert!(stdio.validate_secret_name("API_KEY").is_ok());
        assert!(stdio.validate_secret_name("API-KEY").is_err());
        assert!(stdio.validate_secret_name("1KEY").is_err());
        assert!(http.validate_secret_name("Authorization").is_ok());
        assert!(http.validate_secret_name("Mcp-Session-Id").is_err());
        assert!(http.validate_secret_name("Host").is_err());
        assert!(
            http.validate_secret_value("Authorization", "a\nb: c")
                .is_err()
        );
    }

    #[test]
    fn relative_and_missing_programs_are_refused() {
        assert!(matches!(
            resolve_program("./server"),
            Err(McpError::Invalid(_))
        ));
        assert!(matches!(
            resolve_program("bin/server"),
            Err(McpError::Invalid(_))
        ));
        assert!(matches!(
            resolve_program("elucid-no-such-program"),
            Err(McpError::Start(_))
        ));
    }

    #[test]
    fn unrelated_variables_are_not_inherited() {
        let names = base_environment()
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>();
        assert!(names.contains(&OsString::from("PATH")));
        assert!(!names.iter().any(|name| name == "CARGO_MANIFEST_DIR"));
    }
}
