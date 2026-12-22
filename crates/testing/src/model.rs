//! Normalized, provider-neutral test model shared by providers, the Test
//! Service and the UI.
//!
//! All types derive `Debug`, `Clone`, `PartialEq`, `Eq`, `Serialize` and
//! `Deserialize`, and serialize with `camelCase` field names because the UI
//! consumes them. Durations and counts use integer milliseconds/counts and
//! coverage uses integer basis points so the model stays `Eq`-safe (no `f64`).

use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::PathBuf;

/// Kind of node in the normalized test tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TestItemKind {
    Provider,
    Root,
    File,
    Suite,
    Test,
}

/// Kind of provider run profile. `Debug` is a reserved capability: a provider
/// marks it unsupported until a DAP adapter exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TestProfileKind {
    Run,
    Watch,
    Coverage,
    Debug,
}

/// Lifecycle status of a test item or result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TestStatus {
    NotRun,
    Queued,
    Running,
    Passed,
    Skipped,
    Failed,
    Cancelled,
    Errored,
}

/// Project-relative source location for gutter markers and failure links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestLocation {
    pub file: PathBuf,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

/// A discoverable test root (project root or nested package/workspace root).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestRoot {
    pub id: String,
    pub provider_id: String,
    pub label: String,
    pub cwd: PathBuf,
    pub profiles: Vec<TestProfile>,
}

/// A provider run profile with capability gating and an optional reason when
/// unsupported (never silently substituted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestProfile {
    pub id: String,
    pub label: String,
    pub kind: TestProfileKind,
    pub supported: bool,
    pub reason: Option<String>,
}

/// A node in the test tree. Ids are stable across rediscovery: provider id +
/// root + project-relative file/target + full test name, never array index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestItem {
    pub id: String,
    pub root_id: String,
    pub parent_id: Option<String>,
    pub kind: TestItemKind,
    pub label: String,
    pub location: Option<TestLocation>,
    pub runnable: bool,
}

/// Provider/root metadata plus the flat tree of test items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestCatalog {
    pub roots: Vec<TestRoot>,
    pub items: Vec<TestItem>,
}

/// Selection a run request applies to one root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TestScope {
    All,
    #[serde(rename_all = "camelCase")]
    File {
        root_id: String,
        file: PathBuf,
    },
    #[serde(rename_all = "camelCase")]
    Items {
        root_id: String,
        item_ids: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    Failed {
        root_id: String,
        item_ids: Vec<String>,
    },
}

/// A UI- or agent-initiated request to run a scope with a profile. The root
/// id is authoritative for the root; the provider id validates the
/// root/provider relationship in the registry contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestRunRequest {
    pub provider_id: String,
    pub root_id: String,
    pub profile_id: String,
    pub scope: TestScope,
}

/// A normalized per-test result emitted by a parser or the service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub item_id: String,
    pub parent_id: Option<String>,
    pub suite_ids: Vec<String>,
    pub status: TestStatus,
    pub duration_ms: Option<u64>,
    pub failure_message: Option<String>,
    pub expected: Option<String>,
    pub actual: Option<String>,
    pub location: Option<TestLocation>,
    pub output: Option<String>,
}

/// Bounded integer counts for a finished run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestRunSummary {
    pub total: u32,
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub cancelled: u32,
    pub errored: u32,
    pub duration_ms: u64,
}

/// Coverage percentages represented as integer basis points (0..=10000) so
/// the model stays `Eq`-safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestCoverageSummary {
    pub statements_bps: Option<u32>,
    pub lines_bps: Option<u32>,
    pub branches_bps: Option<u32>,
    pub functions_bps: Option<u32>,
}

/// An exact argv command: program, args, cwd and extra environment entries.
/// Values are never interpolated through a shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestCommand {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    pub env: Vec<(OsString, OsString)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::Path;

    #[test]
    fn serializes_item_statuses_and_kinds_in_camel_case() {
        assert_eq!(
            serde_json::to_value(TestStatus::NotRun).unwrap(),
            json!("notRun")
        );
        assert_eq!(
            serde_json::to_value(TestStatus::Queued).unwrap(),
            json!("queued")
        );
        assert_eq!(
            serde_json::to_value(TestStatus::Errored).unwrap(),
            json!("errored")
        );
        assert_eq!(
            serde_json::to_value(TestItemKind::Suite).unwrap(),
            json!("suite")
        );
        assert_eq!(
            serde_json::to_value(TestProfileKind::Watch).unwrap(),
            json!("watch")
        );
        assert_eq!(
            serde_json::to_value(TestProfileKind::Coverage).unwrap(),
            json!("coverage")
        );
    }

    #[test]
    fn deserializes_statuses_from_camel_case_strings() {
        let status: TestStatus = serde_json::from_value(json!("notRun")).unwrap();
        assert_eq!(status, TestStatus::NotRun);
        let kind: TestItemKind = serde_json::from_value(json!("file")).unwrap();
        assert_eq!(kind, TestItemKind::File);
    }

    #[test]
    fn serializes_location_with_optional_line_and_column() {
        let full = TestLocation {
            file: Path::new("src/args.test.ts").to_path_buf(),
            line: Some(12),
            column: Some(4),
        };
        assert_eq!(
            serde_json::to_value(&full).unwrap(),
            json!({ "file": "src/args.test.ts", "line": 12, "column": 4 })
        );
        let unknown = TestLocation {
            file: Path::new("target").to_path_buf(),
            line: None,
            column: None,
        };
        assert_eq!(
            serde_json::to_value(&unknown).unwrap(),
            json!({ "file": "target", "line": null, "column": null })
        );
    }

    #[test]
    fn serializes_root_profile_and_item_with_camel_case_fields() {
        let profile = TestProfile {
            id: "default".to_owned(),
            label: "Run".to_owned(),
            kind: TestProfileKind::Run,
            supported: false,
            reason: Some("coverage package is not installed".to_owned()),
        };
        assert_eq!(
            serde_json::to_value(&profile).unwrap(),
            json!({
                "id": "default",
                "label": "Run",
                "kind": "run",
                "supported": false,
                "reason": "coverage package is not installed"
            })
        );
        let item = TestItem {
            id: "vitest:ui:src/args.test.ts:test name".to_owned(),
            root_id: "vitest:ui".to_owned(),
            parent_id: Some("vitest:ui:src/args.test.ts".to_owned()),
            kind: TestItemKind::Test,
            label: "test name".to_owned(),
            location: Some(TestLocation {
                file: Path::new("src/args.test.ts").to_path_buf(),
                line: Some(3),
                column: None,
            }),
            runnable: true,
        };
        let value = serde_json::to_value(&item).unwrap();
        assert_eq!(value["rootId"], "vitest:ui");
        assert_eq!(value["parentId"], "vitest:ui:src/args.test.ts");
        assert_eq!(value["kind"], "test");
        assert_eq!(value["runnable"], true);
    }

    #[test]
    fn serializes_run_request_with_all_scope_shapes() {
        let request = TestRunRequest {
            provider_id: "vitest".to_owned(),
            root_id: "vitest:ui".to_owned(),
            profile_id: "run".to_owned(),
            scope: TestScope::All,
        };
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            json!({
                "providerId": "vitest",
                "rootId": "vitest:ui",
                "profileId": "run",
                "scope": { "type": "all" }
            })
        );

        let file = TestScope::File {
            root_id: "vitest:ui".to_owned(),
            file: Path::new("src/args.test.ts").to_path_buf(),
        };
        assert_eq!(
            serde_json::to_value(&file).unwrap(),
            json!({ "type": "file", "rootId": "vitest:ui", "file": "src/args.test.ts" })
        );

        let items = TestScope::Items {
            root_id: "cargo:workspace".to_owned(),
            item_ids: vec!["a".to_owned(), "b".to_owned()],
        };
        assert_eq!(
            serde_json::to_value(&items).unwrap(),
            json!({ "type": "items", "rootId": "cargo:workspace", "itemIds": ["a", "b"] })
        );

        let failed = TestScope::Failed {
            root_id: "cargo:workspace".to_owned(),
            item_ids: vec!["b".to_owned()],
        };
        assert_eq!(
            serde_json::to_value(&failed).unwrap(),
            json!({ "type": "failed", "rootId": "cargo:workspace", "itemIds": ["b"] })
        );

        let round_trip: TestRunRequest = serde_json::from_value(json!({
            "providerId": "cargo",
            "rootId": "cargo:workspace",
            "profileId": "coverage",
            "scope": { "type": "failed", "rootId": "cargo:workspace", "itemIds": ["b"] }
        }))
        .unwrap();
        assert_eq!(round_trip.scope, failed);
        assert_eq!(round_trip.provider_id, "cargo");
    }

    #[test]
    fn serializes_result_summary_and_coverage_with_integer_measures() {
        let result = TestResult {
            item_id: "a::test_one".to_owned(),
            parent_id: Some("a::target".to_owned()),
            suite_ids: vec!["a::target".to_owned()],
            status: TestStatus::Failed,
            duration_ms: Some(1_250),
            failure_message: Some("assertion failed".to_owned()),
            expected: Some("1".to_owned()),
            actual: Some("2".to_owned()),
            location: None,
            output: None,
        };
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(value["itemId"], "a::test_one");
        assert_eq!(value["parentId"], "a::target");
        assert_eq!(value["suiteIds"], json!(["a::target"]));
        assert_eq!(value["status"], "failed");
        assert_eq!(value["durationMs"], 1_250);
        assert_eq!(value["failureMessage"], "assertion failed");

        let summary = TestRunSummary {
            total: 4,
            passed: 2,
            failed: 1,
            skipped: 1,
            cancelled: 0,
            errored: 0,
            duration_ms: 4_200,
        };
        assert_eq!(
            serde_json::to_value(summary).unwrap()["durationMs"],
            json!(4_200)
        );

        let coverage = TestCoverageSummary {
            statements_bps: Some(8_750),
            lines_bps: Some(9_000),
            branches_bps: None,
            functions_bps: Some(7_500),
        };
        let value = serde_json::to_value(coverage).unwrap();
        assert_eq!(
            value,
            json!({
                "statementsBps": 8_750,
                "linesBps": 9_000,
                "branchesBps": null,
                "functionsBps": 7_500
            })
        );
        assert_eq!(
            serde_json::from_value::<TestCoverageSummary>(value).unwrap(),
            coverage
        );
    }
}
