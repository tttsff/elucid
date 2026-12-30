//! Generic CTRF test-command provider and strict CTRF 0.3 parsing.
//!
//! Commands come from the read-only project file `.engine/tests.json`
//! (version 1). The provider never runs commands during discovery and never
//! creates, modifies or deletes the config, report or coverage files. Report
//! and coverage paths are project-root-relative and confined to
//! `.engine/test-reports/`. Command argv is literal; there is no shell,
//! glob, environment or network resolution and no auto-install.
//!
//! Run results come from the CTRF report the configured command writes. The
//! report parser is pure apart from location metadata checks (never source
//! reads) and exposes the CTRF 0.3 tests/suites/locations/durations/messages
//! mapping plus run-level errors. Freshness (report changed since the
//! pre-run snapshot and newer than the run start) is enforced by the
//! provider-neutral collector in `provider.rs`, not by this parser.

use crate::model::{
    TestCatalog, TestCommand, TestCoverageSummary, TestItem, TestItemKind, TestLocation,
    TestProfile, TestProfileKind, TestResult, TestRoot, TestScope, TestStatus,
};
use crate::process::CommandExit;
use crate::provider::{
    CommandRunner, MAX_BOUNDED_TEXT_BYTES, MAX_TEST_ARTIFACT_BYTES, TestError, TestOutputParser,
    TestPlan, TestPlanContext, TestProvider, bound_text,
};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};

/// Stable provider id.
pub const PROVIDER_ID: &str = "ctrf";
/// Human-readable provider label.
pub const PROVIDER_LABEL: &str = "CTRF";
/// The only in-project directory CTRF reports and coverage files may use.
pub const CTRF_REPORT_DIR: &str = ".engine/test-reports";

const CONFIG_RELATIVE_PATH: &str = ".engine/tests.json";
const MAX_CONFIG_BYTES: usize = 1024 * 1024;
const MAX_TESTS: usize = 100_000;
const MAX_NAME_BYTES: usize = 4 * 1024;
const MAX_EXPECTED_BYTES: usize = 128 * 1024;
const UNLOCATED_FILE_ID: &str = "@unlocated";
const NO_FILE_LABEL: &str = "(no file)";
const DEBUG_REASON: &str = "no debug adapter (DAP) is configured for the CTRF provider in phase 2B";
const NO_COVERAGE_REASON: &str = "no coverage report is declared in .engine/tests.json";

// ---------------------------------------------------------------------------
// Provider
// ---------------------------------------------------------------------------

/// The generic CTRF provider. It is bound to one project root because the
/// `TestProvider` trait only passes the project root to `roots()`.
#[derive(Debug, Clone)]
pub struct CtrfProvider {
    project_root: PathBuf,
}

impl CtrfProvider {
    #[must_use]
    pub fn new(project_root: impl Into<PathBuf>) -> Self {
        Self {
            project_root: project_root.into(),
        }
    }

    fn load(&self) -> Result<Option<LoadedConfig>, TestError> {
        load_config(&self.project_root)
    }
}

impl TestProvider for CtrfProvider {
    fn id(&self) -> &'static str {
        PROVIDER_ID
    }

    fn label(&self) -> &'static str {
        PROVIDER_LABEL
    }

    /// One root per configured command. Missing config means no roots; an
    /// invalid config is a visible provider error (never an empty catalog).
    fn roots(&self, _project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
        let Some(config) = self.load()? else {
            return Ok(Vec::new());
        };
        Ok(config
            .commands
            .into_iter()
            .map(|command| TestRoot {
                id: command.root_id,
                provider_id: PROVIDER_ID.to_owned(),
                label: command.label,
                cwd: command.cwd,
                profiles: profiles(command.coverage.is_some()),
            })
            .collect())
    }

    /// Discovery never runs commands. A missing report yields the root item
    /// only; an existing report must be valid and populates the command's
    /// items without statuses. Old reports are read (no freshness gate here).
    fn discover(
        &self,
        root: &TestRoot,
        _runner: &dyn CommandRunner,
    ) -> Result<TestCatalog, TestError> {
        let Some(config) = self.load()? else {
            return Err(provider_error(format!(
                "command for root '{}' is not configured in .engine/tests.json",
                root.id
            )));
        };
        let command = lookup_command(&config, root)?;
        let root_item = root_item(root);
        let report_error = |message: String| {
            provider_error(format!(
                "{}: {message}",
                artifact_label(&config.project_root, &command.report)
            ))
        };

        match resolve_ctrf_artifact(&config.project_root, &command.report) {
            Ok(None) => Ok(TestCatalog {
                roots: vec![root.clone()],
                items: vec![root_item],
            }),
            Ok(Some(path)) => {
                let json =
                    read_bounded_utf8(&path, MAX_TEST_ARTIFACT_BYTES).map_err(report_error)?;
                let report = parse_ctrf_report(&root.id, &config.project_root, &command.cwd, &json)
                    .map_err(|error| report_error(error_message(error)))?;
                let mut items = vec![root_item];
                items.extend(report.items);
                Ok(TestCatalog {
                    roots: vec![root.clone()],
                    items,
                })
            }
            Err(message) => Err(report_error(message)),
        }
    }

    /// Plan one exact argv command. Only `All` and `Items == [root.id]` are
    /// supported; file/suite/test/failed scopes fail visibly instead of
    /// silently running the whole command. Coverage shares the Run argv and
    /// adds the declared coverage artifact. `context.report_dir` is ignored:
    /// the configured project paths are the only report locations.
    fn plan(
        &self,
        root: &TestRoot,
        profile: &TestProfile,
        scope: &TestScope,
        _context: &TestPlanContext,
    ) -> Result<TestPlan, TestError> {
        let Some(config) = self.load()? else {
            return Err(provider_error(format!(
                "command for root '{}' is not configured in .engine/tests.json",
                root.id
            )));
        };
        let command = lookup_command(&config, root)?;
        let cwd_is_dir = fs::metadata(&command.cwd)
            .map(|metadata| metadata.is_dir())
            .unwrap_or(false);
        if !cwd_is_dir {
            return Err(provider_error(format!(
                "command '{}' cwd '{}' does not exist or is not a directory",
                command.id,
                command.cwd.display()
            )));
        }
        validate_profile(command, root, profile)?;
        validate_scope(root, scope)?;

        let coverage_report = if profile.kind == TestProfileKind::Coverage {
            command.coverage.clone()
        } else {
            None
        };
        Ok(TestPlan {
            commands: vec![TestCommand {
                program: OsString::from(&command.program),
                args: command.args.iter().map(OsString::from).collect(),
                cwd: command.cwd.clone(),
                env: Vec::new(),
            }],
            parser: Box::new(CtrfNoopParser),
            report_paths: vec![command.report.clone()],
            coverage_report,
        })
    }
}

#[derive(Debug, Default)]
struct CtrfNoopParser;

impl TestOutputParser for CtrfNoopParser {
    fn feed(&mut self, _chunk: &str) -> Vec<TestResult> {
        Vec::new()
    }

    /// CTRF results come from the post-exit report collector. The stream
    /// parser never fabricates a pass or a failure.
    fn finish(&mut self, _exit: &CommandExit) -> Result<Vec<TestResult>, TestError> {
        Ok(Vec::new())
    }
}

fn root_item(root: &TestRoot) -> TestItem {
    TestItem {
        id: root.id.clone(),
        root_id: root.id.clone(),
        parent_id: None,
        kind: TestItemKind::Root,
        label: root.label.clone(),
        location: None,
        runnable: true,
    }
}

fn profiles(has_coverage: bool) -> Vec<TestProfile> {
    vec![
        TestProfile {
            id: "run".to_owned(),
            label: "Run".to_owned(),
            kind: TestProfileKind::Run,
            supported: true,
            reason: None,
        },
        TestProfile {
            id: "watch".to_owned(),
            label: "Watch".to_owned(),
            kind: TestProfileKind::Watch,
            supported: true,
            reason: None,
        },
        TestProfile {
            id: "coverage".to_owned(),
            label: "Coverage".to_owned(),
            kind: TestProfileKind::Coverage,
            supported: has_coverage,
            reason: (!has_coverage).then(|| NO_COVERAGE_REASON.to_owned()),
        },
        TestProfile {
            id: "debug".to_owned(),
            label: "Debug".to_owned(),
            kind: TestProfileKind::Debug,
            supported: false,
            reason: Some(DEBUG_REASON.to_owned()),
        },
    ]
}

fn lookup_command<'a>(
    config: &'a LoadedConfig,
    root: &TestRoot,
) -> Result<&'a ValidatedCommand, TestError> {
    if root.provider_id != PROVIDER_ID {
        return Err(provider_error(format!(
            "root '{}' belongs to provider '{}', not '{PROVIDER_ID}'",
            root.id, root.provider_id
        )));
    }
    let command = config
        .commands
        .iter()
        .find(|command| command.root_id == root.id)
        .ok_or_else(|| {
            provider_error(format!(
                "command for root '{}' is no longer configured in .engine/tests.json; refresh test roots",
                root.id
            ))
        })?;
    if command.cwd != root.cwd {
        return Err(provider_error(format!(
            "command '{}' cwd changed since test roots were loaded; refresh test roots",
            command.id
        )));
    }
    Ok(command)
}

fn validate_profile(
    command: &ValidatedCommand,
    root: &TestRoot,
    profile: &TestProfile,
) -> Result<(), TestError> {
    if !profile.supported {
        return Err(TestError::ProfileUnsupported {
            profile_id: profile.id.clone(),
            root_id: root.id.clone(),
            reason: profile
                .reason
                .clone()
                .unwrap_or_else(|| "profile is not supported".to_owned()),
        });
    }
    match profile.kind {
        TestProfileKind::Run | TestProfileKind::Watch => Ok(()),
        TestProfileKind::Coverage => {
            if command.coverage.is_some() {
                Ok(())
            } else {
                Err(TestError::ProfileUnsupported {
                    profile_id: profile.id.clone(),
                    root_id: root.id.clone(),
                    reason: NO_COVERAGE_REASON.to_owned(),
                })
            }
        }
        TestProfileKind::Debug => Err(TestError::ProfileUnsupported {
            profile_id: profile.id.clone(),
            root_id: root.id.clone(),
            reason: DEBUG_REASON.to_owned(),
        }),
    }
}

fn validate_scope(root: &TestRoot, scope: &TestScope) -> Result<(), TestError> {
    let scope_root_id = match scope {
        TestScope::All => None,
        TestScope::File { root_id, .. }
        | TestScope::Items { root_id, .. }
        | TestScope::Failed { root_id, .. } => Some(root_id.as_str()),
    };
    if let Some(scope_root_id) = scope_root_id
        && scope_root_id != root.id
    {
        return Err(TestError::ScopeRootMismatch {
            root_id: root.id.clone(),
            scope_root_id: scope_root_id.to_owned(),
        });
    }
    match scope {
        TestScope::All => Ok(()),
        TestScope::Items { item_ids, .. } => {
            if item_ids.len() == 1 && item_ids[0] == root.id {
                Ok(())
            } else {
                Err(provider_error(format!(
                    "the CTRF provider can only run the whole configured command; select the root item '{}' or use the all scope",
                    root.id
                )))
            }
        }
        TestScope::File { .. } => Err(provider_error(
            "the CTRF provider can only run the whole configured command; file scopes are not supported",
        )),
        TestScope::Failed { .. } => Err(provider_error(
            "the CTRF provider can only run the whole configured command; rerun-failed scopes are not supported",
        )),
    }
}

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CtrfConfig {
    version: u64,
    commands: Vec<CtrfCommand>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CtrfCommand {
    id: String,
    label: String,
    program: String,
    args: Vec<String>,
    cwd: String,
    report: CtrfArtifactConfig,
    #[serde(default)]
    coverage: Option<CtrfCoverageConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CtrfArtifactConfig {
    format: String,
    path: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CtrfCoverageConfig {
    format: String,
    path: String,
}

#[derive(Debug)]
struct LoadedConfig {
    project_root: PathBuf,
    commands: Vec<ValidatedCommand>,
}

#[derive(Debug)]
struct ValidatedCommand {
    id: String,
    label: String,
    program: String,
    args: Vec<String>,
    cwd: PathBuf,
    report: PathBuf,
    coverage: Option<PathBuf>,
    root_id: String,
}

fn load_config(project_root: &Path) -> Result<Option<LoadedConfig>, TestError> {
    let root = match fs::canonicalize(project_root) {
        Ok(root) => root,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(provider_error(format!(
                "could not resolve project root '{}': {error}",
                project_root.display()
            )));
        }
    };
    let config_path = root.join(CONFIG_RELATIVE_PATH);
    let config_metadata = match fs::symlink_metadata(&config_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(config_error(format!(
                "could not inspect the config file: {error}"
            )));
        }
    };
    let config_canonical = fs::canonicalize(&config_path)
        .map_err(|error| config_error(format!("could not resolve the config file: {error}")))?;
    if !config_canonical.starts_with(&root) {
        return Err(config_error(
            "the config file resolves outside the project root",
        ));
    }
    let target_is_file = fs::metadata(&config_canonical)
        .map(|metadata| metadata.is_file())
        .unwrap_or(false);
    if config_metadata.file_type().is_dir() || !target_is_file {
        return Err(config_error("the config path is not a regular file"));
    }
    let json = read_bounded_utf8(&config_canonical, MAX_CONFIG_BYTES)
        .map_err(|message| config_error(format!("could not read the config file: {message}")))?;
    let parsed: CtrfConfig = serde_json::from_str(&json)
        .map_err(|error| config_error(format!("invalid JSON: {error}")))?;
    if parsed.version != 1 {
        return Err(config_error(format!(
            "unsupported version {} (expected 1)",
            parsed.version
        )));
    }
    let commands = validate_commands(&root, &config_canonical, parsed.commands)?;
    Ok(Some(LoadedConfig {
        project_root: root,
        commands,
    }))
}

fn validate_commands(
    project_root: &Path,
    config_path: &Path,
    commands: Vec<CtrfCommand>,
) -> Result<Vec<ValidatedCommand>, TestError> {
    let mut ids: BTreeSet<String> = BTreeSet::new();
    let mut artifact_keys: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut validated = Vec::with_capacity(commands.len());

    for command in commands {
        let context = if command.id.is_empty() {
            "command".to_owned()
        } else {
            format!("command '{}'", command.id)
        };
        let fail = |message: String| config_error(format!("{context}: {message}"));

        if command.id.is_empty() {
            return Err(fail("id must not be empty".to_owned()));
        }
        if command.label.is_empty() {
            return Err(fail("label must not be empty".to_owned()));
        }
        if command.program.is_empty() {
            return Err(fail("program must not be empty".to_owned()));
        }
        ensure_literal_string(&command.id, "id").map_err(&fail)?;
        ensure_literal_string(&command.label, "label").map_err(&fail)?;
        ensure_literal_string(&command.program, "program").map_err(&fail)?;
        ensure_literal_string(&command.cwd, "cwd").map_err(&fail)?;
        ensure_literal_string(&command.report.path, "report.path").map_err(&fail)?;
        if let Some(coverage) = &command.coverage {
            ensure_literal_string(&coverage.path, "coverage.path").map_err(&fail)?;
        }
        for (index, arg) in command.args.iter().enumerate() {
            ensure_literal_string(arg, &format!("args[{index}]")).map_err(&fail)?;
        }
        if !ids.insert(command.id.clone()) {
            return Err(fail(format!("duplicate id '{}'", command.id)));
        }
        if command.report.format != "ctrf" {
            return Err(fail(format!(
                "report.format must be 'ctrf', not '{}'",
                command.report.format
            )));
        }
        if let Some(coverage) = &command.coverage
            && coverage.format != "istanbul-json-summary"
        {
            return Err(fail(format!(
                "coverage.format must be 'istanbul-json-summary', not '{}'",
                coverage.format
            )));
        }

        let cwd_relative =
            validate_relative_path(&command.cwd, "cwd").map_err(|message| fail(message.clone()))?;
        let cwd = resolve_command_cwd(project_root, &cwd_relative)
            .map_err(|message| fail(message.clone()))?;

        let report_relative = validate_artifact_relative_path(&command.report.path, "report.path")
            .map_err(|message| fail(message.clone()))?;
        let report_absolute = project_root.join(&report_relative);
        validate_artifact_target(
            project_root,
            config_path,
            &command.id,
            "report.path",
            &report_absolute,
            &mut artifact_keys,
        )
        .map_err(|message| fail(message.clone()))?;

        let coverage = if let Some(coverage) = &command.coverage {
            let relative = validate_artifact_relative_path(&coverage.path, "coverage.path")
                .map_err(|message| fail(message.clone()))?;
            let absolute = project_root.join(&relative);
            validate_artifact_target(
                project_root,
                config_path,
                &command.id,
                "coverage.path",
                &absolute,
                &mut artifact_keys,
            )
            .map_err(|message| fail(message.clone()))?;
            Some(absolute)
        } else {
            None
        };

        let root_id = format!("{PROVIDER_ID}:{}", encode_component(&command.id));
        validated.push(ValidatedCommand {
            id: command.id,
            label: command.label,
            program: command.program,
            args: command.args,
            cwd,
            report: report_absolute,
            coverage,
            root_id,
        });
    }
    Ok(validated)
}

fn validate_artifact_target(
    project_root: &Path,
    config_path: &Path,
    command_id: &str,
    field: &str,
    absolute: &Path,
    seen: &mut BTreeMap<PathBuf, String>,
) -> Result<(), String> {
    let resolved = resolve_ctrf_artifact(project_root, absolute)?;
    if let Some(canonical) = &resolved
        && canonical == config_path
    {
        return Err(format!(
            "{field} must not resolve to the .engine/tests.json config file"
        ));
    }
    let key = match resolved {
        Some(canonical) => canonical,
        None => resolved_artifact_key(absolute),
    };
    if let Some(previous) = seen.get(&key) {
        return Err(format!("{field} resolves to the same file as {previous}"));
    }
    seen.insert(key, format!("command '{command_id}' {field}"));
    Ok(())
}

fn validate_artifact_relative_path(raw: &str, field: &str) -> Result<PathBuf, String> {
    if raw.ends_with('/') {
        return Err(format!("{field} must name a file, not a directory"));
    }
    let relative = validate_relative_path(raw, field)?;
    let prefix = Path::new(CTRF_REPORT_DIR);
    if !relative.starts_with(prefix) || relative == prefix {
        return Err(format!("{field} must be under {CTRF_REPORT_DIR}/"));
    }
    Ok(relative)
}

fn validate_relative_path(raw: &str, field: &str) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err(format!("{field} must not be empty"));
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return Err(format!("{field} must be project-root-relative"));
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(format!("{field} must not contain '..' components"));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("{field} must be project-root-relative"));
            }
        }
    }
    Ok(normalized)
}

fn ensure_literal_string(value: &str, field: &str) -> Result<(), String> {
    if value.contains('\0') {
        return Err(format!("{field} must not contain NUL bytes"));
    }
    Ok(())
}

fn resolve_command_cwd(project_root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let absolute = if relative.as_os_str().is_empty() {
        project_root.to_path_buf()
    } else {
        project_root.join(relative)
    };
    match fs::symlink_metadata(&absolute) {
        Ok(_) => {
            let canonical = fs::canonicalize(&absolute).map_err(|error| {
                format!(
                    "cwd '{}' could not be resolved: {error}",
                    display_relative(relative)
                )
            })?;
            if !canonical.starts_with(project_root) {
                return Err(format!(
                    "cwd '{}' resolves outside the project root",
                    display_relative(relative)
                ));
            }
            let metadata = fs::metadata(&canonical).map_err(|error| {
                format!(
                    "cwd '{}' could not be inspected: {error}",
                    display_relative(relative)
                )
            })?;
            if !metadata.is_dir() {
                return Err(format!(
                    "cwd '{}' is not a directory",
                    display_relative(relative)
                ));
            }
            Ok(canonical)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            if let Some(ancestor) = first_existing_ancestor(&absolute)
                && let Ok(canonical) = fs::canonicalize(&ancestor)
                && !canonical.starts_with(project_root)
            {
                return Err(format!(
                    "cwd '{}' resolves outside the project root",
                    display_relative(relative)
                ));
            }
            Ok(lexical_normalize(&absolute))
        }
        Err(error) => Err(format!(
            "cwd '{}' could not be inspected: {error}",
            display_relative(relative)
        )),
    }
}

fn display_relative(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        ".".to_owned()
    } else {
        path.display().to_string()
    }
}

fn config_error(message: impl Into<String>) -> TestError {
    provider_error(format!(".engine/tests.json: {}", message.into()))
}

fn provider_error(message: impl Into<String>) -> TestError {
    TestError::Provider {
        provider: PROVIDER_ID.to_owned(),
        message: bound_text(&message.into(), MAX_BOUNDED_TEXT_BYTES),
    }
}

fn error_message(error: TestError) -> String {
    match error {
        TestError::Provider { message, .. } | TestError::Parse(message) => message,
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------------------
// CTRF artifact access
// ---------------------------------------------------------------------------

/// Resolve a CTRF artifact and enforce the `.engine/test-reports/`
/// confinement. `Ok(None)` means the file (or the report directory itself)
/// does not exist; `Ok(Some(path))` is the canonical target of an existing
/// regular file inside the report directory. The report directory must be a
/// real directory (not a symlink or redirect) that canonicalizes exactly to
/// `canonical(project_root)/.engine/test-reports`; report files may be
/// symlinks only when their canonical target stays inside that directory.
pub(crate) fn resolve_ctrf_artifact(
    project_root: &Path,
    path: &Path,
) -> Result<Option<PathBuf>, String> {
    let root = fs::canonicalize(project_root)
        .map_err(|error| format!("project root is unavailable: {error}"))?;
    let absolute = if path.is_absolute() {
        // Paths built from a non-canonical project root (for example /var -> /private/var
        // on macOS) are re-anchored onto the canonical root without resolving any other
        // components, so report-directory and artifact symlinks are still validated.
        let normalized_path = lexical_normalize(path);
        let project_raw = lexical_normalize(project_root);
        match normalized_path.strip_prefix(&project_raw) {
            Ok(relative) => root.join(relative),
            Err(_) => path.to_path_buf(),
        }
    } else {
        root.join(path)
    };
    let normalized = lexical_normalize(&absolute);
    let expected_dir = root.join(CTRF_REPORT_DIR);
    if !normalized.starts_with(&expected_dir) || normalized == expected_dir {
        return Err(format!("artifact must be under {CTRF_REPORT_DIR}/"));
    }

    let Some(report_dir) = validate_report_directory(&root)? else {
        return Ok(None);
    };
    let target_metadata = match fs::symlink_metadata(&normalized) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            ensure_missing_artifact_ancestors_inside(&normalized, &report_dir)?;
            return Ok(None);
        }
        Err(error) => return Err(format!("could not inspect artifact: {error}")),
    };
    if target_metadata.is_dir() {
        return Err("artifact is a directory, not a regular file".to_owned());
    }
    let canonical = fs::canonicalize(&normalized)
        .map_err(|error| format!("artifact could not be resolved: {error}"))?;
    if !canonical.starts_with(&report_dir) {
        return Err(format!("artifact resolves outside {CTRF_REPORT_DIR}/"));
    }
    let metadata =
        fs::metadata(&canonical).map_err(|error| format!("could not inspect artifact: {error}"))?;
    if !metadata.is_file() {
        return Err("artifact is not a regular file".to_owned());
    }
    Ok(Some(canonical))
}

fn validate_report_directory(root: &Path) -> Result<Option<PathBuf>, String> {
    let engine_dir = root.join(".engine");
    match fs::symlink_metadata(&engine_dir) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err(
                    "the .engine directory must be a real directory; report paths cannot be redirected"
                        .to_owned(),
                );
            }
            if !metadata.is_dir() {
                return Err("the .engine directory is not a directory".to_owned());
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("could not inspect the .engine directory: {error}")),
    }

    let report_dir = root.join(CTRF_REPORT_DIR);
    match fs::symlink_metadata(&report_dir) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err(format!(
                    "{CTRF_REPORT_DIR} must be a real directory, not a symlink"
                ));
            }
            if !metadata.is_dir() {
                return Err(format!("{CTRF_REPORT_DIR} is not a directory"));
            }
            let canonical = fs::canonicalize(&report_dir)
                .map_err(|error| format!("{CTRF_REPORT_DIR} could not be resolved: {error}"))?;
            if canonical != report_dir {
                return Err(format!(
                    "{CTRF_REPORT_DIR} must canonicalize to the project's own report directory"
                ));
            }
            Ok(Some(report_dir))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("could not inspect {CTRF_REPORT_DIR}: {error}")),
    }
}

fn ensure_missing_artifact_ancestors_inside(path: &Path, report_dir: &Path) -> Result<(), String> {
    if let Some(ancestor) = first_existing_ancestor(path) {
        let canonical = fs::canonicalize(&ancestor)
            .map_err(|error| format!("artifact ancestor could not be resolved: {error}"))?;
        if !canonical.starts_with(report_dir) {
            return Err(format!("artifact path resolves outside {CTRF_REPORT_DIR}/"));
        }
    }
    Ok(())
}

/// Read a UTF-8 artifact with a hard byte bound. Metadata is checked first so
/// non-regular files (including directories and FIFOs) are never opened.
pub(crate) fn read_bounded_utf8(path: &Path, max_bytes: usize) -> Result<String, String> {
    let metadata = fs::metadata(path).map_err(|error| artifact_read_error(&error))?;
    if !metadata.is_file() {
        return Err("is not a regular file".to_owned());
    }
    if metadata.len() > u64::try_from(max_bytes).unwrap_or(u64::MAX) {
        return Err(format!("exceeds the {max_bytes}-byte limit"));
    }
    let file = fs::File::open(path).map_err(|error| artifact_read_error(&error))?;
    let mut bytes = Vec::new();
    file.take(
        u64::try_from(max_bytes)
            .unwrap_or(u64::MAX)
            .saturating_add(1),
    )
    .read_to_end(&mut bytes)
    .map_err(|error| artifact_read_error(&error))?;
    if bytes.len() > max_bytes {
        return Err(format!("exceeds the {max_bytes}-byte limit"));
    }
    String::from_utf8(bytes).map_err(|_| "is not valid UTF-8".to_owned())
}

fn artifact_read_error(error: &std::io::Error) -> String {
    if error.kind() == ErrorKind::NotFound {
        "is missing".to_owned()
    } else {
        format!("could not be read: {error}")
    }
}

fn resolved_artifact_key(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical;
    }
    let mut ancestor = path.parent();
    while let Some(candidate) = ancestor {
        if let Ok(canonical) = fs::canonicalize(candidate)
            && let Ok(tail) = path.strip_prefix(candidate)
        {
            return canonical.join(tail);
        }
        ancestor = candidate.parent();
    }
    path.to_path_buf()
}

fn artifact_label(project_root: &Path, path: &Path) -> String {
    path.strip_prefix(project_root)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn first_existing_ancestor(path: &Path) -> Option<PathBuf> {
    let mut ancestor = path.parent();
    while let Some(candidate) = ancestor {
        if fs::canonicalize(candidate).is_ok() {
            return Some(candidate.to_path_buf());
        }
        ancestor = candidate.parent();
    }
    None
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::Normal(part) => normalized.push(part),
            Component::ParentDir => {
                normalized.pop();
            }
        }
    }
    normalized
}

fn encode_component(component: &str) -> String {
    let mut encoded = String::with_capacity(component.len());
    for byte in component.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-') {
            encoded.push(char::from(*byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

// ---------------------------------------------------------------------------
// CTRF 0.3 report parsing
// ---------------------------------------------------------------------------

/// The normalized output of a CTRF 0.3 report. `items` contains report-only
/// file/suite/test items (never the root item); discovery adds the root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CtrfReport {
    pub results: Vec<TestResult>,
    pub items: Vec<TestItem>,
    pub run_errors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CtrfReportTiming {
    pub start_ms: u64,
    pub stop_ms: u64,
}

/// Parse a CTRF 0.3.x report into normalized results and items. This is a
/// pure parsing seam: it reads no files and performs no freshness checks
/// (location checks use metadata only). Missing/invalid report handling,
/// snapshot/freshness and summary timing belong to the collector.
pub fn parse_ctrf_report(
    root_id: &str,
    project_root: &Path,
    command_cwd: &Path,
    json: &str,
) -> Result<CtrfReport, TestError> {
    parse_ctrf_report_detailed(root_id, project_root, command_cwd, json)
        .map(|(report, _timing)| report)
}

pub(crate) fn parse_ctrf_report_detailed(
    root_id: &str,
    project_root: &Path,
    command_cwd: &Path,
    json: &str,
) -> Result<(CtrfReport, CtrfReportTiming), TestError> {
    check_ctrf_envelope(json)?;
    let doc: CtrfDoc = serde_json::from_str(json)
        .map_err(|error| ctrf_parse_error(format!("invalid report: {error}")))?;
    let timing = validate_ctrf_doc(&doc)?;
    let project_root = fs::canonicalize(project_root)
        .map_err(|error| ctrf_parse_error(format!("project root is unavailable: {error}")))?;
    let command_cwd = resolve_parser_cwd(&project_root, command_cwd);
    let report = build_ctrf_report(root_id, &doc, &project_root, &command_cwd)?;
    Ok((report, timing))
}

fn ctrf_parse_error(message: impl Into<String>) -> TestError {
    TestError::Parse(bound_text(
        &format!("ctrf report: {}", message.into()),
        MAX_BOUNDED_TEXT_BYTES,
    ))
}

fn check_ctrf_envelope(json: &str) -> Result<(), TestError> {
    let value: Value = serde_json::from_str(json)
        .map_err(|error| ctrf_parse_error(format!("invalid JSON: {error}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| ctrf_parse_error("expected a JSON object"))?;
    let report_format = object
        .get("reportFormat")
        .and_then(Value::as_str)
        .ok_or_else(|| ctrf_parse_error("missing or invalid reportFormat"))?;
    if report_format != "CTRF" {
        return Err(ctrf_parse_error(format!(
            "unsupported reportFormat '{report_format}' (expected 'CTRF')"
        )));
    }
    let spec_version = object
        .get("specVersion")
        .and_then(Value::as_str)
        .ok_or_else(|| ctrf_parse_error("missing or invalid specVersion"))?;
    check_ctrf_spec_version(spec_version)
}

fn check_ctrf_spec_version(version: &str) -> Result<(), TestError> {
    let mut parts = version.split('.');
    let (Some(major), Some(minor), Some(patch), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(ctrf_parse_error(format!(
            "invalid CTRF specVersion '{version}' (expected major.minor.patch)"
        )));
    };
    let numeric = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    if !numeric(major) || !numeric(minor) || !numeric(patch) {
        return Err(ctrf_parse_error(format!(
            "invalid CTRF specVersion '{version}' (expected numeric major.minor.patch)"
        )));
    }
    let major = major
        .parse::<u64>()
        .map_err(|_| ctrf_parse_error(format!("invalid CTRF specVersion '{version}'")))?;
    let minor = minor
        .parse::<u64>()
        .map_err(|_| ctrf_parse_error(format!("invalid CTRF specVersion '{version}'")))?;
    let _patch = patch
        .parse::<u64>()
        .map_err(|_| ctrf_parse_error(format!("invalid CTRF specVersion '{version}'")))?;
    if major != 0 || minor != 3 {
        return Err(ctrf_parse_error(format!(
            "unsupported CTRF specVersion '{version}' (only CTRF 0.3.x is supported)"
        )));
    }
    Ok(())
}

fn validate_ctrf_doc(doc: &CtrfDoc) -> Result<CtrfReportTiming, TestError> {
    if doc.report_format != "CTRF" {
        return Err(ctrf_parse_error(format!(
            "unsupported reportFormat '{}' (expected 'CTRF')",
            doc.report_format
        )));
    }
    check_ctrf_spec_version(&doc.spec_version)?;
    if doc.results.tool.name.is_empty() {
        return Err(ctrf_parse_error("results.tool.name must not be empty"));
    }
    let summary = &doc.results.summary;
    if summary.stop < summary.start {
        return Err(ctrf_parse_error(
            "results.summary.stop must be greater than or equal to start",
        ));
    }
    if doc.results.tests.len() > MAX_TESTS {
        return Err(ctrf_parse_error(format!(
            "report contains more than {MAX_TESTS} test objects"
        )));
    }
    if let Some(errors) = &doc.results.errors {
        if errors.is_empty() {
            return Err(ctrf_parse_error(
                "results.errors must not be empty when present",
            ));
        }
        for (index, error) in errors.iter().enumerate() {
            if error.message.is_none() && error.trace.is_none() && error.extra.is_none() {
                return Err(ctrf_parse_error(format!(
                    "results.errors[{index}] must not be an empty object"
                )));
            }
        }
    }
    let mut test_ids: BTreeSet<String> = BTreeSet::new();
    for (index, test) in doc.results.tests.iter().enumerate() {
        validate_ctrf_test(test)
            .map_err(|message| ctrf_parse_error(format!("tests[{index}]: {message}")))?;
        if let Some(test_id) = &test.test_id
            && !test_id.is_empty()
            && !test_ids.insert(test_id.clone())
        {
            return Err(ctrf_parse_error(format!(
                "duplicate testId '{test_id}' in tests[{index}]"
            )));
        }
    }
    Ok(CtrfReportTiming {
        start_ms: summary.start,
        stop_ms: summary.stop,
    })
}

fn validate_ctrf_test(test: &CtrfTest) -> Result<(), String> {
    if test.name.is_empty() {
        return Err("name must not be empty".to_owned());
    }
    if test.name.len() > MAX_NAME_BYTES {
        return Err(format!("name exceeds the {MAX_NAME_BYTES}-byte limit"));
    }
    if let Some(suite) = &test.suite {
        if suite.is_empty() {
            return Err("suite must not be empty when present".to_owned());
        }
        if suite.iter().any(|segment| segment.len() > MAX_NAME_BYTES) {
            return Err(format!(
                "suite segments must not exceed {MAX_NAME_BYTES} bytes"
            ));
        }
    }
    if let Some(failures) = &test.assertion_failures {
        validate_assertion_failures(failures)?;
    }
    validate_retry_invariants(test)
}

fn validate_assertion_failures(failures: &[CtrfAssertionFailure]) -> Result<(), String> {
    if failures.is_empty() {
        return Err("assertionFailures must not be empty when present".to_owned());
    }
    if failures.iter().any(|failure| {
        failure.message.is_none()
            && failure.trace.is_none()
            && failure.expected.is_none()
            && failure.actual.is_none()
            && failure.extra.is_none()
    }) {
        return Err("assertionFailures entries must not be empty objects".to_owned());
    }
    Ok(())
}

fn validate_retry_invariants(test: &CtrfTest) -> Result<(), String> {
    let retries = test.retries;
    let attempts = test.retry_attempts.as_deref();
    let flaky = test.flaky == Some(true);
    match (retries, attempts) {
        (Some(0), Some(_)) => {
            return Err("retries 0 forbids retryAttempts".to_owned());
        }
        (Some(0), None) => {
            if flaky {
                return Err("flaky requires failed retry attempts".to_owned());
            }
        }
        (None, Some(_)) => {
            return Err("retryAttempts requires retries".to_owned());
        }
        (None, None) => {
            if flaky {
                return Err("flaky requires retryAttempts".to_owned());
            }
        }
        (Some(retries), None) => {
            if retries > 0 {
                return Err("retries greater than 0 requires retryAttempts".to_owned());
            }
        }
        (Some(retries), Some(attempts)) => {
            if u64::try_from(attempts.len()).unwrap_or(u64::MAX) != retries {
                return Err("retries must equal the length of retryAttempts".to_owned());
            }
            for (index, attempt) in attempts.iter().enumerate() {
                let expected = u64::try_from(index + 1).unwrap_or(u64::MAX);
                if attempt.attempt != expected {
                    return Err("retryAttempts must be ordered and contiguous from 1".to_owned());
                }
                if let Some(failures) = &attempt.assertion_failures {
                    validate_assertion_failures(failures)
                        .map_err(|message| format!("retryAttempts[{index}]: {message}"))?;
                }
            }
            if flaky {
                if test.status != CtrfStatus::Passed {
                    return Err(
                        "flaky must be false unless the final test status is passed".to_owned()
                    );
                }
                if !attempts
                    .iter()
                    .any(|attempt| attempt.status == CtrfStatus::Failed)
                {
                    return Err("flaky requires at least one failed retry attempt".to_owned());
                }
            }
        }
    }
    Ok(())
}

#[derive(Debug)]
struct Entry {
    name: String,
    suite: Vec<String>,
    file: Option<String>,
    status: TestStatus,
    duration: u64,
    failure_message: Option<String>,
    expected: Option<String>,
    actual: Option<String>,
    output: Option<String>,
    location: Option<TestLocation>,
    test_id: Option<String>,
    disambiguated: bool,
    file_id: String,
    item_id: String,
    parent_id: String,
    suite_ids: Vec<String>,
}

fn build_ctrf_report(
    root_id: &str,
    doc: &CtrfDoc,
    project_root: &Path,
    command_cwd: &Path,
) -> Result<CtrfReport, TestError> {
    let mut entries: Vec<Entry> = Vec::with_capacity(doc.results.tests.len());

    for test in &doc.results.tests {
        let file = test
            .file_path
            .as_deref()
            .and_then(|path| resolve_report_file(project_root, command_cwd, path));
        let line = test
            .line
            .and_then(|line| u32::try_from(line).ok())
            .filter(|line| *line > 0);
        let location = file.as_ref().and_then(|file| {
            if test.line.is_none() {
                Some(TestLocation {
                    file: PathBuf::from(file),
                    line: None,
                    column: None,
                })
            } else {
                line.map(|line| TestLocation {
                    file: PathBuf::from(file),
                    line: Some(line),
                    column: None,
                })
            }
        });
        let status = ctrf_status(test.status);
        let failure_message = failure_message(test);
        let first_failure = test
            .assertion_failures
            .as_deref()
            .and_then(|failures| failures.first());
        let expected = first_failure
            .and_then(|failure| failure.expected.as_deref())
            .map(|value| bound_text(value, MAX_EXPECTED_BYTES));
        let actual = first_failure
            .and_then(|failure| failure.actual.as_deref())
            .map(|value| bound_text(value, MAX_EXPECTED_BYTES));
        entries.push(Entry {
            name: test.name.clone(),
            suite: test.suite.clone().unwrap_or_default(),
            file,
            status,
            duration: test.duration,
            failure_message,
            expected,
            actual,
            output: output_text(test),
            location,
            test_id: test.test_id.clone(),
            disambiguated: false,
            file_id: String::new(),
            item_id: String::new(),
            parent_id: String::new(),
            suite_ids: Vec::new(),
        });
    }

    let mut identity_groups: BTreeMap<(Option<String>, Vec<String>, String), Vec<usize>> =
        BTreeMap::new();
    for (index, entry) in entries.iter().enumerate() {
        identity_groups
            .entry((entry.file.clone(), entry.suite.clone(), entry.name.clone()))
            .or_default()
            .push(index);
    }
    for indices in identity_groups.values() {
        if indices.len() < 2 {
            continue;
        }
        let mut seen_ids: BTreeSet<String> = BTreeSet::new();
        for index in indices {
            let test_id = entries[*index]
                .test_id
                .as_deref()
                .filter(|test_id| !test_id.is_empty())
                .ok_or_else(|| {
                    ctrf_parse_error(
                        "duplicate test identity requires a non-empty testId for each test",
                    )
                })?;
            if !seen_ids.insert(test_id.to_owned()) {
                return Err(ctrf_parse_error(format!(
                    "duplicate testId '{test_id}' within a duplicate test identity"
                )));
            }
        }
        for index in indices {
            entries[*index].disambiguated = true;
        }
    }

    for entry in &mut entries {
        let file_id = match &entry.file {
            Some(file) => format!("{root_id}:file:{}", encode_component(file)),
            None => format!("{root_id}:file:{UNLOCATED_FILE_ID}"),
        };
        let mut parent = file_id.clone();
        let mut suite_ids = Vec::with_capacity(entry.suite.len());
        let mut encoded_suite = String::new();
        for segment in &entry.suite {
            if !encoded_suite.is_empty() {
                encoded_suite.push('+');
            }
            encoded_suite.push_str(&encode_component(segment));
            let suite_id = format!("{file_id}:suite:{encoded_suite}");
            suite_ids.push(suite_id.clone());
            parent = suite_id;
        }
        let base_id = format!("{parent}:test:{}", encode_component(&entry.name));
        let item_id = if entry.disambiguated {
            format!(
                "{base_id}:id:{}",
                encode_component(entry.test_id.as_deref().unwrap_or_default())
            )
        } else {
            base_id
        };
        entry.file_id = file_id;
        entry.parent_id = parent;
        entry.suite_ids = suite_ids;
        entry.item_id = item_id;
    }

    let mut files: BTreeMap<(bool, String), Vec<usize>> = BTreeMap::new();
    for (index, entry) in entries.iter().enumerate() {
        files
            .entry((entry.file.is_none(), entry.file.clone().unwrap_or_default()))
            .or_default()
            .push(index);
    }
    let mut items = Vec::new();
    for mut indices in files.into_values() {
        indices.sort_by(|left, right| {
            entries[*left]
                .suite
                .cmp(&entries[*right].suite)
                .then_with(|| entries[*left].name.cmp(&entries[*right].name))
                .then_with(|| entries[*left].item_id.cmp(&entries[*right].item_id))
        });
        let file_entry = &entries[indices[0]];
        let file_id = file_entry.file_id.clone();
        let label = file_entry
            .file
            .clone()
            .unwrap_or_else(|| NO_FILE_LABEL.to_owned());
        items.push(TestItem {
            id: file_id.clone(),
            root_id: root_id.to_owned(),
            parent_id: Some(root_id.to_owned()),
            kind: TestItemKind::File,
            label,
            location: None,
            runnable: false,
        });
        let mut emitted_suites: BTreeSet<String> = BTreeSet::new();
        for index in indices {
            let entry = &entries[index];
            let mut parent = file_id.clone();
            for (depth, segment) in entry.suite.iter().enumerate() {
                let suite_id = entry.suite_ids[depth].clone();
                if emitted_suites.insert(suite_id.clone()) {
                    items.push(TestItem {
                        id: suite_id.clone(),
                        root_id: root_id.to_owned(),
                        parent_id: Some(parent.clone()),
                        kind: TestItemKind::Suite,
                        label: segment.clone(),
                        location: None,
                        runnable: false,
                    });
                }
                parent = suite_id;
            }
            items.push(TestItem {
                id: entry.item_id.clone(),
                root_id: root_id.to_owned(),
                parent_id: Some(entry.parent_id.clone()),
                kind: TestItemKind::Test,
                label: entry.name.clone(),
                location: entry.location.clone(),
                runnable: false,
            });
        }
    }

    let results = entries
        .into_iter()
        .map(|entry| TestResult {
            item_id: entry.item_id,
            parent_id: Some(entry.parent_id),
            suite_ids: entry.suite_ids,
            status: entry.status,
            duration_ms: Some(entry.duration),
            failure_message: entry.failure_message,
            expected: entry.expected,
            actual: entry.actual,
            location: entry.location,
            output: entry.output,
        })
        .collect();

    let mut run_errors = Vec::new();
    if let Some(errors) = &doc.results.errors {
        for error in errors {
            let mut text = String::new();
            if let Some(message) = &error.message
                && !message.is_empty()
            {
                text.push_str(message);
            }
            if let Some(trace) = &error.trace
                && !trace.is_empty()
            {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(trace);
            }
            if text.is_empty() {
                text.push_str("CTRF report reported a global error");
            }
            run_errors.push(bound_text(&text, MAX_BOUNDED_TEXT_BYTES));
        }
    }
    if doc.results.tests.is_empty() && doc.results.errors.is_none() {
        run_errors.push("CTRF report contains no tests".to_owned());
    }

    Ok(CtrfReport {
        results,
        items,
        run_errors,
    })
}

fn ctrf_status(status: CtrfStatus) -> TestStatus {
    match status {
        CtrfStatus::Passed => TestStatus::Passed,
        CtrfStatus::Failed => TestStatus::Failed,
        CtrfStatus::Skipped | CtrfStatus::Pending => TestStatus::Skipped,
        CtrfStatus::Other => TestStatus::Errored,
    }
}

fn failure_message(test: &CtrfTest) -> Option<String> {
    let message = test
        .message
        .as_deref()
        .filter(|message| !message.is_empty());
    let trace = test.trace.as_deref().filter(|trace| !trace.is_empty());
    match test.status {
        CtrfStatus::Failed => join_failure(None, message, trace),
        CtrfStatus::Other => {
            let mut prefix = String::from("CTRF status 'other'");
            if let Some(raw_status) = test.raw_status.as_deref()
                && !raw_status.is_empty()
            {
                prefix.push_str(&format!(" (rawStatus '{raw_status}')"));
            }
            join_failure(Some(&prefix), message, trace)
        }
        CtrfStatus::Passed | CtrfStatus::Skipped | CtrfStatus::Pending => None,
    }
}

fn join_failure(
    prefix: Option<&str>,
    message: Option<&str>,
    trace: Option<&str>,
) -> Option<String> {
    let mut text = prefix.map(str::to_owned).unwrap_or_default();
    for part in [message, trace].into_iter().flatten() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(part);
    }
    if text.is_empty() {
        None
    } else {
        Some(bound_text(&text, MAX_BOUNDED_TEXT_BYTES))
    }
}

fn output_text(test: &CtrfTest) -> Option<String> {
    let stdout = test.stdout.as_deref().unwrap_or(&[]).join("\n");
    let stderr = test.stderr.as_deref().unwrap_or(&[]).join("\n");
    let combined = match (stdout.is_empty(), stderr.is_empty()) {
        (true, true) => return None,
        (false, true) => stdout,
        (true, false) => stderr,
        (false, false) => format!("{stdout}\n{stderr}"),
    };
    Some(bound_text(&combined, MAX_BOUNDED_TEXT_BYTES))
}

fn resolve_parser_cwd(project_root: &Path, command_cwd: &Path) -> PathBuf {
    let absolute = if command_cwd.is_absolute() {
        command_cwd.to_path_buf()
    } else {
        project_root.join(command_cwd)
    };
    let normalized = lexical_normalize(&absolute);
    if fs::symlink_metadata(&normalized).is_ok() {
        fs::canonicalize(&normalized).unwrap_or(normalized)
    } else {
        normalized
    }
}

fn resolve_report_file(project_root: &Path, command_cwd: &Path, file_path: &str) -> Option<String> {
    if file_path.is_empty() || file_path.contains('\0') {
        return None;
    }
    let raw = Path::new(file_path);
    let absolute = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        command_cwd.join(raw)
    };
    let absolute = lexical_normalize(&absolute);
    let relative = absolute.strip_prefix(project_root).ok()?;
    if relative.as_os_str().is_empty() {
        return None;
    }

    // A location is only usable for an existing regular file (or a symlink
    // resolving to one) inside the project. Missing files and dangling
    // symlink ancestors are treated as absent, never as in-project locations.
    let metadata = fs::metadata(&absolute).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let canonical = fs::canonicalize(&absolute).ok()?;
    if !canonical.starts_with(project_root) {
        return None;
    }

    Some(path_to_slash_string(relative))
}

fn path_to_slash_string(path: &Path) -> String {
    let mut out = String::new();
    for component in path.components() {
        if let Component::Normal(part) = component {
            if !out.is_empty() {
                out.push('/');
            }
            out.push_str(&part.to_string_lossy());
        }
    }
    out
}

// ---------------------------------------------------------------------------
// istanbul-json-summary parsing
// ---------------------------------------------------------------------------

/// Parse the `total` object of an Istanbul `json-summary` file into basis
/// points. Only the four totals are read; `pct`, `skipped`, `branchesTrue`,
/// per-file entries and unknown keys are ignored. A zero total yields
/// `None` for that metric.
pub fn parse_ctrf_coverage_summary(json: &str) -> Result<TestCoverageSummary, TestError> {
    let value: Value = serde_json::from_str(json)
        .map_err(|error| coverage_parse_error(format!("invalid JSON: {error}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| coverage_parse_error("expected a JSON object"))?;
    let total = object
        .get("total")
        .and_then(Value::as_object)
        .ok_or_else(|| coverage_parse_error("missing total object"))?;
    Ok(TestCoverageSummary {
        statements_bps: coverage_metric(total, "statements")?,
        lines_bps: coverage_metric(total, "lines")?,
        branches_bps: coverage_metric(total, "branches")?,
        functions_bps: coverage_metric(total, "functions")?,
    })
}

fn coverage_metric(
    total: &serde_json::Map<String, Value>,
    metric: &str,
) -> Result<Option<u32>, TestError> {
    let value = total
        .get(metric)
        .and_then(Value::as_object)
        .ok_or_else(|| coverage_parse_error(format!("missing {metric} object")))?;
    let covered = coverage_count(value, metric, "covered")?;
    let count = coverage_count(value, metric, "total")?;
    if covered > count {
        return Err(coverage_parse_error(format!(
            "{metric}.covered must not exceed {metric}.total"
        )));
    }
    Ok(basis_points(covered, count))
}

fn coverage_count(
    metric: &serde_json::Map<String, Value>,
    metric_name: &str,
    field: &str,
) -> Result<u64, TestError> {
    metric.get(field).and_then(Value::as_u64).ok_or_else(|| {
        coverage_parse_error(format!(
            "{metric_name}.{field} must be a non-negative integer"
        ))
    })
}

fn basis_points(covered: u64, total: u64) -> Option<u32> {
    if total == 0 {
        return None;
    }
    u32::try_from(u128::from(covered) * 10_000 / u128::from(total)).ok()
}

fn coverage_parse_error(message: impl Into<String>) -> TestError {
    TestError::Parse(bound_text(
        &format!("ctrf coverage summary: {}", message.into()),
        MAX_BOUNDED_TEXT_BYTES,
    ))
}

// ---------------------------------------------------------------------------
// Deserialization model (all known CTRF 0.3.0 fields; unknown fields fail)
// ---------------------------------------------------------------------------
//
// Known fields that the normalized model does not consume are accepted with
// `IgnoredAny` (inert presence). Their nested shapes are deliberately not
// schema-validated; positive fixtures use valid 0.3 shapes and the tests
// document this tolerance. Fields whose values the parser maps (status,
// duration, names, suites, messages, locations, outputs, assertions, retry
// history) are typed and validated.

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(dead_code)]
struct CtrfDoc {
    report_format: String,
    spec_version: String,
    results: CtrfResults,
    #[serde(default)]
    report_id: Option<IgnoredAny>,
    #[serde(default)]
    run_id: Option<IgnoredAny>,
    #[serde(default)]
    timestamp: Option<IgnoredAny>,
    #[serde(default)]
    generated_by: Option<IgnoredAny>,
    #[serde(default)]
    provenance: Option<IgnoredAny>,
    #[serde(default)]
    insights: Option<IgnoredAny>,
    #[serde(default)]
    baseline: Option<IgnoredAny>,
    #[serde(default)]
    extra: Option<IgnoredAny>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(dead_code)]
struct CtrfResults {
    tool: CtrfTool,
    summary: CtrfSummary,
    tests: Vec<CtrfTest>,
    #[serde(default)]
    environment: Option<IgnoredAny>,
    #[serde(default)]
    errors: Option<Vec<CtrfError>>,
    #[serde(default)]
    extra: Option<IgnoredAny>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(dead_code)]
struct CtrfTool {
    name: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    extra: Option<IgnoredAny>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(dead_code)]
struct CtrfSummary {
    tests: u64,
    passed: u64,
    failed: u64,
    skipped: u64,
    pending: u64,
    other: u64,
    start: u64,
    stop: u64,
    #[serde(default)]
    flaky: Option<u64>,
    #[serde(default)]
    suites: Option<u64>,
    #[serde(default)]
    duration: Option<u64>,
    #[serde(default)]
    extra: Option<IgnoredAny>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(dead_code)]
struct CtrfTest {
    name: String,
    status: CtrfStatus,
    duration: u64,
    #[serde(default)]
    id: Option<IgnoredAny>,
    #[serde(default)]
    test_id: Option<String>,
    #[serde(default)]
    execution_id: Option<IgnoredAny>,
    #[serde(default)]
    attempt_id: Option<IgnoredAny>,
    #[serde(default)]
    description: Option<IgnoredAny>,
    #[serde(default)]
    start: Option<IgnoredAny>,
    #[serde(default)]
    stop: Option<IgnoredAny>,
    #[serde(default)]
    suite: Option<Vec<String>>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    trace: Option<String>,
    #[serde(default)]
    assertion_failures: Option<Vec<CtrfAssertionFailure>>,
    #[serde(default)]
    snippet: Option<IgnoredAny>,
    #[serde(default)]
    ai: Option<IgnoredAny>,
    #[serde(default)]
    line: Option<i64>,
    #[serde(default)]
    raw_status: Option<String>,
    #[serde(default)]
    tags: Option<IgnoredAny>,
    #[serde(default)]
    labels: Option<IgnoredAny>,
    #[serde(default, rename = "type")]
    kind: Option<IgnoredAny>,
    #[serde(default)]
    file_path: Option<String>,
    #[serde(default)]
    retries: Option<u64>,
    #[serde(default)]
    retry_attempts: Option<Vec<CtrfRetryAttempt>>,
    #[serde(default)]
    flaky: Option<bool>,
    #[serde(default)]
    stdout: Option<Vec<String>>,
    #[serde(default)]
    stderr: Option<Vec<String>>,
    #[serde(default)]
    thread_id: Option<IgnoredAny>,
    #[serde(default)]
    browser: Option<IgnoredAny>,
    #[serde(default)]
    device: Option<IgnoredAny>,
    #[serde(default)]
    screenshot: Option<IgnoredAny>,
    #[serde(default)]
    attachments: Option<IgnoredAny>,
    #[serde(default)]
    parameters: Option<IgnoredAny>,
    #[serde(default)]
    steps: Option<IgnoredAny>,
    #[serde(default)]
    insights: Option<IgnoredAny>,
    #[serde(default)]
    extra: Option<IgnoredAny>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(dead_code)]
struct CtrfError {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    trace: Option<String>,
    #[serde(default)]
    extra: Option<IgnoredAny>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(dead_code)]
struct CtrfAssertionFailure {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    trace: Option<String>,
    #[serde(default)]
    expected: Option<String>,
    #[serde(default)]
    actual: Option<String>,
    #[serde(default)]
    extra: Option<IgnoredAny>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(dead_code)]
struct CtrfRetryAttempt {
    attempt: u64,
    status: CtrfStatus,
    #[serde(default)]
    duration: Option<u64>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    trace: Option<String>,
    #[serde(default)]
    attempt_id: Option<String>,
    #[serde(default)]
    assertion_failures: Option<Vec<CtrfAssertionFailure>>,
    #[serde(default)]
    line: Option<i64>,
    #[serde(default)]
    snippet: Option<String>,
    #[serde(default)]
    stdout: Option<Vec<String>>,
    #[serde(default)]
    stderr: Option<Vec<String>>,
    #[serde(default)]
    start: Option<u64>,
    #[serde(default)]
    stop: Option<u64>,
    #[serde(default)]
    thread_id: Option<String>,
    #[serde(default)]
    attachments: Option<Vec<IgnoredAny>>,
    #[serde(default)]
    extra: Option<IgnoredAny>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum CtrfStatus {
    Passed,
    Failed,
    Skipped,
    Pending,
    Other,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encoding_escapes_reserved_separators() {
        assert_eq!(encode_component("browser smoke"), "browser%20smoke");
        assert_eq!(encode_component("a:b+c>d/e@f"), "a%3Ab%2Bc%3Ed%2Fe%40f");
        assert_eq!(encode_component("safe._~-"), "safe._~-");
    }

    #[test]
    fn coverage_basis_points_truncate_and_handle_zero() {
        assert_eq!(basis_points(4, 5), Some(8_000));
        assert_eq!(basis_points(5, 7), Some(7_142));
        assert_eq!(basis_points(1, 2), Some(5_000));
        assert_eq!(basis_points(0, 0), None);
    }

    #[test]
    fn spec_version_accepts_only_numeric_0_3_x() {
        check_ctrf_spec_version("0.3.0").expect("0.3.0");
        check_ctrf_spec_version("0.3.1").expect("0.3.1");
        assert!(check_ctrf_spec_version("0.4.0").is_err());
        assert!(check_ctrf_spec_version("0.2.0").is_err());
        assert!(check_ctrf_spec_version("0.3").is_err());
        assert!(check_ctrf_spec_version("0.3.0-beta").is_err());
    }
}
