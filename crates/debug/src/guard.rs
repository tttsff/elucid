//! The adapter's private directory: its Unix socket, its temporary files and
//! a small guard script preloaded into the adapter process.

use std::io;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Elucid stops the adapter's process group itself. This covers the one case
/// where it cannot: Elucid was killed. The adapter then notices that its
/// parent is gone and takes the whole group, the debugged program included,
/// with it.
const GUARD_SCRIPT: &str = r#"'use strict'
const { isMainThread } = require('node:worker_threads')
if (isMainThread && /dapDebugServer\.js$/.test(process.argv[1] || '')) {
  const parent = process.ppid
  const gone = () => {
    if (process.ppid !== parent) return true
    try {
      process.kill(parent, 0)
      return false
    } catch (error) {
      return error.code === 'ESRCH'
    }
  }
  setInterval(() => {
    if (!gone()) return
    if (process.platform === 'win32') {
      require('node:child_process').spawnSync('taskkill', ['/PID', String(process.pid), '/T', '/F'])
    } else {
      process.kill(-process.pid, 'SIGKILL')
    }
  }, 1000).unref()
}
"#;

pub struct PrivateDir {
    dir: TempDir,
}

impl PrivateDir {
    pub fn create() -> io::Result<Self> {
        // `tempfile` creates the directory readable by this user only, which
        // also keeps other local users away from the socket inside it.
        let dir = tempfile::Builder::new().prefix("elucid-dbg-").tempdir()?;
        std::fs::write(dir.path().join("guard.js"), GUARD_SCRIPT)?;
        Ok(Self { dir })
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn guard_script(&self) -> PathBuf {
        self.dir.path().join("guard.js")
    }
}
