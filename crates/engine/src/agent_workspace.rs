//! Isolated copies of the open project for agent sessions that run beside
//! another turn. Each copy is a Git worktree on its own branch, with its own
//! reserved port and a saved run plan whose ports do not collide with the
//! project the user is editing.

use crate::engine::{
    Engine, FileWriteRequest, MAX_EDITABLE_FILE_BYTES, SavedFile, SourceContent,
    ensure_editable_location, file_content_hash, normalize_edit_relative_path, policy_data_dir,
};
use crate::error::EngineError;
use engine_launch::RunPlan;
use engine_store::AgentWorkspaceRecord;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const WORKTREE_TIMEOUT: Duration = Duration::from_secs(60);
const SYNC_FILE_LIMIT: u64 = 2 * 1024 * 1024;
const SYNC_TOTAL_LIMIT: u64 = 32 * 1024 * 1024;
const LIST_FILE_LIMIT: usize = 5_000;

#[derive(Debug, Clone)]
pub(crate) struct AgentWorkspace {
    pub root: PathBuf,
    pub port: Option<u16>,
    pub isolated: bool,
}

impl AgentWorkspace {
    pub(crate) fn shared(_session_id: &str, project_root: PathBuf) -> Self {
        Self {
            root: project_root,
            port: None,
            isolated: false,
        }
    }
}

impl Engine {
    /// Choose the folder this turn edits. A session that already has a copy
    /// keeps it. A turn that starts while another turn is running gets a new
    /// Git worktree. The first turn, running alone, keeps using the open project.
    pub(crate) async fn prepare_agent_workspace(
        &self,
        session_id: &str,
        project_root: &Path,
    ) -> Result<AgentWorkspace, EngineError> {
        if let Some(existing) = self.agent_store().agent_workspace(session_id)? {
            let root = PathBuf::from(&existing.workspace_root);
            if !root.is_dir() {
                return Err(EngineError::Agent(
                    "the isolated copy for this session is missing".to_owned(),
                ));
            }
            return Ok(AgentWorkspace {
                root,
                port: Some(existing.port),
                isolated: true,
            });
        }
        if self.agent_runtime().active_count() <= 1 {
            return Ok(AgentWorkspace::shared(
                session_id,
                project_root.to_path_buf(),
            ));
        }
        self.create_agent_workspace(session_id, project_root).await
    }

    pub(crate) fn session_workspace_root(
        &self,
        session_id: &str,
        project_root: &Path,
    ) -> Result<PathBuf, EngineError> {
        match self.agent_store().agent_workspace(session_id)? {
            Some(workspace) => Ok(PathBuf::from(workspace.workspace_root)),
            None => Ok(project_root.to_path_buf()),
        }
    }

    pub(crate) fn workspace_is_registered(&self, project_root: &Path, candidate: &Path) -> bool {
        let Ok(candidate) = candidate.canonicalize() else {
            return false;
        };
        let Ok(workspaces) = self
            .agent_store()
            .agent_workspaces_for_project(project_root)
        else {
            return false;
        };
        workspaces.iter().any(|workspace| {
            Path::new(&workspace.workspace_root)
                .canonicalize()
                .ok()
                .as_ref()
                == Some(&candidate)
        })
    }

    async fn create_agent_workspace(
        &self,
        session_id: &str,
        project_root: &Path,
    ) -> Result<AgentWorkspace, EngineError> {
        let project_root = project_root
            .canonicalize()
            .map_err(|error| EngineError::Agent(error.to_string()))?;
        if !is_git_repository(&project_root) {
            return Err(EngineError::Agent(
                "parallel agents need a Git repository so each session can use its own copy"
                    .to_owned(),
            ));
        }
        let data_dir = self.inner.data_dir.clone();
        let workspaces_dir = data_dir.join("agent-workspaces");
        fs::create_dir_all(&workspaces_dir)?;
        let root = workspaces_dir.join(session_id);
        if root.exists() {
            return Err(EngineError::Agent(
                "an isolated copy already exists for this session".to_owned(),
            ));
        }
        let short = session_id.chars().take(8).collect::<String>();
        let branch = format!("elucid/agent-{short}");
        let hooks = data_dir.join("git-empty-hooks");
        fs::create_dir_all(&hooks)?;
        let git = self.inner.git.executable.clone();
        let project_for_git = project_root.clone();
        let root_for_git = root.clone();
        let branch_for_git = branch.clone();
        let base_oid = tokio::task::spawn_blocking(move || {
            add_worktree(
                &git,
                &project_for_git,
                &root_for_git,
                &branch_for_git,
                &hooks,
            )
        })
        .await
        .map_err(|error| EngineError::Agent(error.to_string()))??;

        let root = root
            .canonicalize()
            .map_err(|error| EngineError::Agent(error.to_string()))?;
        let created = (|| {
            sync_working_tree(&self.inner.git.executable, &project_root, &root)?;
            write_base_manifest(&root)?;
            let port = reserve_port()?;
            self.save_workspace_run_plan(&project_root, &root, port)?;
            self.trust_workspace_git(&root)?;
            let record = AgentWorkspaceRecord {
                session_id: session_id.to_owned(),
                project_root: project_root.to_string_lossy().into_owned(),
                workspace_root: root.to_string_lossy().into_owned(),
                branch: branch.clone(),
                port,
                base_oid,
                created_at_ms: crate::agent::now_ms(),
            };
            self.agent_store().insert_agent_workspace(&record)?;
            Ok::<_, EngineError>(AgentWorkspace {
                root: root.clone(),
                port: Some(port),
                isolated: true,
            })
        })();
        if created.is_err() {
            let hooks = data_dir.join("git-empty-hooks");
            let _ = remove_worktree(
                &self.inner.git.executable,
                &project_root,
                &root,
                &hooks,
                true,
            );
            let _ = fs::remove_file(manifest_path(&root));
        }
        created
    }

    fn trust_workspace_git(&self, root: &Path) -> Result<(), EngineError> {
        let preview = self
            .inner
            .git
            .trust
            .preview(root, &self.inner.git.executable)
            .map_err(|error| EngineError::Agent(error.to_string()))?;
        self.inner
            .git
            .trust
            .grant(&preview)
            .map_err(|error| EngineError::Agent(error.to_string()))?;
        Ok(())
    }

    fn save_workspace_run_plan(
        &self,
        project_root: &Path,
        workspace_root: &Path,
        port: u16,
    ) -> Result<(), EngineError> {
        let Some(json) = self.retention_store().load_run_plan(project_root)? else {
            return Ok(());
        };
        let mut plan: RunPlan = serde_json::from_str(&json)
            .map_err(|error| EngineError::RunPlanInvalid(error.to_string()))?;
        rewrite_plan_ports(&mut plan, port);
        let project_text = project_root.to_string_lossy();
        let workspace_text = workspace_root.to_string_lossy();
        for node in &mut plan.nodes {
            if node.cwd == project_text || node.cwd.is_empty() {
                node.cwd = workspace_text.clone().into_owned();
            }
            node.env
                .entry("PORT".to_owned())
                .or_insert_with(|| port.to_string());
        }
        for step in &mut plan.prep {
            if step.cwd == project_text {
                step.cwd = workspace_text.clone().into_owned();
            }
        }
        let json = serde_json::to_string(&plan)
            .map_err(|error| EngineError::RunPlanInvalid(error.to_string()))?;
        self.retention_store()
            .save_run_plan(workspace_root, &json)?;
        Ok(())
    }

    pub(crate) async fn read_agent_file(
        &self,
        workspace: &Path,
        relative_path: &str,
    ) -> Result<SourceContent, EngineError> {
        if self.workspace_is_open_project(workspace).await {
            return self.read_file(relative_path).await;
        }
        let state = self.inner.state.lock().await;
        if state.project.is_none() {
            return Err(EngineError::ProjectNotOpen);
        }
        drop(state);
        read_workspace_file(workspace, &policy_data_dir(&self.inner), relative_path)
    }

    pub(crate) async fn write_agent_file(
        &self,
        workspace: &Path,
        request: FileWriteRequest,
    ) -> Result<SavedFile, EngineError> {
        if self.workspace_is_open_project(workspace).await {
            return self.write_file(request).await;
        }
        let state = self.inner.state.lock().await;
        if state.project.is_none() {
            return Err(EngineError::ProjectNotOpen);
        }
        drop(state);
        write_workspace_file(workspace, &policy_data_dir(&self.inner), request)
    }

    pub(crate) async fn delete_agent_file(
        &self,
        workspace: &Path,
        relative_path: &str,
        expected_hash: &str,
    ) -> Result<(), EngineError> {
        if self.workspace_is_open_project(workspace).await {
            return self.delete_file(relative_path, expected_hash).await;
        }
        let state = self.inner.state.lock().await;
        if state.project.is_none() {
            return Err(EngineError::ProjectNotOpen);
        }
        drop(state);
        delete_workspace_file(
            workspace,
            &policy_data_dir(&self.inner),
            relative_path,
            expected_hash,
        )
    }

    async fn workspace_is_open_project(&self, workspace: &Path) -> bool {
        let Ok(workspace) = workspace.canonicalize() else {
            return false;
        };
        self.active_project_root()
            .await
            .and_then(|root| root.canonicalize().ok())
            .is_some_and(|root| root == workspace)
    }

    pub(crate) fn list_agent_files(
        &self,
        workspace: &Path,
        prefix: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<String>, usize), EngineError> {
        let mut files = Vec::new();
        collect_files(workspace, workspace, &mut files)?;
        files.retain(|path| {
            prefix.is_none_or(|prefix| prefix.is_empty() || path.starts_with(prefix))
        });
        files.sort();
        let total = files.len();
        files.truncate(limit);
        Ok((files, total))
    }

    pub(crate) fn search_agent_files(
        &self,
        workspace: &Path,
        query: &str,
        limit: usize,
    ) -> Result<Vec<(String, usize, String)>, EngineError> {
        let mut files = Vec::new();
        collect_files(workspace, workspace, &mut files)?;
        let needle = query.to_lowercase();
        let mut hits = Vec::new();
        for path in files {
            if hits.len() >= limit {
                break;
            }
            let absolute = workspace.join(&path);
            let Ok(bytes) = fs::read(&absolute) else {
                continue;
            };
            if bytes.len() as u64 > MAX_EDITABLE_FILE_BYTES || bytes.contains(&0) {
                continue;
            }
            let Ok(content) = String::from_utf8(bytes) else {
                continue;
            };
            for (index, line) in content.lines().enumerate() {
                if line.to_lowercase().contains(&needle) {
                    hits.push((path.clone(), index + 1, line.trim().to_owned()));
                    if hits.len() >= limit {
                        break;
                    }
                }
            }
        }
        Ok(hits)
    }

    /// Copy an isolated session's changes back into the open project.
    /// A path is refused when the project file no longer matches the copy
    /// that existed when the isolated workspace was created.
    pub async fn agent_apply_workspace(
        &self,
        session_id: &str,
    ) -> Result<Vec<String>, EngineError> {
        if self.agent_runtime().active_count() > 0 {
            return Err(EngineError::Agent(
                "stop running agents before applying a copy".to_owned(),
            ));
        }
        let (session, project_root) = self.agent_project_session(session_id).await?;
        let Some(workspace) = self.agent_store().agent_workspace(&session.id)? else {
            return Err(EngineError::Agent(
                "this session is not using an isolated copy".to_owned(),
            ));
        };
        let workspace_root = PathBuf::from(&workspace.workspace_root);
        let manifest = read_base_manifest(&workspace_root)?;
        let changed = changed_paths(
            &self.inner.git.executable,
            &workspace_root,
            &workspace.base_oid,
        )?;
        let _guard = self.agent_project_guard(&project_root).await?;
        let mut planned = Vec::new();
        for path in changed {
            let current_project = read_optional(&project_root, &path)?;
            let current_copy = read_optional(&workspace_root, &path)?;
            let base = manifest.get(&path).cloned();
            if current_project == current_copy {
                continue;
            }
            let project_matches_base = match (&current_project, &base) {
                (None, None) => true,
                (Some(bytes), Some(hash)) => file_content_hash(bytes) == *hash,
                _ => false,
            };
            if !project_matches_base {
                return Err(EngineError::Agent(format!(
                    "cannot apply {path}: the project file changed after this copy was made"
                )));
            }
            if let Some(bytes) = &current_copy
                && std::str::from_utf8(bytes).is_err()
            {
                return Err(EngineError::Agent(format!(
                    "cannot apply {path}: the copy is not text"
                )));
            }
            planned.push((path, current_project, current_copy));
        }
        let mut applied = Vec::new();
        for (path, current_project, current_copy) in planned {
            match current_copy {
                Some(bytes) => {
                    let content = String::from_utf8(bytes).expect("checked above");
                    let expected = current_project
                        .as_ref()
                        .map(|bytes| file_content_hash(bytes));
                    self.write_file(FileWriteRequest {
                        path: path.clone(),
                        content,
                        expected_hash: expected,
                        create: current_project.is_none(),
                    })
                    .await?;
                }
                None => {
                    if let Some(bytes) = current_project {
                        self.delete_file(&path, &file_content_hash(&bytes)).await?;
                    }
                }
            }
            applied.push(path);
        }
        Ok(applied)
    }

    pub(crate) fn remove_agent_workspace(&self, session_id: &str) -> Result<(), EngineError> {
        let Some(workspace) = self.agent_store().agent_workspace(session_id)? else {
            return Ok(());
        };
        let root = PathBuf::from(&workspace.workspace_root);
        let project = PathBuf::from(&workspace.project_root);
        if root.is_dir()
            && workspace_is_dirty(&self.inner.git.executable, &root)?
            && !copy_matches_project(
                &self.inner.git.executable,
                &project,
                &root,
                &workspace.base_oid,
            )?
        {
            return Err(EngineError::Agent(
                "apply or discard this session's copy before deleting the session".to_owned(),
            ));
        }
        if root.exists() {
            let git = self.inner.git.executable.clone();
            let hooks = self.inner.data_dir.join("git-empty-hooks");
            remove_worktree(&git, &project, &root, &hooks, true)?;
            let _ = git_stdout(&git, &project, &hooks, &["branch", "-D", &workspace.branch]);
        }
        let _ = fs::remove_file(manifest_path(&root));
        let _ = self
            .retention_store()
            .delete_run_plan(Path::new(&workspace.workspace_root));
        self.agent_store().delete_agent_workspace(session_id)?;
        Ok(())
    }
}

fn rewrite_plan_ports(plan: &mut RunPlan, port: u16) {
    let mut next = port;
    for node in &mut plan.nodes {
        for spec in &mut node.ports {
            spec.preferred = next;
            next = next.saturating_add(1);
        }
    }
}

fn reserve_port() -> Result<u16, EngineError> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|error| EngineError::Agent(format!("could not reserve a port: {error}")))?;
    let port = listener
        .local_addr()
        .map_err(|error| EngineError::Agent(error.to_string()))?
        .port();
    Ok(port)
}

fn is_git_repository(root: &Path) -> bool {
    root.join(".git").exists()
}

fn add_worktree(
    git: &Path,
    project: &Path,
    destination: &Path,
    branch: &str,
    hooks: &Path,
) -> Result<String, EngineError> {
    let base = git_stdout(git, project, hooks, &["rev-parse", "HEAD"])?;
    let destination_text = destination.to_string_lossy().into_owned();
    git_stdout(
        git,
        project,
        hooks,
        &["worktree", "add", "-b", branch, &destination_text, "HEAD"],
    )?;
    Ok(base.trim().to_owned())
}

fn remove_worktree(
    git: &Path,
    project: &Path,
    destination: &Path,
    hooks: &Path,
    force: bool,
) -> Result<(), EngineError> {
    let destination_text = destination.to_string_lossy().into_owned();
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&destination_text);
    git_stdout(git, project, hooks, &args)?;
    Ok(())
}

fn copy_matches_project(
    git: &Path,
    project: &Path,
    workspace: &Path,
    base_oid: &str,
) -> Result<bool, EngineError> {
    for path in changed_paths(git, workspace, base_oid)? {
        if read_optional(project, &path)? != read_optional(workspace, &path)? {
            return Ok(false);
        }
    }
    Ok(true)
}

struct PorcelainPath {
    code: String,
    path: String,
    original: Option<String>,
}

fn parse_porcelain_z(status: &str) -> Vec<PorcelainPath> {
    let mut parts = status.split('\0').filter(|part| !part.is_empty());
    let mut paths = Vec::new();
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let code = entry[..2].to_owned();
        let path = entry[3..].to_owned();
        let original = if code.starts_with('R') || code.starts_with('C') {
            parts.next().map(str::to_owned)
        } else {
            None
        };
        paths.push(PorcelainPath {
            code,
            path,
            original,
        });
    }
    paths
}

fn workspace_is_dirty(git: &Path, root: &Path) -> Result<bool, EngineError> {
    let hooks = root.join(".git-hooks-unused");
    let status = git_stdout(
        git,
        root,
        &hooks,
        &["status", "--porcelain", "--untracked-files=normal"],
    )?;
    Ok(!status.trim().is_empty())
}

fn changed_paths(git: &Path, root: &Path, base_oid: &str) -> Result<Vec<String>, EngineError> {
    let hooks = root.join(".git-hooks-unused");
    let mut paths = Vec::new();
    let diff = git_stdout(git, root, &hooks, &["diff", "--name-only", base_oid])?;
    for line in diff.lines() {
        if !line.is_empty() {
            paths.push(line.to_owned());
        }
    }
    let status = git_stdout(
        git,
        root,
        &hooks,
        &["status", "--porcelain", "-z", "--untracked-files=all"],
    )?;
    for entry in parse_porcelain_z(&status) {
        if !entry.path.is_empty() && !paths.iter().any(|existing| existing == &entry.path) {
            paths.push(entry.path);
        }
        if let Some(original) = entry.original
            && !original.is_empty()
            && !paths.iter().any(|existing| existing == &original)
        {
            paths.push(original);
        }
    }
    paths.sort();
    Ok(paths)
}

fn git_stdout(git: &Path, cwd: &Path, hooks: &Path, args: &[&str]) -> Result<String, EngineError> {
    let mut command = Command::new(git);
    command
        .arg("-c")
        .arg(format!("core.hooksPath={}", hooks.display()))
        .args(args)
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = command
        .output()
        .map_err(|error| EngineError::Agent(format!("Git could not start: {error}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(EngineError::Agent(format!(
            "Git {} failed: {}",
            args.first().copied().unwrap_or("command"),
            stderr.trim()
        )));
    }
    let _ = WORKTREE_TIMEOUT;
    String::from_utf8(output.stdout)
        .map_err(|_| EngineError::Agent("Git output was not text".to_owned()))
}

fn sync_working_tree(git: &Path, project: &Path, workspace: &Path) -> Result<(), EngineError> {
    let hooks = workspace.join(".git-hooks-unused");
    let status = git_stdout(
        git,
        project,
        &hooks,
        &["status", "--porcelain", "-z", "--untracked-files=all"],
    )?;
    let mut copied = 0_u64;
    for entry in parse_porcelain_z(&status) {
        if let Some(original) = &entry.original
            && !original.contains("..")
        {
            let old = workspace.join(original);
            if old.is_file() && !project.join(original).exists() {
                let _ = fs::remove_file(&old);
            }
        }
        let code = entry.code.as_str();
        let path = entry.path.as_str();
        if path.is_empty() || path.contains("..") {
            continue;
        }
        let source = project.join(path);
        let destination = workspace.join(path);
        if code.contains('D') || !source.exists() {
            if destination.is_file() {
                let _ = fs::remove_file(&destination);
            }
            continue;
        }
        let metadata = fs::symlink_metadata(&source)?;
        if !metadata.is_file() || metadata.len() > SYNC_FILE_LIMIT {
            continue;
        }
        copied = copied.saturating_add(metadata.len());
        if copied > SYNC_TOTAL_LIMIT {
            return Err(EngineError::Agent(
                "the uncommitted project changes are too large to copy into an isolated workspace"
                    .to_owned(),
            ));
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&source, &destination)?;
    }
    Ok(())
}

fn write_base_manifest(root: &Path) -> Result<(), EngineError> {
    let mut files = Vec::new();
    collect_files(root, root, &mut files)?;
    let mut manifest = BTreeMap::new();
    for path in files {
        let bytes = fs::read(root.join(&path))?;
        manifest.insert(path, file_content_hash(&bytes));
    }
    let json =
        serde_json::to_vec(&manifest).map_err(|error| EngineError::Agent(error.to_string()))?;
    fs::write(manifest_path(root), json)?;
    Ok(())
}

fn read_base_manifest(root: &Path) -> Result<BTreeMap<String, String>, EngineError> {
    let bytes = fs::read(manifest_path(root)).map_err(|error| {
        EngineError::Agent(format!("the copy's starting snapshot is missing: {error}"))
    })?;
    serde_json::from_slice(&bytes).map_err(|error| EngineError::Agent(error.to_string()))
}

fn manifest_path(root: &Path) -> PathBuf {
    // The manifest sits beside the worktree, not inside it, so Git never sees it.
    root.parent().unwrap_or(root).join(format!(
        "{}.manifest.json",
        root.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("workspace")
    ))
}

fn read_optional(root: &Path, relative: &str) -> Result<Option<Vec<u8>>, EngineError> {
    let path = root.join(relative);
    match fs::read(&path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn collect_files(
    root: &Path,
    directory: &Path,
    files: &mut Vec<String>,
) -> Result<(), EngineError> {
    if files.len() >= LIST_FILE_LIMIT {
        return Ok(());
    }
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(_) => return Ok(()),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            collect_files(root, &path, files)?;
        } else if metadata.is_file()
            && let Ok(relative) = path.strip_prefix(root)
        {
            files.push(relative_path_text(relative));
            if files.len() >= LIST_FILE_LIMIT {
                return Ok(());
            }
        }
    }
    Ok(())
}

fn relative_path_text(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn workspace_location_ok(
    canonical: &Path,
    workspace: &Path,
    data_dir: &Path,
    raw_path: &str,
) -> Result<(), EngineError> {
    if canonical.starts_with(data_dir) && !canonical.starts_with(workspace) {
        return Err(EngineError::FilePathProtected(raw_path.to_owned()));
    }
    // Reuse the project checks, but the data directory itself is allowed when
    // the file is inside this workspace copy.
    if canonical.starts_with(workspace) {
        if let Ok(relative) = canonical.strip_prefix(workspace)
            && relative.components().any(|component| {
                matches!(
                    component,
                    Component::Normal(name) if matches!(name.to_str(), Some(".git" | ".hg" | ".svn"))
                )
            })
        {
            return Err(EngineError::FilePathProtected(raw_path.to_owned()));
        }
        return Ok(());
    }
    ensure_editable_location(canonical, workspace, data_dir, raw_path)
}

fn read_workspace_file(
    workspace: &Path,
    data_dir: &Path,
    relative_path: &str,
) -> Result<SourceContent, EngineError> {
    let root = workspace.canonicalize()?;
    let relative = normalize_edit_relative_path(relative_path)?;
    let candidate = root.join(&relative);
    let canonical = candidate
        .canonicalize()
        .map_err(|_| EngineError::FileNotFound(relative_path.to_owned()))?;
    workspace_location_ok(&canonical, &root, data_dir, relative_path)?;
    let metadata = fs::metadata(&canonical)?;
    if !metadata.is_file() {
        return Err(EngineError::FileNotRegular(relative_path.to_owned()));
    }
    if metadata.len() > MAX_EDITABLE_FILE_BYTES {
        return Err(EngineError::FileTooLarge(relative_path.to_owned()));
    }
    let bytes = fs::read(&canonical)?;
    if bytes.contains(&0) {
        return Err(EngineError::FileNotText(relative_path.to_owned()));
    }
    let content = String::from_utf8(bytes.clone())
        .map_err(|_| EngineError::FileNotText(relative_path.to_owned()))?;
    Ok(SourceContent {
        path: relative_path_text(&relative),
        content,
        file_hash: file_content_hash(&bytes),
    })
}

fn write_workspace_file(
    workspace: &Path,
    data_dir: &Path,
    request: FileWriteRequest,
) -> Result<SavedFile, EngineError> {
    let root = workspace.canonicalize()?;
    let relative = normalize_edit_relative_path(&request.path)?;
    let content = request.content.as_bytes();
    if content.contains(&0) {
        return Err(EngineError::FileNotText(request.path));
    }
    if content.len() as u64 > MAX_EDITABLE_FILE_BYTES {
        return Err(EngineError::FileTooLarge(request.path));
    }
    let candidate = root.join(&relative);
    if request.create {
        if candidate.exists() {
            return Err(EngineError::FileAlreadyExists(request.path));
        }
        if let Some(parent) = candidate.parent() {
            let parent = parent
                .canonicalize()
                .map_err(|_| EngineError::FileNotFound(request.path.clone()))?;
            workspace_location_ok(&parent, &root, data_dir, &request.path)?;
        }
        fs::write(&candidate, content)?;
    } else {
        let canonical = candidate
            .canonicalize()
            .map_err(|_| EngineError::FileNotFound(request.path.clone()))?;
        workspace_location_ok(&canonical, &root, data_dir, &request.path)?;
        let Some(expected) = request.expected_hash.as_deref() else {
            return Err(EngineError::FileExpectedHashRequired(request.path));
        };
        let current = fs::read(&canonical)?;
        if !file_content_hash(&current).eq_ignore_ascii_case(expected) {
            return Err(EngineError::FileChanged(request.path));
        }
        let temp = canonical.with_extension("elucid-tmp");
        {
            let mut file = fs::File::create(&temp)?;
            file.write_all(content)?;
            file.sync_all()?;
        }
        fs::rename(&temp, &canonical)?;
    }
    Ok(SavedFile {
        path: relative_path_text(&relative),
        file_hash: file_content_hash(content),
    })
}

fn delete_workspace_file(
    workspace: &Path,
    data_dir: &Path,
    relative_path: &str,
    expected_hash: &str,
) -> Result<(), EngineError> {
    let root = workspace.canonicalize()?;
    let relative = normalize_edit_relative_path(relative_path)?;
    let candidate = root.join(&relative);
    let canonical = candidate
        .canonicalize()
        .map_err(|_| EngineError::FileNotFound(relative_path.to_owned()))?;
    workspace_location_ok(&canonical, &root, data_dir, relative_path)?;
    let current = fs::read(&canonical)?;
    if !file_content_hash(&current).eq_ignore_ascii_case(expected_hash) {
        return Err(EngineError::FileChanged(relative_path.to_owned()));
    }
    fs::remove_file(&canonical)?;
    Ok(())
}
