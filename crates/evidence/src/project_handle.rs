use engine_code::ProjectFiles;
use std::sync::{Arc, RwLock};

/// A shared pointer to the latest committed project snapshot.
///
/// Sessions keep one handle for their whole lifetime. The Engine replaces the
/// snapshot after every successful index commit, so evidence resolution follows
/// the active project instead of freezing the snapshot that existed at session
/// start.
#[derive(Clone, Default)]
pub struct ProjectFilesHandle {
    inner: Arc<RwLock<Option<Arc<ProjectFiles>>>>,
}

impl ProjectFilesHandle {
    pub fn new(projects: Arc<ProjectFiles>) -> Self {
        Self {
            inner: Arc::new(RwLock::new(Some(projects))),
        }
    }

    pub fn current(&self) -> Option<Arc<ProjectFiles>> {
        self.inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn replace(&self, projects: Arc<ProjectFiles>) {
        *self
            .inner
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(projects);
    }

    pub fn clear(&self) {
        *self
            .inner
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}
