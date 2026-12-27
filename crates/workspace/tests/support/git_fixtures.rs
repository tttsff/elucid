use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

pub struct FakeGit {
    _directory: TempDir,
    pub executable: PathBuf,
    pub argv_log: PathBuf,
    pub env_log: PathBuf,
}

impl FakeGit {
    pub fn new(project_root: &Path, app_data: &Path) -> Self {
        Self::with_reported_root(project_root, project_root, app_data, true)
    }

    pub fn with_reported_root(
        project_root: &Path,
        reported_root: &Path,
        app_data: &Path,
        has_head: bool,
    ) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("git");
        let argv_log = directory.path().join("argv.log");
        let env_log = directory.path().join("env.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$@" >> '{argv}'
env >> '{env}'
case " $* " in
  *"rev-parse --show-toplevel"*) printf '%s\n' '{reported}' ;;
  *"rev-parse --verify HEAD"*) {head} ;;
  *"status --porcelain=v2"*) printf '1 change\n' ;;
  *"diff"*) printf 'diff --git a/a.ts b/a.ts\n' ;;
  *) printf 'unknown\n' ;;
esac
"#,
            argv = argv_log.display(),
            env = env_log.display(),
            reported = reported_root.display(),
            head = if has_head {
                "printf 'deadbeef\\n'".to_owned()
            } else {
                "exit 1".to_owned()
            },
        );
        let _ = project_root;
        let _ = app_data;
        fs::write(&executable, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self {
            _directory: directory,
            executable,
            argv_log,
            env_log,
        }
    }
}
