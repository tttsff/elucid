//! Staging and committing, kept apart from the read-only adapter in `git.rs`.
//!
//! The surface is deliberately small: stage or unstage paths, stage or unstage
//! one hunk, and commit what is staged. Only plumbing commands write, because
//! they never open an editor, sign, collect garbage or run commit hooks.
//! Every write carries the token of the index the user was looking at and is
//! refused when the repository has moved on since.

use crate::git::{GitError, kill_child, read_capped, validate_relative};
use crate::git_trust::{GitTrustRecord, GitTrustStore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

const WRITE_TIMEOUT: Duration = Duration::from_secs(60);
const OUTPUT_LIMIT: usize = 64 * 1024 * 1024;
const MESSAGE_LIMIT: usize = 64 * 1024;
const PATH_LIMIT: usize = 5_000;

/// Hooks the write commands could otherwise trigger.
const COMMIT_HOOKS: [&str; 6] = [
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "reference-transaction",
    "post-index-change",
];

const OPERATIONS: [(&str, &str); 7] = [
    ("MERGE_HEAD", "merge"),
    ("CHERRY_PICK_HEAD", "cherry-pick"),
    ("REVERT_HEAD", "revert"),
    ("rebase-merge", "rebase"),
    ("rebase-apply", "rebase"),
    ("sequencer", "cherry-pick or revert"),
    ("SQUASH_MSG", "squash merge"),
];

#[derive(Debug, thiserror::Error)]
pub enum GitWriteError {
    #[error(transparent)]
    Git(#[from] GitError),
    #[error("Staging and commits are not turned on for this project.")]
    NotAllowed,
    #[error(
        "The staged changes or branch changed outside this view, so nothing was done. Review the refreshed list and try again."
    )]
    Stale,
    #[error(
        "This part no longer matches the file, so nothing was staged. Refresh and try again, or use the whole file."
    )]
    HunkChanged,
    #[error("Another Git process is using this repository. Try again when it has finished.")]
    Busy,
    #[error("{0}")]
    Refused(String),
}

impl From<std::io::Error> for GitWriteError {
    fn from(error: std::io::Error) -> Self {
        Self::Git(GitError::Io(error))
    }
}

fn refused(message: impl Into<String>) -> GitWriteError {
    GitWriteError::Refused(message.into())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GitIdentity {
    pub name: Option<String>,
    pub email: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStagedEntry {
    pub path: String,
    pub original_path: Option<String>,
    /// Git's single-letter status: A, M, D, R or T.
    pub status: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitWriteState {
    /// False until the user turns writing on; every other field is then empty.
    pub allowed: bool,
    pub token: String,
    /// `None` when HEAD is detached.
    pub branch: Option<String>,
    pub staged: Vec<GitStagedEntry>,
    pub conflicts: usize,
    /// An unfinished merge, rebase or similar that blocks committing here.
    pub operation: Option<String>,
    pub identity: GitIdentity,
    /// Hooks this project has that a commit made here does not run.
    pub skipped_hooks: Vec<String>,
    /// The user's Git configuration asks for signed commits; these are not.
    pub signing_skipped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitResult {
    pub oid: String,
    pub branch: Option<String>,
}

/// Where the user's own Git configuration is found.
#[derive(Debug, Clone, Default)]
pub struct GitUserHome {
    pub home: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
}

impl GitUserHome {
    pub fn from_env() -> Self {
        Self {
            home: std::env::var_os("HOME").map(PathBuf::from),
            xdg_config_home: std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
        }
    }
}

pub struct GitWriteService {
    read_trust: GitTrustStore,
    write_trust: GitTrustStore,
    executable: PathBuf,
    empty_config: PathBuf,
    user_home: GitUserHome,
    write_lock: Mutex<()>,
}

struct Output {
    stdout: Vec<u8>,
    stderr: String,
    code: i32,
}

impl Output {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

#[derive(Default)]
struct Snapshot {
    token: String,
    /// Full ref name, or `None` when HEAD is detached.
    reference: Option<String>,
    head: Option<String>,
    conflicts: BTreeSet<String>,
    oid_len: usize,
}

/// Values taken from the user's effective Git configuration. They are read as
/// plain data; nothing in this set names a program that Git would run.
#[derive(Default)]
struct UserConfig {
    values: BTreeMap<String, String>,
    hooks: BTreeMap<String, Vec<String>>,
}

enum Environment {
    /// No user or system configuration, and every hook turned off.
    Locked,
    /// The user's configuration is visible. Only for `git config` and
    /// `git rev-parse`, which read it without running anything.
    ReadUserConfig,
}

impl GitWriteService {
    pub fn new(
        app_data: &Path,
        executable: impl Into<PathBuf>,
        empty_config: impl Into<PathBuf>,
        user_home: GitUserHome,
    ) -> Self {
        Self {
            read_trust: GitTrustStore::new(app_data),
            write_trust: GitTrustStore::for_writes(app_data),
            executable: executable.into(),
            empty_config: empty_config.into(),
            user_home,
            write_lock: Mutex::new(()),
        }
    }

    pub fn grant(&self, root: &Path) -> Result<GitTrustRecord, GitWriteError> {
        if !self.read_allowed(root)? {
            return Err(GitError::NotTrusted.into());
        }
        let preview = self
            .write_trust
            .preview(root, &self.executable)
            .map_err(GitError::from)?;
        Ok(self.write_trust.grant(&preview).map_err(GitError::from)?)
    }

    pub fn revoke(&self, root: &Path) -> Result<bool, GitWriteError> {
        Ok(self.write_trust.revoke(root).map_err(GitError::from)?)
    }

    pub fn state(&self, root: &Path) -> Result<GitWriteState, GitWriteError> {
        if !self.allowed(root)? {
            return Ok(GitWriteState::default());
        }
        self.verify_top_level(root)?;
        let snapshot = self.snapshot(root)?;
        let staged = self.staged(root, &snapshot)?;
        if self.snapshot(root)?.token != snapshot.token {
            return Err(GitWriteError::Stale);
        }
        let config = self.user_config(root)?;
        Ok(GitWriteState {
            allowed: true,
            branch: snapshot.branch(),
            staged,
            conflicts: snapshot.conflicts.len(),
            operation: self.operation(root)?,
            identity: config.identity(),
            skipped_hooks: self.project_hooks(root, &config)?,
            signing_skipped: config.flag("commit.gpgsign"),
            token: snapshot.token,
        })
    }

    pub fn stage(&self, root: &Path, token: &str, paths: &[String]) -> Result<(), GitWriteError> {
        let _guard = self.begin()?;
        let snapshot = self.authorize(root, token)?;
        check_paths(paths)?;
        refuse_conflicts(&snapshot, paths)?;
        let config = self.user_config(root)?;
        let mut files = BTreeSet::new();
        for path in paths {
            if let Some(directory) = path.strip_suffix('/') {
                files.extend(self.untracked_files(root, directory, &config)?);
            } else {
                if is_repository(&root.join(path)) {
                    return Err(nested_repository(path));
                }
                files.insert(path.clone());
            }
        }
        let ignored = self.ignored(root, &files, &config)?;
        files.retain(|path| !ignored.contains(path));
        if files.is_empty() {
            return Err(refused(if ignored.is_empty() {
                "There was nothing to stage."
            } else {
                "Your Git ignore rules exclude this, so it was not staged."
            }));
        }
        self.refuse_filters(root, &files, &config)?;
        // Removals come first so a file that became a folder leaves the index
        // before the files inside that folder enter it.
        let (present, removed): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|path| is_regular(&root.join(path)));
        let mut stdin = Vec::new();
        for path in removed.iter().chain(&present) {
            stdin.extend_from_slice(path.as_bytes());
            stdin.push(0);
        }
        self.write(
            root,
            &config,
            &["update-index", "--add", "--remove", "-z", "--stdin"],
            Some(stdin),
        )?;
        Ok(())
    }

    /// Put the HEAD version of each path back in the index. The working tree is
    /// not read or written.
    pub fn unstage(&self, root: &Path, token: &str, paths: &[String]) -> Result<(), GitWriteError> {
        let _guard = self.begin()?;
        let snapshot = self.authorize(root, token)?;
        check_paths(paths)?;
        refuse_conflicts(&snapshot, paths)?;
        let staged = self.staged(root, &snapshot)?;
        let mut targets = BTreeSet::new();
        for entry in &staged {
            if paths.contains(&entry.path) {
                targets.insert(entry.path.as_str());
                targets.extend(entry.original_path.as_deref());
            }
        }
        if targets.is_empty() {
            return Err(refused("There was nothing to unstage."));
        }
        let mut removals = Vec::new();
        let mut restores = Vec::new();
        let zero = "0".repeat(snapshot.oid_len);
        for path in targets {
            let entry = match &snapshot.head {
                Some(head) => {
                    self.read(root, &["ls-tree", "-z", head, "--", path])?
                        .stdout
                }
                None => Vec::new(),
            };
            if entry.is_empty() || entry.starts_with(b"040000 ") {
                removals.extend_from_slice(format!("0 {zero}\t{path}\0").as_bytes());
            } else {
                restores.extend_from_slice(&entry);
            }
        }
        removals.extend(restores);
        self.write(
            root,
            &UserConfig::default(),
            &["update-index", "-z", "--index-info"],
            Some(removals),
        )?;
        Ok(())
    }

    /// Stage one hunk of the unstaged diff, or unstage one hunk of the staged
    /// diff. `hunk` is the text the user saw. It only selects a hunk from a
    /// fresh diff, so the bytes that reach the index always come from Git.
    pub fn apply_hunk(
        &self,
        root: &Path,
        token: &str,
        path: &str,
        hunk: &str,
        staged: bool,
    ) -> Result<(), GitWriteError> {
        let _guard = self.begin()?;
        let snapshot = self.authorize(root, token)?;
        let paths = [path.to_owned()];
        check_paths(&paths)?;
        refuse_conflicts(&snapshot, &paths)?;
        let config = self.user_config(root)?;
        if !staged {
            self.refuse_filters(root, &BTreeSet::from(paths), &config)?;
        }
        let mut args = vec![
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-relative",
            "--unified=3",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--ignore-submodules=all",
        ];
        if staged {
            args.push("--cached");
        }
        args.extend(["--", path]);
        let diff = self.read(root, &args)?.stdout;
        let patch = select_hunk(&diff, hunk).ok_or(GitWriteError::HunkChanged)?;
        let mut args = vec![
            "apply",
            "--cached",
            "--whitespace=nowarn",
            "--no-ignore-whitespace",
        ];
        if staged {
            args.push("--reverse");
        }
        args.push("-");
        self.write(root, &config, &args, Some(patch))?;
        Ok(())
    }

    /// Commit exactly the index that `token` describes.
    pub fn commit(
        &self,
        root: &Path,
        token: &str,
        message: &str,
        identity: &GitIdentity,
    ) -> Result<GitCommitResult, GitWriteError> {
        let _guard = self.begin()?;
        let message = clean_message(message)?;
        let snapshot = self.authorize(root, token)?;
        if !snapshot.conflicts.is_empty() {
            return Err(refused(
                "Resolve the conflicts before committing. Nothing was committed.",
            ));
        }
        if let Some(operation) = self.operation(root)? {
            return Err(refused(format!(
                "A {operation} is in progress. Finish it in a terminal; nothing was committed."
            )));
        }
        if self.staged(root, &snapshot)?.is_empty() {
            return Err(refused("Nothing is staged, so there is nothing to commit."));
        }
        let config = self.user_config(root)?;
        let configured = config.identity();
        let name = identity_value(configured.name, identity.name.as_deref())?;
        let email = identity_value(configured.email, identity.email.as_deref())?;

        let tree = self.write(root, &config, &["write-tree"], None)?;
        let tree = tree.trim();
        // The tree was written from the index on disk. If the token still
        // matches, that index is the one the user reviewed.
        if self.snapshot(root)?.token != snapshot.token {
            return Err(GitWriteError::Stale);
        }
        let mut args = vec!["commit-tree", "--no-gpg-sign", "-F", "-"];
        if let Some(head) = &snapshot.head {
            args.extend(["-p", head]);
        }
        args.push(tree);
        let author = [
            ("GIT_AUTHOR_NAME", name.as_str()),
            ("GIT_AUTHOR_EMAIL", email.as_str()),
            ("GIT_COMMITTER_NAME", name.as_str()),
            ("GIT_COMMITTER_EMAIL", email.as_str()),
        ];
        let oid = self.write_as(
            root,
            &config,
            &args,
            Some(message.clone().into_bytes()),
            &author,
        )?;
        let oid = oid.trim().to_owned();

        let subject = message.lines().next().unwrap_or_default();
        let log = if snapshot.head.is_some() {
            format!("commit: {subject}")
        } else {
            format!("commit (initial): {subject}")
        };
        let previous = snapshot
            .head
            .clone()
            .unwrap_or_else(|| "0".repeat(oid.len()));
        let mut args = vec!["update-ref", "-m", &log];
        match &snapshot.reference {
            Some(reference) => args.push(reference),
            None => args.extend(["--no-deref", "HEAD"]),
        }
        // Compare-and-swap: this fails instead of moving a branch that someone
        // else has moved in the meantime.
        args.extend([oid.as_str(), previous.as_str()]);
        self.write_as(root, &config, &args, None, &author)
            .map_err(|error| match error {
                GitWriteError::Git(GitError::Command { .. }) => GitWriteError::Stale,
                other => other,
            })?;
        Ok(GitCommitResult {
            oid,
            branch: snapshot.branch(),
        })
    }

    fn read_allowed(&self, root: &Path) -> Result<bool, GitWriteError> {
        Ok(self
            .read_trust
            .is_trusted(root, &self.executable)
            .map_err(GitError::from)?)
    }

    fn allowed(&self, root: &Path) -> Result<bool, GitWriteError> {
        Ok(self.read_allowed(root)?
            && self
                .write_trust
                .is_trusted(root, &self.executable)
                .map_err(GitError::from)?)
    }

    fn begin(&self) -> Result<std::sync::MutexGuard<'_, ()>, GitWriteError> {
        self.write_lock
            .lock()
            .map_err(|_| refused("Git writing stopped after an internal error. Restart Elucid."))
    }

    fn authorize(&self, root: &Path, token: &str) -> Result<Snapshot, GitWriteError> {
        if !self.allowed(root)? {
            return Err(GitWriteError::NotAllowed);
        }
        self.verify_top_level(root)?;
        let snapshot = self.snapshot(root)?;
        if snapshot.token != token {
            return Err(GitWriteError::Stale);
        }
        Ok(snapshot)
    }

    fn verify_top_level(&self, root: &Path) -> Result<(), GitWriteError> {
        let top = self.read(root, &["rev-parse", "--show-toplevel"])?.text();
        let reported = PathBuf::from(top.trim_end_matches(['\n', '\r']));
        let reported = reported.canonicalize().unwrap_or(reported);
        if reported != root.canonicalize()? {
            return Err(GitError::TopLevelMismatch.into());
        }
        Ok(())
    }

    fn snapshot(&self, root: &Path) -> Result<Snapshot, GitWriteError> {
        let optional = |args: &[&str]| -> Result<Option<String>, GitWriteError> {
            let output = self.run(root, Environment::Locked, &[], args, None, &[])?;
            Ok((output.code == 0).then(|| output.text().trim().to_owned()))
        };
        let reference = optional(&["symbolic-ref", "-q", "HEAD"])?;
        let head = optional(&["rev-parse", "-q", "--verify", "HEAD^{commit}"])?;
        if reference.is_none() && head.is_none() {
            return Err(refused("This repository has no readable HEAD."));
        }
        let index = self.read(root, &["ls-files", "--stage", "-z"])?.stdout;
        let mut hash = Sha256::new();
        for part in [
            root.to_string_lossy().as_bytes(),
            reference.as_deref().unwrap_or_default().as_bytes(),
            head.as_deref().unwrap_or_default().as_bytes(),
            &index,
        ] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part);
        }
        let token = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut conflicts = BTreeSet::new();
        let mut oid_len = head.as_ref().map_or(40, String::len);
        for entry in index.split(|byte| *byte == 0) {
            let entry = String::from_utf8_lossy(entry);
            let Some((meta, path)) = entry.split_once('\t') else {
                continue;
            };
            let mut fields = meta.split(' ').skip(1);
            oid_len = fields.next().map_or(oid_len, str::len);
            if fields.next().is_some_and(|stage| stage != "0") {
                conflicts.insert(path.to_owned());
            }
        }
        Ok(Snapshot {
            token,
            reference,
            head,
            conflicts,
            oid_len,
        })
    }

    /// Everything a commit would contain, including submodule pointers that
    /// the read-only status leaves out.
    fn staged(
        &self,
        root: &Path,
        snapshot: &Snapshot,
    ) -> Result<Vec<GitStagedEntry>, GitWriteError> {
        let base = match &snapshot.head {
            Some(head) => head.clone(),
            None => self
                .write_as(
                    root,
                    &UserConfig::default(),
                    &["hash-object", "-t", "tree", "--stdin"],
                    Some(Vec::new()),
                    &[],
                )?
                .trim()
                .to_owned(),
        };
        let output = self.read(
            root,
            &[
                "diff-index",
                "--cached",
                "--name-status",
                "-z",
                "-M",
                "--no-ext-diff",
                "--no-relative",
                "--ignore-submodules=none",
                &base,
                "--",
            ],
        )?;
        let text = output.text();
        let mut fields = text.split('\0').filter(|field| !field.is_empty());
        let mut staged = Vec::new();
        while let Some(status) = fields.next() {
            let letter = status.chars().take(1).collect::<String>();
            let Some(first) = fields.next() else { break };
            let (path, original_path) = if matches!(letter.as_str(), "R" | "C") {
                let Some(path) = fields.next() else { break };
                (path, Some(first.to_owned()))
            } else {
                (first, None)
            };
            if letter != "U" {
                staged.push(GitStagedEntry {
                    path: path.to_owned(),
                    original_path,
                    status: letter,
                });
            }
        }
        Ok(staged)
    }

    fn operation(&self, root: &Path) -> Result<Option<String>, GitWriteError> {
        let output = self.read(root, &["rev-parse", "--absolute-git-dir"])?;
        let directory = PathBuf::from(output.text().trim_end_matches(['\n', '\r']));
        Ok(OPERATIONS
            .iter()
            .find(|(marker, _)| directory.join(marker).exists())
            .map(|(_, name)| (*name).to_owned()))
    }

    fn user_config(&self, root: &Path) -> Result<UserConfig, GitWriteError> {
        let output = self.run(
            root,
            Environment::ReadUserConfig,
            &[],
            &[
                "config",
                "-z",
                "--get-regexp",
                r"^(user\.(name|email)|commit\.gpgsign|core\.(autocrlf|eol|safecrlf|excludesfile|attributesfile|hookspath)|hook\..*)$",
            ],
            None,
            &[],
        )?;
        // Exit code 1 means that none of the keys is set.
        if output.code > 1 {
            return Err(command_error(&output));
        }
        let mut config = UserConfig::default();
        for entry in output.text().split('\0').filter(|entry| !entry.is_empty()) {
            let (key, value) = entry.split_once('\n').unwrap_or((entry, "true"));
            if let Some((name, variable)) = key
                .strip_prefix("hook.")
                .and_then(|rest| rest.rsplit_once('.'))
            {
                let events = config.hooks.entry(name.to_owned()).or_default();
                match (variable, value) {
                    ("event", "") => events.clear(),
                    ("event", event) => events.push(event.to_owned()),
                    _ => {}
                }
            }
            config.values.insert(key.to_owned(), value.to_owned());
        }
        for (key, default) in [
            ("core.excludesfile", "ignore"),
            ("core.attributesfile", "attributes"),
        ] {
            let path = match config.values.get(key) {
                Some(path) => self.expand_home(path),
                None => self
                    .user_home
                    .xdg_config_home
                    .clone()
                    .or_else(|| Some(self.user_home.home.as_ref()?.join(".config")))
                    .map(|base| base.join("git").join(default)),
            };
            if let Some(path) = path {
                config
                    .values
                    .insert(key.to_owned(), path.to_string_lossy().into_owned());
            }
        }
        Ok(config)
    }

    fn expand_home(&self, path: &str) -> Option<PathBuf> {
        match path.strip_prefix("~/") {
            Some(rest) => Some(self.user_home.home.as_ref()?.join(rest)),
            None => Some(PathBuf::from(path)),
        }
    }

    fn project_hooks(
        &self,
        root: &Path,
        config: &UserConfig,
    ) -> Result<Vec<String>, GitWriteError> {
        let output = self.run(
            root,
            Environment::ReadUserConfig,
            &[],
            &["rev-parse", "--git-path", "hooks"],
            None,
            &[],
        )?;
        let reported = output.text();
        let mut directory = root.join(reported.trim_end_matches(['\n', '\r']));
        // Husky fills `.husky/_` with a stub for every hook; the hooks that
        // the project really has are one level up.
        let husky = directory.ends_with(".husky/_");
        if husky {
            directory.pop();
        }
        Ok(COMMIT_HOOKS
            .iter()
            .filter(|hook| {
                let file = directory.join(hook);
                (file.is_file() && (husky || is_executable(&file)))
                    || config.hooks.iter().any(|(name, events)| {
                        events.iter().any(|event| event == *hook)
                            && config.enabled(&format!("hook.{name}.enabled"))
                    })
            })
            .map(|hook| (*hook).to_owned())
            .collect())
    }

    fn untracked_files(
        &self,
        root: &Path,
        directory: &str,
        config: &UserConfig,
    ) -> Result<Vec<String>, GitWriteError> {
        let output = self.run(
            root,
            Environment::Locked,
            &config.content_settings(),
            &[
                "ls-files",
                "-z",
                "--others",
                "--exclude-standard",
                "--",
                &format!("{directory}/"),
            ],
            None,
            &[],
        )?;
        ensure_success(&output)?;
        let mut files = Vec::new();
        for file in output.text().split('\0').filter(|file| !file.is_empty()) {
            if file.ends_with('/') {
                return Err(nested_repository(file));
            }
            files.push(file.to_owned());
        }
        Ok(files)
    }

    fn ignored(
        &self,
        root: &Path,
        files: &BTreeSet<String>,
        config: &UserConfig,
    ) -> Result<BTreeSet<String>, GitWriteError> {
        // `check-ignore` does not support literal pathspecs. It matches names
        // literally anyway, except for a leading `:`, which `./` defuses.
        let stdin = files
            .iter()
            .flat_map(|path| format!("./{path}\0").into_bytes())
            .collect();
        let output = self.run(
            root,
            Environment::Locked,
            &config.content_settings(),
            &["check-ignore", "-z", "--stdin"],
            Some(stdin),
            &[("GIT_LITERAL_PATHSPECS", "0")],
        )?;
        if output.code > 1 {
            return Err(command_error(&output));
        }
        Ok(output
            .text()
            .split('\0')
            .filter_map(|path| path.strip_prefix("./"))
            .map(str::to_owned)
            .collect())
    }

    /// Content filters run programs named in configuration, and a filter that
    /// only exists in the user's configuration (Git LFS) would be skipped here
    /// and store the wrong content. Both are refused instead of guessed.
    fn refuse_filters(
        &self,
        root: &Path,
        files: &BTreeSet<String>,
        config: &UserConfig,
    ) -> Result<(), GitWriteError> {
        let present = files
            .iter()
            .filter(|path| is_regular(&root.join(path)))
            .cloned()
            .collect::<BTreeSet<_>>();
        let output = self.run(
            root,
            Environment::Locked,
            &config.content_settings(),
            &["check-attr", "-z", "--stdin", "filter"],
            Some(nul_separated(&present)),
            &[],
        )?;
        ensure_success(&output)?;
        let text = output.text();
        let fields = text.split('\0').collect::<Vec<_>>();
        for [path, _, filter] in fields.as_chunks::<3>().0 {
            if !matches!(*filter, "unspecified" | "unset") {
                return Err(refused(format!(
                    "{} uses the Git content filter \"{}\" (Git LFS, for example), which Elucid does not run. Stage it in a terminal.",
                    path, filter
                )));
            }
        }
        Ok(())
    }

    fn read(&self, root: &Path, args: &[&str]) -> Result<Output, GitWriteError> {
        let output = self.run(root, Environment::Locked, &[], args, None, &[])?;
        ensure_success(&output)?;
        Ok(output)
    }

    fn write(
        &self,
        root: &Path,
        config: &UserConfig,
        args: &[&str],
        stdin: Option<Vec<u8>>,
    ) -> Result<String, GitWriteError> {
        self.write_as(root, config, args, stdin, &[])
    }

    fn write_as(
        &self,
        root: &Path,
        config: &UserConfig,
        args: &[&str],
        stdin: Option<Vec<u8>>,
        environment: &[(&str, &str)],
    ) -> Result<String, GitWriteError> {
        let mut settings = config.content_settings();
        settings.extend(self.disabled_hooks(root)?);
        let output = self.run(
            root,
            Environment::Locked,
            &settings,
            args,
            stdin,
            environment,
        )?;
        ensure_success(&output)?;
        Ok(output.text())
    }

    /// Git 2.54 and later also read hooks from configuration, where an empty
    /// `core.hooksPath` does not reach them. Turn off each one by name, and
    /// each event for the versions that support it.
    fn disabled_hooks(&self, root: &Path) -> Result<Vec<(String, String)>, GitWriteError> {
        let output = self.run(
            root,
            Environment::Locked,
            &[],
            &["config", "-z", "--name-only", "--get-regexp", r"^hook\."],
            None,
            &[],
        )?;
        if output.code > 1 {
            return Err(command_error(&output));
        }
        let text = output.text();
        let names = text
            .split('\0')
            .filter_map(|key| Some(key.strip_prefix("hook.")?.rsplit_once('.')?.0))
            .chain(COMMIT_HOOKS)
            .collect::<BTreeSet<_>>();
        Ok(names
            .into_iter()
            .map(|name| (format!("hook.{name}.enabled"), "false".to_owned()))
            .collect())
    }

    fn run(
        &self,
        root: &Path,
        environment: Environment,
        settings: &[(String, String)],
        args: &[&str],
        stdin: Option<Vec<u8>>,
        extra_environment: &[(&str, &str)],
    ) -> Result<Output, GitWriteError> {
        if !root.is_absolute() {
            return Err(GitError::InvalidPath("project root must be absolute".into()).into());
        }
        let mut command = Command::new(&self.executable);
        command.arg("-C").arg(root).args(["--no-pager"]);
        command.args(["-c", "core.fsmonitor=false"]);
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C")
            .env("LC_ALL", "C")
            .env("GIT_CEILING_DIRECTORIES", root)
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_LITERAL_PATHSPECS", "1")
            .env("GIT_EDITOR", "false")
            .env("GIT_PAGER", "cat");
        if let Some(zone) = std::env::var_os("TZ") {
            command.env("TZ", zone);
        }
        match environment {
            Environment::Locked => {
                command
                    .args(["-c", "core.untrackedCache=keep"])
                    .args(["-c", "i18n.commitEncoding=UTF-8"])
                    .arg("-c")
                    .arg(format!("core.hooksPath={}", self.empty_config.display()))
                    .env("HOME", &self.empty_config)
                    .env("XDG_CONFIG_HOME", &self.empty_config)
                    .env("XDG_CACHE_HOME", &self.empty_config)
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .env("GIT_CONFIG_SYSTEM", "/dev/null")
                    .env("GIT_ATTR_NOSYSTEM", "1");
            }
            Environment::ReadUserConfig => {
                if let Some(home) = &self.user_home.home {
                    command.env("HOME", home);
                }
                if let Some(config) = &self.user_home.xdg_config_home {
                    command.env("XDG_CONFIG_HOME", config);
                }
            }
        }
        // Passed through the environment because a hook name may contain `=`,
        // which `-c` would split in the wrong place.
        command.env("GIT_CONFIG_COUNT", settings.len().to_string());
        for (index, (key, value)) in settings.iter().enumerate() {
            command
                .env(format!("GIT_CONFIG_KEY_{index}"), key)
                .env(format!("GIT_CONFIG_VALUE_{index}"), value);
        }
        command
            .envs(extra_environment.iter().copied())
            .args(args)
            .current_dir(root)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn()?;
        let missing = || std::io::Error::other("missing Git pipe");
        let mut stdout = child.stdout.take().ok_or_else(missing)?;
        let mut stderr = child.stderr.take().ok_or_else(missing)?;
        let writer = match stdin {
            Some(bytes) => {
                let mut pipe = child.stdin.take().ok_or_else(missing)?;
                // Git may exit before it has read everything; its exit code and
                // stderr then say why, so a broken pipe is not an error here.
                Some(thread::spawn(move || {
                    let _ = pipe.write_all(&bytes);
                }))
            }
            None => None,
        };
        let out_reader = thread::spawn(move || read_capped(&mut stdout, OUTPUT_LIMIT));
        let err_reader = thread::spawn(move || read_capped(&mut stderr, 64 * 1024));
        let deadline = Instant::now() + WRITE_TIMEOUT;
        let mut timed_out = false;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                timed_out = true;
                stop(&mut child)?;
                break child.wait()?;
            }
            thread::sleep(Duration::from_millis(3));
        };
        if let Some(writer) = writer {
            let _ = writer.join();
        }
        let failed = || std::io::Error::other("Git output reader failed");
        let (stdout, truncated) = out_reader.join().map_err(|_| failed())??;
        let (stderr, _) = err_reader.join().map_err(|_| failed())??;
        if timed_out {
            return Err(GitError::Timeout.into());
        }
        if truncated {
            return Err(GitError::OutputTooLarge("Git output bound").into());
        }
        Ok(Output {
            stdout,
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
            code: status.code().unwrap_or(-1),
        })
    }
}

impl Snapshot {
    fn branch(&self) -> Option<String> {
        self.reference.as_ref().map(|reference| {
            reference
                .strip_prefix("refs/heads/")
                .unwrap_or(reference)
                .to_owned()
        })
    }
}

impl UserConfig {
    fn identity(&self) -> GitIdentity {
        let value = |key: &str| {
            self.values
                .get(key)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        GitIdentity {
            name: value("user.name"),
            email: value("user.email"),
        }
    }

    fn flag(&self, key: &str) -> bool {
        self.values.get(key).is_some_and(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "true" | "yes" | "on" | "1"
            )
        })
    }

    fn enabled(&self, key: &str) -> bool {
        !self.values.contains_key(key) || self.flag(key)
    }

    /// The user's settings that decide which files are ignored and how line
    /// endings are stored. Without them, staging here would differ from
    /// `git add` in a terminal.
    fn content_settings(&self) -> Vec<(String, String)> {
        [
            "core.autocrlf",
            "core.eol",
            "core.safecrlf",
            "core.excludesfile",
            "core.attributesfile",
        ]
        .into_iter()
        .filter_map(|key| Some((key.to_owned(), self.values.get(key)?.clone())))
        .collect()
    }
}

fn check_paths(paths: &[String]) -> Result<(), GitWriteError> {
    if paths.is_empty() || paths.len() > PATH_LIMIT {
        return Err(refused("Choose between 1 and 5,000 files."));
    }
    for path in paths {
        validate_relative(path.strip_suffix('/').unwrap_or(path))?;
    }
    Ok(())
}

fn refuse_conflicts(snapshot: &Snapshot, paths: &[String]) -> Result<(), GitWriteError> {
    match paths.iter().find(|path| snapshot.conflicts.contains(*path)) {
        Some(path) => Err(refused(format!(
            "{path} has an unresolved merge conflict. Resolve it and run `git add` in a terminal."
        ))),
        None => Ok(()),
    }
}

fn nested_repository(path: &str) -> GitWriteError {
    refused(format!(
        "{path} is a Git repository of its own, so its files cannot be staged here."
    ))
}

fn is_repository(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|metadata| metadata.is_dir())
        && path.join(".git").exists()
}

/// A file or symbolic link, as opposed to a folder or nothing.
fn is_regular(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|metadata| !metadata.is_dir())
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_path: &Path) -> bool {
    true
}

fn nul_separated(paths: &BTreeSet<String>) -> Vec<u8> {
    paths
        .iter()
        .flat_map(|path| path.bytes().chain([0]))
        .collect()
}

fn identity_value(
    configured: Option<String>,
    entered: Option<&str>,
) -> Result<String, GitWriteError> {
    if let Some(value) = configured {
        return Ok(value);
    }
    let value = entered.unwrap_or_default().trim();
    if value.is_empty() {
        return Err(refused(
            "Git needs a name and an email for the commit. Nothing was committed.",
        ));
    }
    if value.len() > 256
        || value
            .chars()
            .any(|character| character.is_control() || matches!(character, '<' | '>'))
    {
        return Err(refused(
            "The name or email contains characters Git does not accept.",
        ));
    }
    Ok(value.to_owned())
}

fn clean_message(message: &str) -> Result<String, GitWriteError> {
    if message.contains('\0') || message.len() > MESSAGE_LIMIT {
        return Err(refused("The commit message is too long or not plain text."));
    }
    let lines = message.lines().map(str::trim_end).collect::<Vec<_>>();
    let cleaned = lines.join("\n").trim_matches('\n').to_owned();
    if cleaned.trim().is_empty() {
        return Err(refused("Write a commit message first."));
    }
    Ok(cleaned + "\n")
}

/// Build a patch that holds only the hunk whose text equals `wanted`.
/// Creations, deletions, renames and binary files have no selectable hunks.
fn select_hunk(diff: &[u8], wanted: &str) -> Option<Vec<u8>> {
    let mut header = Vec::new();
    let mut hunks: Vec<Vec<u8>> = Vec::new();
    for line in diff.split_inclusive(|byte| *byte == b'\n') {
        if line.starts_with(b"@@ ") {
            hunks.push(line.to_vec());
        } else if line.starts_with(b"diff ") && !header.is_empty() {
            return None;
        } else if let Some(hunk) = hunks.last_mut() {
            hunk.extend_from_slice(line);
        } else if line.starts_with(b"diff ")
            || line.starts_with(b"--- ")
            || line.starts_with(b"+++ ")
        {
            header.extend_from_slice(line);
        } else if [
            &b"new file"[..],
            b"deleted file",
            b"rename ",
            b"copy ",
            b"Binary ",
        ]
        .iter()
        .any(|prefix| line.starts_with(prefix))
        {
            return None;
        }
    }
    let hunk = hunks
        .into_iter()
        .find(|hunk| String::from_utf8_lossy(hunk) == wanted)?;
    header.extend(hunk);
    Some(header)
}

fn ensure_success(output: &Output) -> Result<(), GitWriteError> {
    if output.code == 0 {
        Ok(())
    } else {
        Err(command_error(output))
    }
}

fn command_error(output: &Output) -> GitWriteError {
    if output.stderr.contains(".lock': File exists") {
        return GitWriteError::Busy;
    }
    GitError::Command {
        code: output.code,
        stderr: output.stderr.trim().to_owned(),
    }
    .into()
}

/// Ask Git to stop before killing it, so that it removes its own lock files.
fn stop(child: &mut std::process::Child) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let _ = nix::sys::signal::killpg(
            nix::unistd::Pid::from_raw(child.id() as i32),
            nix::sys::signal::Signal::SIGTERM,
        );
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if child.try_wait()?.is_some() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
    kill_child(child)
}
