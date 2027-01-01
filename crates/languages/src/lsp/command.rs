use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LspCommandError {
    #[error("command line is empty")]
    Empty,
    #[error("unterminated {0:?} quote in command line")]
    UnterminatedQuote(char),
    #[error("command line ends with an escape character")]
    TrailingEscape,
    #[error("shell operator {0:?} is not allowed; quote it to pass it literally")]
    Operator(char),
    #[error("language server command path must be absolute: {0}")]
    RelativePath(String),
    #[error("language server command not found: {0}")]
    NotFound(String),
    #[error("language server command is not executable: {0}")]
    NotExecutable(PathBuf),
    #[error("language server command is inside the project: {0}")]
    RepositoryBinary(PathBuf),
    #[error("could not resolve the project root: {0}")]
    ProjectRoot(PathBuf),
}

/// Parse a shell-free command line.
///
/// Whitespace separates argv items. Single and double quotes group text, and a
/// backslash escapes the next character. There is no variable expansion,
/// globbing, redirection or command chaining. Unquoted shell control operators
/// are rejected; quoting or escaping one passes it as a literal argument.
pub fn parse_command_line(raw: &str) -> Result<Vec<String>, LspCommandError> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = raw.chars();

    while let Some(character) = chars.next() {
        if let Some(active_quote) = quote {
            if character == active_quote {
                quote = None;
            } else if character == '\\' && active_quote == '"' {
                let Some(escaped) = chars.next() else {
                    return Err(LspCommandError::TrailingEscape);
                };
                token.push(escaped);
            } else {
                token.push(character);
            }
            continue;
        }
        if character == '\\' {
            let Some(escaped) = chars.next() else {
                return Err(LspCommandError::TrailingEscape);
            };
            token.push(escaped);
            in_token = true;
            continue;
        }
        if character == '\'' || character == '"' {
            quote = Some(character);
            in_token = true;
            continue;
        }
        if character.is_whitespace() {
            if in_token {
                tokens.push(std::mem::take(&mut token));
                in_token = false;
            }
            continue;
        }
        if is_shell_operator(character) {
            return Err(LspCommandError::Operator(character));
        }
        token.push(character);
        in_token = true;
    }

    if let Some(active_quote) = quote {
        return Err(LspCommandError::UnterminatedQuote(active_quote));
    }
    if in_token {
        tokens.push(token);
    }
    if tokens.first().is_none_or(String::is_empty) {
        return Err(LspCommandError::Empty);
    }
    Ok(tokens)
}

fn is_shell_operator(character: char) -> bool {
    matches!(character, '|' | '&' | ';' | '<' | '>' | '`')
}

/// Resolve a command name to an executable outside the project.
///
/// A bare name is looked up in `PATH` (or the supplied test path). A command
/// containing a path separator must be absolute. Project-local candidates are
/// always rejected; a multi-entry `PATH` search skips them and may continue to
/// a safe candidate.
pub fn resolve_program(
    program: &str,
    project_root: Option<&Path>,
    path_env: Option<&OsStr>,
) -> Result<PathBuf, LspCommandError> {
    let canonical_root = project_root
        .map(|root| {
            root.canonicalize()
                .map_err(|_| LspCommandError::ProjectRoot(root.to_path_buf()))
        })
        .transpose()?;
    let command_path = Path::new(program);

    if program.is_empty() {
        return Err(LspCommandError::NotFound(String::new()));
    }
    if command_path.is_absolute() {
        return resolve_absolute(command_path, canonical_root.as_deref());
    }
    if program.contains(std::path::MAIN_SEPARATOR) {
        return Err(LspCommandError::RelativePath(program.to_owned()));
    }

    let raw_path = path_env
        .map(OsStr::to_os_string)
        .or_else(|| std::env::var_os("PATH"))
        .ok_or_else(|| LspCommandError::NotFound(program.to_owned()))?;
    let mut non_executable = None;
    let mut repository_candidate = None;

    for directory in std::env::split_paths(&raw_path) {
        if !directory.is_absolute() {
            continue;
        }
        let candidate = directory.join(program);
        let Ok(metadata) = std::fs::metadata(&candidate) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        if !is_executable(&metadata) {
            non_executable.get_or_insert_with(|| candidate.clone());
            continue;
        }
        let Ok(canonical) = candidate.canonicalize() else {
            continue;
        };
        if is_project_path(canonical_root.as_deref(), &candidate, &canonical) {
            repository_candidate.get_or_insert(canonical);
            continue;
        }
        return Ok(canonical);
    }

    if let Some(repository) = repository_candidate {
        return Err(LspCommandError::RepositoryBinary(repository));
    }
    if let Some(non_executable) = non_executable {
        return Err(LspCommandError::NotExecutable(non_executable));
    }
    Err(LspCommandError::NotFound(program.to_owned()))
}

fn resolve_absolute(
    command: &Path,
    canonical_root: Option<&Path>,
) -> Result<PathBuf, LspCommandError> {
    let metadata = std::fs::metadata(command)
        .map_err(|_| LspCommandError::NotFound(command.to_string_lossy().into_owned()))?;
    if !metadata.is_file() || !is_executable(&metadata) {
        return Err(LspCommandError::NotExecutable(command.to_path_buf()));
    }
    let canonical = command
        .canonicalize()
        .map_err(|_| LspCommandError::NotFound(command.to_string_lossy().into_owned()))?;
    if is_project_path(canonical_root, command, &canonical) {
        return Err(LspCommandError::RepositoryBinary(canonical));
    }
    Ok(canonical)
}

fn is_project_path(canonical_root: Option<&Path>, candidate: &Path, canonical: &Path) -> bool {
    canonical_root.is_some_and(|root| candidate.starts_with(root) || canonical.starts_with(root))
}

/// Build a child `PATH` that cannot resolve an executable from the project.
///
/// Relative/empty entries and entries already inside the project are removed,
/// as are entries that resolve inside the project through a symlink. Keeping
/// the remaining directories makes `/usr/bin/env node`-style launchers unable
/// to pick up a repository-supplied interpreter.
pub(crate) fn sanitized_path(project_root: &Path, path_env: Option<&OsStr>) -> OsString {
    let root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    let raw = path_env
        .map(OsStr::to_os_string)
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_default();
    let mut kept: Vec<PathBuf> = Vec::new();
    for directory in std::env::split_paths(&raw) {
        if !directory.is_absolute() {
            continue;
        }
        if directory.starts_with(&root) {
            continue;
        }
        let Ok(canonical) = directory.canonicalize() else {
            continue;
        };
        if canonical.starts_with(&root) || kept.contains(&canonical) {
            continue;
        }
        kept.push(canonical);
    }
    std::env::join_paths(kept).unwrap_or_default()
}

fn is_executable(metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use tempfile::tempdir;

    fn executable(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, b"#!/bin/sh\nexit 0\n").unwrap();
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn parses_whitespace_quotes_and_escapes() {
        assert_eq!(
            parse_command_line("server --stdio").unwrap(),
            ["server", "--stdio"]
        );
        assert_eq!(
            parse_command_line("'/tmp/server with spaces' --arg").unwrap(),
            ["/tmp/server with spaces", "--arg"]
        );
        assert_eq!(
            parse_command_line("server \"two words\"").unwrap(),
            ["server", "two words"]
        );
        assert_eq!(
            parse_command_line("server\\ name --stdio").unwrap(),
            ["server name", "--stdio"]
        );
        assert_eq!(
            parse_command_line("server $HOME").unwrap(),
            ["server", "$HOME"]
        );
        assert_eq!(parse_command_line("server '|'").unwrap(), ["server", "|"]);
    }

    #[test]
    fn rejects_empty_and_malformed_command_lines() {
        assert!(matches!(
            parse_command_line("   "),
            Err(LspCommandError::Empty)
        ));
        assert!(matches!(
            parse_command_line("server 'open"),
            Err(LspCommandError::UnterminatedQuote('\''))
        ));
        assert!(matches!(
            parse_command_line("server \"open"),
            Err(LspCommandError::UnterminatedQuote('"'))
        ));
        assert!(matches!(
            parse_command_line("server \\"),
            Err(LspCommandError::TrailingEscape)
        ));
        assert!(matches!(
            parse_command_line("server | cat"),
            Err(LspCommandError::Operator('|'))
        ));
    }

    #[test]
    fn resolves_path_commands_and_rejects_relative_commands() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(&root).unwrap();
        let safe_bin = dir.path().join("tools");
        let safe = safe_bin.join("fake-server");
        executable(&safe);

        let path_env = safe_bin.as_os_str().to_owned();
        let resolved = resolve_program("fake-server", Some(&root), Some(&path_env)).unwrap();
        assert_eq!(resolved, safe.canonicalize().unwrap());
        assert!(matches!(
            resolve_program("bin/fake-server", Some(&root), Some(&path_env)),
            Err(LspCommandError::RelativePath(_))
        ));
        assert!(matches!(
            resolve_program("definitely-missing-server", Some(&root), Some(&path_env)),
            Err(LspCommandError::NotFound(_))
        ));
    }

    #[test]
    fn rejects_a_command_inside_the_project() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        let local = root.join("bin/fake-server");
        executable(&local);
        let path_env = root.join("bin").as_os_str().to_owned();

        assert!(matches!(
            resolve_program(
                &local.to_string_lossy(),
                Some(&root),
                Some(std::ffi::OsStr::new(""))
            ),
            Err(LspCommandError::RepositoryBinary(_))
        ));
        assert!(matches!(
            resolve_program("fake-server", Some(&root), Some(&path_env)),
            Err(LspCommandError::RepositoryBinary(_))
        ));
    }

    #[test]
    fn skips_a_project_candidate_in_path_when_a_safe_candidate_follows() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        let project_bin = root.join("bin");
        let safe_bin = dir.path().join("tools");
        executable(&project_bin.join("fake-server"));
        let safe = safe_bin.join("fake-server");
        executable(&safe);
        let path_env =
            std::env::join_paths([project_bin.as_os_str(), safe_bin.as_os_str()]).unwrap();

        let resolved = resolve_program("fake-server", Some(&root), Some(&path_env)).unwrap();
        assert_eq!(resolved, safe.canonicalize().unwrap());
    }

    #[test]
    fn rejects_non_executable_and_missing_absolute_commands() {
        let dir = tempdir().unwrap();
        let safe = dir.path().join("not-executable");
        fs::write(&safe, b"#!/bin/sh\nexit 0\n").unwrap();

        assert!(matches!(
            resolve_program(&safe.to_string_lossy(), None, None),
            Err(LspCommandError::NotExecutable(_))
        ));
        assert!(matches!(
            resolve_program(&dir.path().join("missing").to_string_lossy(), None, None),
            Err(LspCommandError::NotFound(_))
        ));
    }
    #[test]
    fn rejects_project_local_symlinks_even_when_the_target_is_outside() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let outside = dir.path().join("tools/fake-server");
        executable(&outside);
        let local_bin = root.join("bin");
        fs::create_dir_all(&local_bin).unwrap();
        let link = local_bin.join("fake-server");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let path_env = local_bin.as_os_str().to_owned();

        assert!(matches!(
            resolve_program("fake-server", Some(&root), Some(&path_env)),
            Err(LspCommandError::RepositoryBinary(_))
        ));
        assert!(matches!(
            resolve_program(
                &link.to_string_lossy(),
                Some(&root),
                Some(std::ffi::OsStr::new(""))
            ),
            Err(LspCommandError::RepositoryBinary(_))
        ));
        let safe_bin = dir.path().join("safe/bin");
        let safe = safe_bin.join("fake-server");
        executable(&safe);
        let path_env = std::env::join_paths([local_bin.as_os_str(), safe_bin.as_os_str()]).unwrap();
        assert_eq!(
            resolve_program("fake-server", Some(&root), Some(&path_env)).unwrap(),
            safe.canonicalize().unwrap()
        );
    }

    #[test]
    fn sanitized_path_removes_empty_relative_and_project_entries() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        let project_bin = root.join("bin");
        let safe_bin = dir.path().join("tools");
        fs::create_dir_all(&project_bin).unwrap();
        fs::create_dir_all(&safe_bin).unwrap();
        let raw = std::env::join_paths([
            OsStr::new(""),
            OsStr::new("relative"),
            project_bin.as_os_str(),
            safe_bin.as_os_str(),
        ])
        .unwrap();
        let sanitized = sanitized_path(&root, Some(&raw));
        assert_eq!(
            std::env::split_paths(&sanitized).collect::<Vec<_>>(),
            vec![safe_bin.canonicalize().unwrap()]
        );

        let symlinked_root = dir.path().join("project-link");
        std::os::unix::fs::symlink(&root, &symlinked_root).unwrap();
        let raw = std::env::join_paths([symlinked_root.join("bin").as_os_str()]).unwrap();
        assert_eq!(sanitized_path(&root, Some(&raw)).as_os_str(), "");
    }
}
