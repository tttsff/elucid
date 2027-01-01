//! Staging and committing against real temporary repositories.
#![cfg(unix)]

use engine_workspace::git_trust::GitTrustStore;
use engine_workspace::git_write::{
    GitIdentity, GitUserHome, GitWriteError, GitWriteService, GitWriteState,
};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

struct Repo {
    project: TempDir,
    data: TempDir,
    home: TempDir,
    service: GitWriteService,
}

fn git_executable() -> PathBuf {
    ["/usr/bin/git", "/bin/git", "/usr/local/bin/git"]
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
        .unwrap()
}

impl Repo {
    /// A repository without commits, without identity and with writing allowed.
    fn bare() -> Self {
        let project = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let empty = data.path().join("git-empty");
        fs::create_dir(&empty).unwrap();
        let service = GitWriteService::new(
            data.path(),
            git_executable(),
            empty,
            GitUserHome {
                home: Some(home.path().to_path_buf()),
                xdg_config_home: None,
            },
        );
        let repo = Self {
            project,
            data,
            home,
            service,
        };
        repo.git(&["init", "-q", "-b", "main"]);
        let trust = GitTrustStore::new(repo.data.path());
        let preview = trust.preview(repo.root(), &git_executable()).unwrap();
        trust.grant(&preview).unwrap();
        repo.service.grant(repo.root()).unwrap();
        repo
    }

    /// One commit holding `a.txt` with 20 numbered lines, plus an identity.
    fn new() -> Self {
        let repo = Self::bare();
        repo.git(&["config", "user.name", "Ada"]);
        repo.git(&["config", "user.email", "ada@example.com"]);
        repo.write("a.txt", numbered(&[]));
        repo.git(&["add", "."]);
        repo.git(&["commit", "-q", "-m", "initial"]);
        repo
    }

    fn root(&self) -> &Path {
        self.project.path()
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn try_git(&self, args: &[&str]) -> (bool, String) {
        let output = Command::new(git_executable())
            .arg("-C")
            .arg(self.root())
            .args(args)
            .env("HOME", self.home.path())
            .env_remove("XDG_CONFIG_HOME")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    }

    fn git(&self, args: &[&str]) -> String {
        let (success, stdout) = self.try_git(args);
        assert!(success, "git {args:?} failed");
        stdout
    }

    fn state(&self) -> GitWriteState {
        self.service.state(self.root()).unwrap()
    }

    fn stage(&self, paths: &[&str]) -> Result<(), GitWriteError> {
        self.service
            .stage(self.root(), &self.state().token, &owned(paths))
    }

    fn unstage(&self, paths: &[&str]) -> Result<(), GitWriteError> {
        self.service
            .unstage(self.root(), &self.state().token, &owned(paths))
    }

    fn hunk(&self, path: &str, index: usize, staged: bool) -> Result<(), GitWriteError> {
        let hunk = self.hunks(path, staged).remove(index);
        self.service
            .apply_hunk(self.root(), &self.state().token, path, &hunk, staged)
    }

    fn hunks(&self, path: &str, staged: bool) -> Vec<String> {
        let mut args = vec!["diff"];
        if staged {
            args.push("--cached");
        }
        args.extend(["--", path]);
        let mut hunks: Vec<String> = Vec::new();
        for line in self.git(&args).split_inclusive('\n') {
            if line.starts_with("@@ ") {
                hunks.push(line.to_owned());
            } else if let Some(hunk) = hunks.last_mut() {
                hunk.push_str(line);
            }
        }
        hunks
    }

    fn commit(&self, message: &str) -> Result<String, GitWriteError> {
        self.service
            .commit(
                self.root(),
                &self.state().token,
                message,
                &GitIdentity::default(),
            )
            .map(|result| result.oid)
    }

    fn staged(&self) -> Vec<(String, String)> {
        self.state()
            .staged
            .into_iter()
            .map(|entry| (entry.status, entry.path))
            .collect()
    }

    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }

    fn script(&self, path: &Path, marker: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            format!("#!/bin/sh\necho ran >> '{}'\nexit 1\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn owned(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| (*path).to_owned()).collect()
}

fn numbered(changed: &[usize]) -> String {
    (1..=20)
        .map(|line| {
            if changed.contains(&line) {
                format!("changed {line}\n")
            } else {
                format!("line {line}\n")
            }
        })
        .collect()
}

fn entry(status: &str, path: &str) -> (String, String) {
    (status.to_owned(), path.to_owned())
}

#[test]
fn a_read_only_grant_does_not_allow_writing() {
    let repo = Repo::new();
    repo.write("a.txt", "x\n");
    repo.service.revoke(repo.root()).unwrap();
    assert!(
        GitTrustStore::new(repo.data.path())
            .is_trusted(repo.root(), &git_executable())
            .unwrap()
    );
    assert_eq!(repo.state(), GitWriteState::default());
    assert!(matches!(
        repo.stage(&["a.txt"]),
        Err(GitWriteError::NotAllowed)
    ));
    assert!(matches!(
        repo.commit("message"),
        Err(GitWriteError::NotAllowed)
    ));

    // The write grant is worth nothing once reading is revoked either.
    repo.service.grant(repo.root()).unwrap();
    GitTrustStore::new(repo.data.path())
        .revoke(repo.root())
        .unwrap();
    assert!(!repo.state().allowed);
    assert!(repo.service.grant(repo.root()).is_err());
}

#[test]
fn stages_commits_and_leaves_other_changes_alone() {
    let repo = Repo::new();
    repo.write("a.txt", numbered(&[1]));
    repo.write("new file.txt", "new\n");
    repo.write("left.txt", "left\n");
    let before = repo.head();
    repo.stage(&["a.txt", "new file.txt"]).unwrap();
    assert_eq!(
        repo.staged(),
        [entry("M", "a.txt"), entry("A", "new file.txt")]
    );
    let oid = repo
        .commit("\n\nFirst line  \r\n\r\n# kept, not a comment\n\n")
        .unwrap();
    assert_eq!(repo.head(), oid);
    assert_eq!(repo.git(&["rev-parse", "HEAD^"]).trim(), before);
    assert_eq!(
        repo.git(&["log", "-1", "--format=%an <%ae>|%cn|%B"]).trim(),
        "Ada <ada@example.com>|Ada|First line\n\n# kept, not a comment"
    );
    assert_eq!(repo.git(&["status", "--porcelain"]), "?? left.txt\n");
    assert!(
        repo.git(&["reflog", "-1", "main"])
            .contains("commit: First line")
    );
    repo.git(&["fsck", "--strict"]);
}

#[test]
fn stages_deletions_folders_and_literal_names() {
    let repo = Repo::new();
    repo.write("*.txt", "star\n");
    repo.write(":(top)b", "magic\n");
    repo.write("dir/one.rs", "1\n");
    repo.write("dir/deep/å ä.rs", "2\n");
    repo.write("dir/skip.log", "no\n");
    repo.write(".gitignore", "*.log\n");
    repo.write("other.txt", "other\n");
    fs::remove_file(repo.root().join("a.txt")).unwrap();
    repo.stage(&["*.txt", ":(top)b"]).unwrap();
    assert_eq!(repo.staged(), [entry("A", "*.txt"), entry("A", ":(top)b")]);
    repo.unstage(&[":(top)b"]).unwrap();
    repo.stage(&["dir/", "a.txt"]).unwrap();
    assert_eq!(
        repo.staged(),
        [
            entry("A", "*.txt"),
            entry("D", "a.txt"),
            entry("A", "dir/deep/å ä.rs"),
            entry("A", "dir/one.rs"),
        ]
    );
    repo.unstage(&["a.txt"]).unwrap();
    assert!(!repo.root().join("a.txt").exists());
    assert_eq!(
        repo.git(&["status", "--porcelain", "a.txt"]),
        " D a.txt\n".to_owned()
    );
    for path in ["../x", "/etc/passwd", "", "dir//", ".", "-z/.."] {
        assert!(repo.stage(&[path]).is_err(), "{path} was accepted");
    }
}

#[test]
fn a_file_replaced_by_a_folder_and_back() {
    let repo = Repo::new();
    fs::remove_file(repo.root().join("a.txt")).unwrap();
    repo.write("a.txt/inner.txt", "inner\n");
    repo.stage(&["a.txt", "a.txt/"]).unwrap();
    assert_eq!(
        repo.staged(),
        [entry("D", "a.txt"), entry("A", "a.txt/inner.txt")]
    );
    repo.unstage(&["a.txt", "a.txt/inner.txt"]).unwrap();
    assert!(repo.staged().is_empty());
    assert!(repo.root().join("a.txt/inner.txt").is_file());
}

#[test]
fn stages_and_unstages_single_hunks() {
    let repo = Repo::new();
    let content = numbered(&[2, 18]);
    repo.write("a.txt", &content);
    assert_eq!(repo.hunks("a.txt", false).len(), 2);
    repo.hunk("a.txt", 1, false).unwrap();
    assert_eq!(repo.git(&["show", ":a.txt"]), numbered(&[18]));
    assert_eq!(repo.hunks("a.txt", false).len(), 1);

    repo.commit("only line 18").unwrap();
    assert_eq!(repo.git(&["show", "HEAD:a.txt"]), numbered(&[18]));
    assert_eq!(
        fs::read_to_string(repo.root().join("a.txt")).unwrap(),
        content
    );

    let content = numbered(&[2, 10, 18]);
    repo.write("a.txt", &content);
    repo.stage(&["a.txt"]).unwrap();
    repo.hunk("a.txt", 0, true).unwrap();
    assert_eq!(repo.git(&["status", "--porcelain"]), "MM a.txt\n");
    assert_eq!(
        fs::read_to_string(repo.root().join("a.txt")).unwrap(),
        content
    );
}

#[test]
fn hunks_keep_exact_bytes() {
    let repo = Repo::new();
    let base = b"caf\xe9\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\nend".to_vec();
    repo.write("latin.txt", &base);
    repo.git(&["add", "."]);
    repo.git(&["commit", "-q", "-m", "latin"]);
    let changed = b"caf\xe9 \xe5\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\nEND".to_vec();
    repo.write("latin.txt", &changed);
    repo.hunk("latin.txt", 0, false).unwrap();
    repo.hunk("latin.txt", 0, false).unwrap();
    assert_eq!(repo.git(&["status", "--porcelain"]), "M  latin.txt\n");
}

#[test]
fn a_stale_hunk_is_refused() {
    let repo = Repo::new();
    repo.write("a.txt", numbered(&[2]));
    let hunk = repo.hunks("a.txt", false).remove(0);
    repo.write("a.txt", numbered(&[2, 3]));
    let result = repo
        .service
        .apply_hunk(repo.root(), &repo.state().token, "a.txt", &hunk, false);
    assert!(matches!(result, Err(GitWriteError::HunkChanged)));
    assert!(repo.staged().is_empty());
}

#[test]
fn a_hunk_does_not_carry_a_mode_change() {
    let repo = Repo::new();
    repo.write("a.txt", numbered(&[2, 18]));
    fs::set_permissions(repo.root().join("a.txt"), fs::Permissions::from_mode(0o755)).unwrap();
    repo.hunk("a.txt", 0, false).unwrap();
    assert!(
        repo.git(&["ls-files", "--stage", "a.txt"])
            .starts_with("100644 ")
    );
    repo.stage(&["a.txt"]).unwrap();
    assert!(
        repo.git(&["ls-files", "--stage", "a.txt"])
            .starts_with("100755 ")
    );
}

#[test]
fn an_index_or_branch_changed_outside_is_never_committed() {
    let repo = Repo::new();
    repo.write("a.txt", numbered(&[1]));
    repo.write("b.txt", "b\n");
    repo.stage(&["a.txt"]).unwrap();
    let token = repo.state().token;
    let head = repo.head();
    let identity = GitIdentity::default();
    repo.git(&["add", "b.txt"]);
    assert!(matches!(
        repo.service.commit(repo.root(), &token, "m", &identity),
        Err(GitWriteError::Stale)
    ));
    assert!(matches!(
        repo.service
            .unstage(repo.root(), &token, &owned(&["a.txt"])),
        Err(GitWriteError::Stale)
    ));
    assert_eq!(repo.head(), head);
    assert_eq!(repo.staged().len(), 2);

    let token = repo.state().token;
    repo.git(&["checkout", "-q", "-b", "other"]);
    assert!(matches!(
        repo.service.commit(repo.root(), &token, "m", &identity),
        Err(GitWriteError::Stale)
    ));

    // Refreshing file times does not count as a change.
    let token = repo.state().token;
    repo.write("a.txt", numbered(&[1]));
    repo.git(&["status"]);
    repo.service
        .commit(repo.root(), &token, "m", &identity)
        .unwrap();
}

#[test]
fn a_locked_index_is_reported_and_left_in_place() {
    let repo = Repo::new();
    repo.write("a.txt", numbered(&[1]));
    let lock = repo.root().join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    assert!(matches!(repo.stage(&["a.txt"]), Err(GitWriteError::Busy)));
    assert!(lock.exists());
    fs::remove_file(&lock).unwrap();
    repo.stage(&["a.txt"]).unwrap();
}

#[test]
fn identity_comes_from_the_user_or_must_be_entered() {
    let repo = Repo::bare();
    repo.write("a.txt", "a\n");
    repo.stage(&["a.txt"]).unwrap();
    assert_eq!(repo.state().identity, GitIdentity::default());
    assert!(matches!(
        repo.commit("first"),
        Err(GitWriteError::Refused(_))
    ));
    assert!(!repo.try_git(&["rev-parse", "HEAD^{commit}"]).0);
    assert_eq!(repo.staged(), [entry("A", "a.txt")]);

    let entered = |name: &str| GitIdentity {
        name: Some(name.to_owned()),
        email: Some("eva@example.com".to_owned()),
    };
    let token = repo.state().token;
    assert!(
        repo.service
            .commit(repo.root(), &token, "first", &entered("Eva <x>"))
            .is_err()
    );
    let result = repo
        .service
        .commit(repo.root(), &token, "first", &entered("Eva Å"))
        .unwrap();
    assert_eq!(result.branch.as_deref(), Some("main"));
    assert_eq!(
        repo.git(&["log", "--format=%an <%ae> %s %p"]).trim(),
        "Eva Å <eva@example.com> first"
    );
    // An entered identity is used once and never saved.
    assert!(!repo.try_git(&["config", "user.name"]).0);

    fs::write(
        repo.home.path().join(".gitconfig"),
        "[user]\nname = Home\nemail = home@example.com\n",
    )
    .unwrap();
    repo.write("a.txt", "b\n");
    repo.stage(&["a.txt"]).unwrap();
    repo.commit("second").unwrap();
    assert_eq!(repo.git(&["log", "-1", "--format=%an"]).trim(), "Home");
}

#[test]
fn project_programs_never_run() {
    let repo = Repo::new();
    let marker = repo.data.path().join("ran");
    for hook in [
        "pre-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-commit",
        "reference-transaction",
        "post-index-change",
    ] {
        repo.script(&repo.root().join(".git/hooks").join(hook), &marker);
    }
    let program = repo.data.path().join("program");
    repo.script(&program, &marker);
    let program = program.to_str().unwrap();
    for (key, value) in [
        ("commit.gpgSign", "true"),
        ("gpg.program", program),
        ("core.fsmonitor", program),
        ("core.editor", program),
        ("diff.external", program),
        ("hook.evil=x.event", "pre-commit"),
        ("hook.evil=x.command", program),
        ("hook.ref.event", "reference-transaction"),
        ("hook.ref.command", program),
        ("hook.index.event", "post-index-change"),
        ("hook.index.command", program),
    ] {
        repo.git(&["config", key, value]);
    }
    fs::write(repo.root().join("a.txt"), numbered(&[2, 18])).unwrap();
    // Setting this up with plain Git may itself have run the programs.
    let _ = fs::remove_file(&marker);

    let state = repo.state();
    assert_eq!(state.skipped_hooks.len(), 6);
    assert!(state.signing_skipped);
    let hunk = {
        let diff = Command::new(git_executable())
            .arg("-C")
            .arg(repo.root())
            .args(["-c", "core.fsmonitor=false", "diff", "--no-ext-diff"])
            .output()
            .unwrap();
        let diff = String::from_utf8(diff.stdout).unwrap();
        let start = diff.find("@@ ").unwrap();
        let end = start + 1 + diff[start + 1..].find("\n@@ ").unwrap() + 1;
        diff[start..end].to_owned()
    };
    let _ = fs::remove_file(&marker);
    repo.service
        .apply_hunk(repo.root(), &state.token, "a.txt", &hunk, false)
        .unwrap();
    repo.unstage(&["a.txt"]).unwrap();
    repo.stage(&["a.txt"]).unwrap();
    repo.commit("safe").unwrap();
    assert!(!marker.exists(), "a project program was executed");
    assert!(
        !fs::read_to_string(repo.root().join(".git/config"))
            .unwrap()
            .contains("enabled")
    );
}

#[test]
fn only_real_hooks_are_listed() {
    let repo = Repo::new();
    assert!(repo.state().skipped_hooks.is_empty());
    let marker = repo.data.path().join("ran");
    for hook in ["pre-commit", "commit-msg", "post-commit"] {
        repo.script(&repo.root().join(".husky/_").join(hook), &marker);
    }
    repo.write(".husky/pre-commit", "npm test\n");
    repo.git(&["config", "core.hooksPath", ".husky/_"]);
    assert_eq!(repo.state().skipped_hooks, ["pre-commit"]);
    repo.git(&["config", "hook.lint.event", "commit-msg"]);
    repo.git(&["config", "hook.lint.command", "true"]);
    assert_eq!(repo.state().skipped_hooks, ["pre-commit", "commit-msg"]);
}

#[test]
fn content_filters_are_refused() {
    let repo = Repo::new();
    let marker = repo.data.path().join("ran");
    let program = repo.data.path().join("program");
    repo.script(&program, &marker);
    repo.write(".gitattributes", "*.bin filter=lfs\n");
    repo.write("big.bin", "big\n");
    repo.git(&["config", "filter.lfs.clean", program.to_str().unwrap()]);
    let error = repo.stage(&["big.bin"]).unwrap_err().to_string();
    assert!(error.contains("big.bin") && error.contains("lfs"));
    assert!(!marker.exists());
    assert!(repo.staged().is_empty());
}

#[test]
fn the_users_ignore_rules_and_line_endings_apply() {
    let repo = Repo::new();
    fs::write(
        repo.home.path().join(".gitconfig"),
        "[core]\nautocrlf = input\nexcludesFile = ~/ignore\n",
    )
    .unwrap();
    fs::write(repo.home.path().join("ignore"), ".DS_Store\n").unwrap();
    repo.write("dir/.DS_Store", "x");
    repo.write("dir/windows.txt", "one\r\ntwo\r\n");
    repo.write(".DS_Store", "x");
    repo.stage(&["dir/"]).unwrap();
    assert_eq!(repo.staged(), [entry("A", "dir/windows.txt")]);
    assert_eq!(repo.git(&["show", ":dir/windows.txt"]), "one\ntwo\n");
    let error = repo.stage(&[".DS_Store"]).unwrap_err().to_string();
    assert!(error.contains("ignore rules"), "{error}");
}

#[test]
fn renames_are_shown_and_unstaged_together() {
    let repo = Repo::new();
    repo.git(&["mv", "a.txt", "b.txt"]);
    let state = repo.state();
    assert_eq!(state.staged.len(), 1);
    assert_eq!(state.staged[0].status, "R");
    assert_eq!(state.staged[0].original_path.as_deref(), Some("a.txt"));
    repo.unstage(&["b.txt"]).unwrap();
    assert_eq!(repo.git(&["status", "--porcelain"]), " D a.txt\n?? b.txt\n");
    repo.stage(&["a.txt", "b.txt"]).unwrap();
    repo.commit("rename").unwrap();
    assert_eq!(repo.git(&["ls-files"]), "b.txt\n");
}

#[test]
fn binary_files_are_whole_or_nothing() {
    let repo = Repo::new();
    repo.write("image.png", [0, 1, 2, 255, 0]);
    repo.stage(&["image.png"]).unwrap();
    repo.commit("binary").unwrap();
    repo.write("image.png", [0, 9, 2, 255, 0]);
    let result =
        repo.service
            .apply_hunk(repo.root(), &repo.state().token, "image.png", "@@ ", false);
    assert!(matches!(result, Err(GitWriteError::HunkChanged)));
    repo.stage(&["image.png"]).unwrap();
    repo.commit("binary 2").unwrap();
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn conflicts_and_unfinished_merges_are_left_untouched() {
    let repo = Repo::new();
    repo.git(&["checkout", "-q", "-b", "side"]);
    repo.write("a.txt", "side\n");
    repo.git(&["commit", "-qam", "side"]);
    repo.git(&["checkout", "-q", "main"]);
    repo.write("a.txt", "main\n");
    repo.git(&["commit", "-qam", "main"]);
    assert!(!repo.try_git(&["merge", "side"]).0);
    repo.write("free.txt", "free\n");
    let stages = repo.git(&["ls-files", "-u"]);

    let state = repo.state();
    assert_eq!(state.conflicts, 1);
    assert_eq!(state.operation.as_deref(), Some("merge"));
    assert!(repo.stage(&["a.txt"]).is_err());
    assert!(repo.unstage(&["a.txt"]).is_err());
    repo.stage(&["free.txt"]).unwrap();
    assert!(repo.commit("no").is_err());
    assert_eq!(repo.git(&["ls-files", "-u"]), stages);

    repo.write("a.txt", "both\n");
    repo.git(&["add", "a.txt"]);
    let head = repo.head();
    let error = repo.commit("no").unwrap_err().to_string();
    assert!(error.contains("merge is in progress"), "{error}");
    assert_eq!(repo.head(), head);
    assert!(repo.root().join(".git/MERGE_HEAD").exists());
}

#[test]
fn unborn_and_detached_heads() {
    let repo = Repo::bare();
    repo.git(&["config", "user.name", "Ada"]);
    repo.git(&["config", "user.email", "ada@example.com"]);
    repo.write("a.txt", "a\n");
    repo.write("b.txt", "b\n");
    repo.stage(&["a.txt", "b.txt"]).unwrap();
    repo.unstage(&["b.txt"]).unwrap();
    assert_eq!(repo.staged(), [entry("A", "a.txt")]);
    let first = repo.commit("first").unwrap();
    assert!(repo.commit("empty").is_err());

    repo.git(&["checkout", "-q", "--detach"]);
    assert_eq!(repo.state().branch, None);
    repo.stage(&["b.txt"]).unwrap();
    let second = repo.commit("detached").unwrap();
    assert_eq!(repo.head(), second);
    assert_eq!(repo.git(&["rev-parse", "main"]).trim(), first);
}

#[test]
fn nested_repositories_are_refused_and_staged_submodules_are_shown() {
    let repo = Repo::new();
    let inner = repo.root().join("outer/inner");
    fs::create_dir_all(&inner).unwrap();
    let inner = inner.to_str().unwrap().to_owned();
    repo.git(&["-C", &inner, "init", "-q"]);
    repo.write("outer/inner/file", "x\n");
    repo.git(&["-C", &inner, "add", "."]);
    repo.git(&[
        "-C",
        &inner,
        "-c",
        "user.name=a",
        "-c",
        "user.email=a@b",
        "commit",
        "-qm",
        "inner",
    ]);
    assert!(repo.stage(&["outer/"]).is_err());
    assert!(repo.stage(&["outer/inner"]).is_err());
    assert!(repo.staged().is_empty());
    repo.git(&["-c", "advice.addEmbeddedRepo=false", "add", "outer/inner"]);
    repo.git(&["config", "diff.ignoreSubmodules", "all"]);
    assert_eq!(repo.staged(), [entry("A", "outer/inner")]);
}

#[test]
fn a_linked_worktree_commits_to_its_own_branch() {
    let repo = Repo::new();
    let parent = tempfile::tempdir().unwrap();
    let linked = parent.path().join("linked");
    repo.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "feature",
        linked.to_str().unwrap(),
    ]);
    let trust = GitTrustStore::new(repo.data.path());
    trust
        .grant(&trust.preview(&linked, &git_executable()).unwrap())
        .unwrap();
    repo.service.grant(&linked).unwrap();
    fs::write(linked.join("a.txt"), "linked\n").unwrap();
    let token = repo.service.state(&linked).unwrap().token;
    repo.service
        .stage(&linked, &token, &owned(&["a.txt"]))
        .unwrap();
    let state = repo.service.state(&linked).unwrap();
    assert_eq!(state.branch.as_deref(), Some("feature"));
    let main = repo.head();
    let result = repo
        .service
        .commit(&linked, &state.token, "linked", &GitIdentity::default())
        .unwrap();
    assert_eq!(repo.git(&["rev-parse", "feature"]).trim(), result.oid);
    assert_eq!(repo.head(), main);
}
