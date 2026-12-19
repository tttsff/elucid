use crate::inventory::{CodeError, ProjectFiles};
use crate::scan::{ScanPolicy, scan_project};
use std::path::Path;

/// Compatibility wrapper for callers that use the default scan policy.
pub fn load_project(root: &Path) -> Result<ProjectFiles, CodeError> {
    scan_project(root, &ScanPolicy::default())
}
