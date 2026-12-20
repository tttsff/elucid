//! Index job state, progress snapshots and report construction for one active project.

use engine_code::{
    ProjectFileInfo, ProjectFiles, ProjectWatcher, ScanCache, ScanError, ScanObserver,
    ScanProgress, ScanStage,
};
use engine_languages::ProviderCapabilities;
use engine_ucm::UcmOrigin;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum IndexRunState {
    #[default]
    Idle,
    Running,
    Ready,
    Cancelled,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexStage {
    Discovering,
    Extracting,
    Resolving,
    Persisting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    pub root: Option<String>,
    pub state: IndexRunState,
    pub stage: Option<IndexStage>,
    pub completed: usize,
    pub total: usize,
    pub files: usize,
    pub ucm_nodes: usize,
    pub ucm_edges: usize,
    pub indexed_at_ms: Option<i64>,
    pub started_at_ms: Option<i64>,
    pub finished_at_ms: Option<i64>,
    pub error: Option<String>,
    pub watcher_error: Option<String>,
    pub include_excluded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    pub id: String,
    pub version: String,
    pub origin: UcmOrigin,
    pub languages: Vec<String>,
    pub capabilities: ProviderCapabilities,
    pub nodes: usize,
    pub edges: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexReport {
    pub root: String,
    pub indexed_at_ms: Option<i64>,
    pub include_excluded: bool,
    pub files: Vec<ProjectFileInfo>,
    pub directories: Vec<String>,
    pub errors: Vec<ScanError>,
    pub providers: Vec<ProviderStatus>,
    pub ucm_nodes: usize,
    pub ucm_edges: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct RunningJob {
    pub(crate) token: u64,
    pub(crate) epoch: u64,
    pub(crate) cancel: Arc<AtomicBool>,
}

pub(crate) struct IndexRuntime {
    pub(crate) epoch: u64,
    pub(crate) next_token: u64,
    pub(crate) running: Option<RunningJob>,
    pub(crate) status: IndexStatus,
    pub(crate) cache: Option<Arc<Mutex<ScanCache>>>,
    pub(crate) watcher: Option<ProjectWatcher>,
    pub(crate) pending_watch: bool,
}

impl IndexRuntime {
    pub(crate) fn new() -> Self {
        Self {
            epoch: 0,
            next_token: 0,
            running: None,
            status: IndexStatus::default(),
            cache: None,
            watcher: None,
            pending_watch: false,
        }
    }

    pub(crate) fn begin(&mut self, new_project: bool) -> RunningJob {
        if let Some(previous) = self.running.take() {
            previous.cancel.store(true, Ordering::SeqCst);
        }
        if new_project {
            self.epoch = self.epoch.wrapping_add(1);
            self.watcher = None;
            self.cache = None;
        }
        self.pending_watch = false;
        self.next_token = self.next_token.wrapping_add(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let job = RunningJob {
            token: self.next_token,
            epoch: self.epoch,
            cancel: Arc::clone(&cancel),
        };
        self.running = Some(RunningJob {
            token: job.token,
            epoch: job.epoch,
            cancel,
        });
        job
    }

    pub(crate) fn is_current(&self, job: &RunningJob) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.token == job.token && running.epoch == job.epoch)
    }
}

pub(crate) struct JobObserver {
    runtime: Arc<Mutex<IndexRuntime>>,
    job: RunningJob,
}

impl JobObserver {
    pub(crate) fn new(runtime: Arc<Mutex<IndexRuntime>>, job: RunningJob) -> Self {
        Self { runtime, job }
    }
}

impl ScanObserver for JobObserver {
    fn progress(&self, progress: ScanProgress) {
        let Ok(mut runtime) = self.runtime.lock() else {
            return;
        };
        if !runtime.is_current(&self.job) {
            return;
        }
        runtime.status.stage = Some(match progress.stage {
            ScanStage::Discovering => IndexStage::Discovering,
            ScanStage::Extracting => IndexStage::Extracting,
            ScanStage::Resolving => IndexStage::Resolving,
        });
        runtime.status.completed = progress.completed;
        runtime.status.total = progress.total;
    }

    fn cancelled(&self) -> bool {
        if self.job.cancel.load(Ordering::SeqCst) {
            return true;
        }
        self.runtime
            .lock()
            .map(|runtime| !runtime.is_current(&self.job))
            .unwrap_or(true)
    }
}

pub(crate) fn build_index_report(
    index: &ProjectFiles,
    include_excluded: bool,
    indexed_at_ms: Option<i64>,
    directories: Vec<String>,
) -> IndexReport {
    let mut node_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for node in &index.ucm.nodes {
        if let Some(provider) = node
            .attributes
            .get("provider.id")
            .and_then(|value| value.as_str())
        {
            *node_counts.entry(provider).or_default() += 1;
        }
    }
    let mut edge_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for edge in &index.ucm.edges {
        if let Some(provider) = edge
            .attributes
            .get("provider.id")
            .and_then(|value| value.as_str())
        {
            *edge_counts.entry(provider).or_default() += 1;
        }
    }
    let providers = index
        .providers
        .iter()
        .map(|provider| ProviderStatus {
            id: provider.id.clone(),
            version: provider.version.clone(),
            origin: provider.origin,
            languages: provider.languages.clone(),
            capabilities: provider.capabilities,
            nodes: node_counts.get(provider.id.as_str()).copied().unwrap_or(0),
            edges: edge_counts.get(provider.id.as_str()).copied().unwrap_or(0),
        })
        .collect();
    IndexReport {
        root: index.root.to_string_lossy().into_owned(),
        indexed_at_ms,
        include_excluded,
        files: index.files.clone(),
        directories,
        errors: index.errors.clone(),
        providers,
        ucm_nodes: index.ucm.nodes.len(),
        ucm_edges: index.ucm.edges.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_status_uses_contract_field_and_enum_names() {
        let status = IndexStatus::default();
        let encoded = serde_json::to_value(&status).unwrap();
        assert_eq!(encoded["state"], "idle");
        assert!(encoded.get("watcherError").is_some());
        assert!(encoded.get("indexedAtMs").is_some());
        assert_eq!(
            serde_json::to_value(IndexStage::Persisting).unwrap(),
            serde_json::json!("persisting")
        );
    }

    #[test]
    fn index_report_uses_contract_field_names() {
        let report = IndexReport {
            root: "/repo".to_owned(),
            indexed_at_ms: Some(100),
            include_excluded: false,
            directories: vec!["web".to_owned(), "web/src".to_owned()],
            files: vec![ProjectFileInfo {
                relative_path: "web/src/App.tsx".to_owned(),
                language: Some("tsx".to_owned()),
                state: engine_code::FileState::Error,
                reason: Some(engine_code::FileReason {
                    code: engine_code::FileReasonCode::ParseError,
                    detail: Some("unexpected token".to_owned()),
                }),
                size: 42,
                file_hash: Some("abc123".to_owned()),
                encoding: Some("utf-8".to_owned()),
            }],
            errors: vec![],
            providers: vec![ProviderStatus {
                id: "tree-sitter".to_owned(),
                version: "0.1.0".to_owned(),
                origin: UcmOrigin::Grammar,
                languages: vec!["typescript".to_owned()],
                capabilities: ProviderCapabilities {
                    structure: true,
                    symbols: true,
                    references: true,
                    calls: true,
                    types: true,
                    docs: false,
                },
                nodes: 1,
                edges: 2,
            }],
            ucm_nodes: 3,
            ucm_edges: 4,
        };
        let encoded = serde_json::to_value(&report).unwrap();
        for key in [
            "root",
            "indexedAtMs",
            "includeExcluded",
            "files",
            "directories",
            "errors",
            "providers",
            "ucmNodes",
            "ucmEdges",
        ] {
            assert!(encoded.get(key).is_some(), "missing report field {key}");
        }
        let file = &encoded["files"][0];
        for key in [
            "relativePath",
            "language",
            "state",
            "reason",
            "size",
            "fileHash",
            "encoding",
        ] {
            assert!(file.get(key).is_some(), "missing file field {key}");
        }
        assert_eq!(file["state"], "error");
        assert_eq!(file["reason"]["code"], "parse_error");
        assert_eq!(file["reason"]["detail"], "unexpected token");
        let provider = &encoded["providers"][0];
        for key in [
            "id",
            "version",
            "origin",
            "languages",
            "capabilities",
            "nodes",
            "edges",
        ] {
            assert!(provider.get(key).is_some(), "missing provider field {key}");
        }
        for key in [
            "structure",
            "symbols",
            "references",
            "calls",
            "types",
            "docs",
        ] {
            assert!(
                provider["capabilities"].get(key).is_some(),
                "missing capability field {key}"
            );
        }
        assert_eq!(provider["capabilities"]["symbols"], true);
        assert_eq!(provider["origin"], "grammar");
    }

    #[test]
    fn beginning_a_new_project_invalidates_the_previous_job() {
        let mut runtime = IndexRuntime::new();
        let first = runtime.begin(true);
        assert!(runtime.is_current(&first));
        let second = runtime.begin(false);
        assert!(!runtime.is_current(&first));
        assert!(first.cancel.load(Ordering::SeqCst));
        assert!(runtime.is_current(&second));
        assert_ne!(first.token, second.token);
    }
}
