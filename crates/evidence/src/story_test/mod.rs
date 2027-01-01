mod api;
mod browser;
mod recording;
mod safety;
mod setup;

use engine_domain::{Payload, Story};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use thiserror::Error;

pub use setup::{TestSetup, detect_test_setup};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoryTestKind {
    Browser,
    Api,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoryTestRunner {
    Playwright,
    Vitest,
    Jest,
    NodeTest,
    Pytest,
}

impl StoryTestRunner {
    pub fn id(self) -> &'static str {
        match self {
            Self::Playwright => "playwright",
            Self::Vitest => "vitest",
            Self::Jest => "jest",
            Self::NodeTest => "node_test",
            Self::Pytest => "pytest",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Playwright => "Playwright",
            Self::Vitest => "Vitest",
            Self::Jest => "Jest",
            Self::NodeTest => "node:test",
            Self::Pytest => "pytest",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryTestOptions {
    pub kind: StoryTestKind,
    #[serde(default)]
    pub runner: Option<StoryTestRunner>,
    #[serde(default = "default_true")]
    pub include_earlier: bool,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    #[serde(default)]
    pub request_step_id: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryTestPlaceholder {
    pub id: String,
    pub label: String,
    pub confidential: bool,
    pub env_var: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryTestRequestChoice {
    pub step_id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryTestRunnerChoice {
    pub id: StoryTestRunner,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedStoryTest {
    pub path: String,
    pub content: String,
    pub language: String,
    pub notes: Vec<String>,
    pub placeholders: Vec<StoryTestPlaceholder>,
    pub runners: Vec<StoryTestRunnerChoice>,
    pub requests: Vec<StoryTestRequestChoice>,
    pub earlier_count: usize,
    pub kind: StoryTestKind,
    pub runner: Option<StoryTestRunner>,
}

#[derive(Debug, Error)]
pub enum StoryTestError {
    #[error("{0}")]
    Invalid(String),
}

pub struct StoryTestInput<'a> {
    pub selected: &'a Story,
    pub earlier: &'a [Story],
    pub setup: &'a TestSetup,
    pub options: &'a StoryTestOptions,
    pub payloads: &'a dyn Fn(&str) -> Option<Payload>,
}

pub fn generate_story_test(
    input: StoryTestInput<'_>,
) -> Result<GeneratedStoryTest, StoryTestError> {
    match input.options.kind {
        StoryTestKind::Browser => browser::generate(input),
        StoryTestKind::Api => api::generate(input),
    }
}

pub fn next_free_relative_path(root: &Path, path: &str) -> String {
    if !root.join(path).exists() {
        return path.to_owned();
    }
    let (stem, ext) = split_test_name(path);
    for index in 2..1000 {
        let candidate = format!("{stem}-{index}{ext}");
        if !root.join(&candidate).exists() {
            return candidate;
        }
    }
    format!("{stem}-new{ext}")
}

fn split_test_name(path: &str) -> (String, String) {
    for marker in [".spec.", ".test."] {
        if let Some(index) = path.rfind(marker) {
            return (path[..index].to_owned(), path[index..].to_owned());
        }
    }
    match path.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_owned(), format!(".{ext}")),
        _ => (path.to_owned(), String::new()),
    }
}

pub fn slug_label(label: &str) -> String {
    let mut slug = String::new();
    for character in label.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "story".to_owned()
    } else {
        slug.to_owned()
    }
}

#[cfg(test)]
mod tests;
