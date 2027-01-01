use crate::engine::{Engine, FileWriteRequest, SavedFile};
use crate::error::EngineError;
use engine_domain::{ActionId, Story};
use engine_evidence::{
    GeneratedStoryTest, StoryTestInput, StoryTestKind, StoryTestOptions, StoryTestPlaceholder,
    StoryTestRequestChoice, StoryTestRunner, StoryTestRunnerChoice, detect_test_setup,
    generate_story_test, next_free_relative_path,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryTestPreviewRequest {
    pub action_id: String,
    #[serde(flatten)]
    pub options: StoryTestOptions,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryTestPreview {
    pub path: String,
    pub suggested_path: String,
    pub content: String,
    pub diff: String,
    pub language: String,
    pub notes: Vec<String>,
    pub placeholders: Vec<StoryTestPlaceholder>,
    pub runners: Vec<StoryTestRunnerChoice>,
    pub requests: Vec<StoryTestRequestChoice>,
    pub earlier_count: usize,
    pub kind: StoryTestKind,
    pub runner: Option<StoryTestRunner>,
    pub path_taken: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryTestSaveRequest {
    pub path: String,
    pub content: String,
}

impl Engine {
    pub async fn preview_story_test(
        &self,
        request: StoryTestPreviewRequest,
    ) -> Result<StoryTestPreview, EngineError> {
        let action_id = ActionId::parse(&request.action_id)
            .map_err(|error| EngineError::StoryTest(error.to_string()))?;
        let root = self.story_test_root().await?;
        let selected = self.story(&action_id)?.ok_or_else(|| {
            EngineError::StoryTest("That action is no longer available.".to_owned())
        })?;
        let earlier = self.earlier_stories(&selected).await?;
        let port = self.story_test_port().await;
        let sources = source_paths(&selected);
        let setup = detect_test_setup(&root, &sources, port);
        let mut loaded = std::collections::HashMap::new();
        for story in std::iter::once(&selected).chain(earlier.iter()) {
            for story_step in &story.steps {
                for value in &story_step.step.values {
                    if let Ok(Some(payload)) = self.read_payload(&value.hash).await {
                        loaded.insert(value.hash.clone(), payload);
                    }
                }
            }
        }
        let payloads = |hash: &str| loaded.get(hash).cloned();
        let generated = generate_story_test(StoryTestInput {
            selected: &selected,
            earlier: &earlier,
            setup: &setup,
            options: &request.options,
            payloads: &payloads,
        })
        .map_err(|error| EngineError::StoryTest(error.to_string()))?;
        scan_draft(&generated.path, &generated.content)?;
        let path_taken = root.join(&generated.path).exists();
        let suggested_path = if path_taken {
            next_free_relative_path(&root, &generated.path)
        } else {
            generated.path.clone()
        };
        Ok(preview_from(generated, suggested_path, path_taken))
    }

    pub async fn save_story_test(
        &self,
        request: StoryTestSaveRequest,
    ) -> Result<SavedFile, EngineError> {
        let root = self.story_test_root().await?;
        scan_draft(&request.path, &request.content)?;
        if root.join(&request.path).exists() {
            let suggested = next_free_relative_path(&root, &request.path);
            return Err(EngineError::StoryTest(format!(
                "{} already exists. Save as {suggested} instead.",
                request.path
            )));
        }
        ensure_parent_folders(self, &request.path).await?;
        self.write_file(FileWriteRequest {
            path: request.path,
            content: request.content,
            expected_hash: None,
            create: true,
        })
        .await
    }

    async fn story_test_root(&self) -> Result<PathBuf, EngineError> {
        let state = self.inner.state.lock().await;
        state
            .project
            .as_ref()
            .map(|project| project.files.root.clone())
            .ok_or(EngineError::ProjectNotOpen)
    }

    async fn earlier_stories(&self, selected: &Story) -> Result<Vec<Story>, EngineError> {
        let actions = self.project_actions().await?;
        let mut stories = Vec::new();
        for action in actions {
            if action.id == selected.action.id {
                continue;
            }
            if action.session_id != selected.action.session_id {
                continue;
            }
            if action.started_at_ms >= selected.action.started_at_ms {
                continue;
            }
            if let Some(story) = self.story(&action.id)? {
                stories.push(story);
            }
        }
        Ok(stories)
    }

    async fn story_test_port(&self) -> Option<u16> {
        if let Ok(Some(session)) = self.session_status().await {
            if let Some(port) = session
                .nodes
                .iter()
                .flat_map(|node| node.ports.values().copied())
                .next()
            {
                return Some(port);
            }
        }
        let view = self.run_plan_view().await.ok()?;
        let plan = view.saved.or_else(|| {
            view.detected
                .and_then(|detected| detected.candidates.into_iter().next())
        })?;
        let preview = plan.preview.as_ref()?;
        let node = plan.nodes.iter().find(|node| node.id == preview.node_id)?;
        node.ports
            .iter()
            .find(|port| port.name == preview.port)
            .map(|port| port.preferred)
    }
}

fn preview_from(
    generated: GeneratedStoryTest,
    suggested_path: String,
    path_taken: bool,
) -> StoryTestPreview {
    let diff = new_file_diff(&suggested_path, &generated.content);
    StoryTestPreview {
        path: generated.path,
        suggested_path,
        content: generated.content,
        diff,
        language: generated.language,
        notes: generated.notes,
        placeholders: generated.placeholders,
        runners: generated.runners,
        requests: generated.requests,
        earlier_count: generated.earlier_count,
        kind: generated.kind,
        runner: generated.runner,
        path_taken,
    }
}

fn new_file_diff(path: &str, content: &str) -> String {
    let mut diff = format!("--- /dev/null\n+++ b/{path}\n");
    let lines: Vec<&str> = content.lines().collect();
    diff.push_str(&format!("@@ -0,0 +1,{} @@\n", lines.len().max(1)));
    if lines.is_empty() {
        diff.push_str("+\n");
    } else {
        for line in lines {
            diff.push('+');
            diff.push_str(line);
            diff.push('\n');
        }
    }
    diff
}

fn scan_draft(path: &str, content: &str) -> Result<(), EngineError> {
    match engine_secrets::scan_text(Some(path), content) {
        Ok(findings) if findings.is_empty() => Ok(()),
        Ok(_) => Err(EngineError::StoryTest(
            "The draft contains a value that looks like a secret, so it was not written."
                .to_owned(),
        )),
        Err(_) => Err(EngineError::StoryTest(
            "The draft could not be checked for secrets, so it was not written.".to_owned(),
        )),
    }
}

fn source_paths(story: &Story) -> Vec<String> {
    let mut paths = Vec::new();
    for source in &story.action.source_refs {
        paths.push(source.path.clone());
    }
    for story_step in &story.steps {
        if let Some(source) = &story_step.step.source {
            paths.push(source.path.clone());
        }
        if let Some(source) = &story_step.step.call_site {
            paths.push(source.path.clone());
        }
    }
    paths
}

async fn ensure_parent_folders(engine: &Engine, path: &str) -> Result<(), EngineError> {
    let relative = Path::new(path);
    let Some(parent) = relative.parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    let mut current = PathBuf::new();
    for component in parent.components() {
        current.push(component);
        let folder = current.to_string_lossy().replace('\\', "/");
        let root = engine.story_test_root().await?;
        if root.join(&folder).is_dir() {
            continue;
        }
        match engine.create_folder(&folder).await {
            Ok(_) => {}
            Err(EngineError::PathAlreadyExists(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
