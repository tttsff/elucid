use crate::git_trust::{GitTrustError, GitTrustStore};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const GIT_TIMEOUT: Duration = Duration::from_secs(10);
pub const GIT_STATUS_LIMIT: usize = 5_000;
pub const GIT_DIFF_LIMIT: usize = 512 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Git trust error: {0}")]
    Trust(#[from] GitTrustError),
    #[error("Git is not trusted for this project")]
    NotTrusted,
    #[error("Git top-level mismatch")]
    TopLevelMismatch,
    #[error("Git command failed ({code}): {stderr}")]
    Command { code: i32, stderr: String },
    #[error("Git output exceeds {0}")]
    OutputTooLarge(&'static str),
    #[error("Git timed out")]
    Timeout,
    #[error("invalid Git path: {0}")]
    InvalidPath(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

pub struct GitService {
    trust: GitTrustStore,
    executable: PathBuf,
    empty_config: PathBuf,
}

impl GitService {
    pub fn new(
        trust: GitTrustStore,
        executable: impl Into<PathBuf>,
        empty_config: impl Into<PathBuf>,
    ) -> Self {
        Self {
            trust,
            executable: executable.into(),
            empty_config: empty_config.into(),
        }
    }

    pub fn status(&self, project_root: &Path) -> Result<GitCommandOutput, GitError> {
        let output =
            self.run_trusted(project_root, status_args(project_root, &self.empty_config)?)?;
        ensure_success(&output)?;
        if output.stdout.lines().count() > GIT_STATUS_LIMIT {
            return Err(GitError::OutputTooLarge("5,000 status entries"));
        }
        Ok(output)
    }

    pub fn diff(
        &self,
        project_root: &Path,
        path: &str,
        cached: bool,
    ) -> Result<GitCommandOutput, GitError> {
        validate_relative(path)?;
        let mut args = diff_args(project_root, "3", &self.empty_config)?;
        if cached {
            args.push("--cached".to_owned());
        }
        args.push("--".to_owned());
        args.push(path.to_owned());
        let output = self.run_trusted(project_root, args)?;
        ensure_success(&output)?;
        Ok(output)
    }

    pub fn gutter(&self, project_root: &Path, path: &str) -> Result<GitCommandOutput, GitError> {
        validate_relative(path)?;
        let head = self.run_trusted(
            project_root,
            common_args(project_root, &self.empty_config)?
                .into_iter()
                .chain([
                    "rev-parse".to_owned(),
                    "--verify".to_owned(),
                    "HEAD".to_owned(),
                ])
                .collect(),
        )?;
        if head.code != 0 {
            return Ok(GitCommandOutput {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
            });
        }
        let mut args = diff_args(project_root, "0", &self.empty_config)?;
        args.push("HEAD".to_owned());
        args.push("--".to_owned());
        args.push(path.to_owned());
        let output = self.run_trusted(project_root, args)?;
        ensure_success(&output)?;
        Ok(output)
    }

    fn run_trusted(
        &self,
        project_root: &Path,
        args: Vec<String>,
    ) -> Result<GitCommandOutput, GitError> {
        if !self.trust.is_trusted(project_root, &self.executable)? {
            return Err(GitError::NotTrusted);
        }
        let top = self.run_raw(
            project_root,
            common_args(project_root, &self.empty_config)?
                .into_iter()
                .chain(["rev-parse".to_owned(), "--show-toplevel".to_owned()])
                .collect(),
        )?;
        ensure_success(&top)?;
        let reported = PathBuf::from(top.stdout.trim());
        let expected = project_root.canonicalize()?;
        let reported = reported.canonicalize().unwrap_or(reported);
        if reported != expected {
            return Err(GitError::TopLevelMismatch);
        }
        self.run_raw(project_root, args)
    }

    fn run_raw(
        &self,
        project_root: &Path,
        args: Vec<String>,
    ) -> Result<GitCommandOutput, GitError> {
        let mut command = Command::new(&self.executable);
        command
            .args(args)
            .current_dir(project_root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C")
            .env("LC_ALL", "C")
            .env("HOME", &self.empty_config)
            .env("XDG_CONFIG_HOME", &self.empty_config)
            .env("XDG_CACHE_HOME", &self.empty_config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_CEILING_DIRECTORIES", project_root)
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_PAGER", "cat")
            .env("GIT_EXTERNAL_DIFF", "")
            .env("GIT_DIFF_OPTS", "")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_CONFIG_COUNT", "0")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn()?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| GitError::Io(std::io::Error::other("missing Git stdout")))?;
        let mut stderr = child
            .stderr
            .take()
            .ok_or_else(|| GitError::Io(std::io::Error::other("missing Git stderr")))?;
        let out_reader = thread::spawn(move || read_capped(&mut stdout, GIT_DIFF_LIMIT));
        let err_reader = thread::spawn(move || read_capped(&mut stderr, 64 * 1024));
        let deadline = Instant::now() + GIT_TIMEOUT;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                kill_child(&mut child)?;
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err(GitError::Timeout);
            }
            thread::sleep(Duration::from_millis(10));
        };
        let (stdout, out_truncated) = out_reader
            .join()
            .map_err(|_| GitError::Io(std::io::Error::other("Git stdout reader failed")))??;
        let (stderr, err_truncated) = err_reader
            .join()
            .map_err(|_| GitError::Io(std::io::Error::other("Git stderr reader failed")))??;
        if out_truncated || err_truncated {
            return Err(GitError::OutputTooLarge("Git output bound"));
        }
        Ok(GitCommandOutput {
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
            code: status.code().unwrap_or(-1),
        })
    }
}

fn status_args(project_root: &Path, empty_config: &Path) -> Result<Vec<String>, GitError> {
    Ok(common_args(project_root, empty_config)?
        .into_iter()
        .chain([
            "status".to_owned(),
            "--porcelain=v2".to_owned(),
            "--branch".to_owned(),
            "-z".to_owned(),
            "--untracked-files=normal".to_owned(),
            "--ignore-submodules=all".to_owned(),
        ])
        .collect())
}

fn diff_args(
    project_root: &Path,
    unified: &str,
    empty_config: &Path,
) -> Result<Vec<String>, GitError> {
    Ok(common_args(project_root, empty_config)?
        .into_iter()
        .chain([
            "diff".to_owned(),
            "--no-ext-diff".to_owned(),
            "--no-textconv".to_owned(),
            "--no-color".to_owned(),
            format!("--unified={unified}"),
            "--ignore-submodules=all".to_owned(),
        ])
        .collect())
}

fn common_args(project_root: &Path, empty_config: &Path) -> Result<Vec<String>, GitError> {
    if !project_root.is_absolute() {
        return Err(GitError::InvalidPath(
            "project root must be absolute".into(),
        ));
    }
    Ok(vec![
        "-C".to_owned(),
        project_root.to_string_lossy().into_owned(),
        "--no-pager".to_owned(),
        "--no-optional-locks".to_owned(),
        "-c".to_owned(),
        "core.fsmonitor=false".to_owned(),
        "-c".to_owned(),
        "core.untrackedCache=false".to_owned(),
        "-c".to_owned(),
        format!("core.hooksPath={}", empty_config.display()),
    ])
}

pub(crate) fn validate_relative(path: &str) -> Result<(), GitError> {
    if path.is_empty()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains('\\')
        || path.contains('\0')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(GitError::InvalidPath(path.to_owned()));
    }
    Ok(())
}

fn ensure_success(output: &GitCommandOutput) -> Result<(), GitError> {
    if output.code == 0 {
        Ok(())
    } else {
        Err(GitError::Command {
            code: output.code,
            stderr: output.stderr.clone(),
        })
    }
}

pub(crate) fn read_capped(
    reader: &mut impl Read,
    limit: usize,
) -> std::io::Result<(Vec<u8>, bool)> {
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 8192];
    let mut truncated = false;
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        if bytes.len() + count > limit {
            truncated = true;
            let remaining = limit.saturating_sub(bytes.len());
            bytes.extend_from_slice(&buffer[..remaining]);
        } else {
            bytes.extend_from_slice(&buffer[..count]);
        }
    }
    Ok((bytes, truncated))
}

#[cfg(unix)]
pub(crate) fn kill_child(child: &mut std::process::Child) -> std::io::Result<()> {
    let _ = nix::sys::signal::killpg(
        nix::unistd::Pid::from_raw(child.id() as i32),
        nix::sys::signal::Signal::SIGKILL,
    );
    child.kill()
}

#[cfg(not(unix))]
pub(crate) fn kill_child(child: &mut std::process::Child) -> std::io::Result<()> {
    child.kill()
}
