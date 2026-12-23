//! Vitest provider: root detection, local binary resolution, `list`
//! discovery with a bounded source-scan fallback, exact run argv planning
//! and JSON/TAP report parsing.
//!
//! Commands are exact argv from the package's local `node_modules/.bin/
//! vitest` executable — never `npx`, never shell interpolation, never an
//! auto-install or network package resolution, and never snapshot-update
//! flags. Discovery runs `list --json --includeTaskLocation` (Vitest 5
//! statically parses files; test bodies never execute); when the installed
//! version cannot provide that, a bounded source scan yields test names
//! with unknown locations, and a failed scan produces a visible provider
//! error — never a silent zero-test success.

use crate::model::{
    TestCatalog, TestCommand, TestCoverageSummary, TestItem, TestItemKind, TestLocation,
    TestProfile, TestProfileKind, TestResult, TestRoot, TestScope, TestStatus,
};
use crate::process::{CancelToken, CommandExit};
use crate::provider::{
    CommandRunner, TestError, TestOutputParser, TestPlan, TestPlanContext, TestProvider,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Stable provider id.
pub const PROVIDER_ID: &str = "vitest";
/// Human-readable provider label.
pub const PROVIDER_LABEL: &str = "Vitest";

/// Separator Vitest uses to join `describe` ancestors into a full test name.
const NAME_SEPARATOR: &str = " > ";
/// Bound for a single retained failure message (512 KiB per the spec).
const MAX_FAILURE_BYTES: usize = 512 * 1024;
/// Directories never descended into during root or test-file discovery.
const EXCLUDED_DIRS: [&str; 4] = ["node_modules", "target", ".git", ".engine"];
/// Maximum root-walk depth for package/test-file detection.
const MAX_WALK_DEPTH: usize = 12;
/// Maximum number of source files the scan fallback inspects.
const MAX_SCAN_FILES: usize = 200;
/// Maximum lines scanned per source file.
const MAX_SCAN_LINES: usize = 4_000;
/// Maximum test names extracted per source file.
const MAX_TESTS_PER_FILE: usize = 200;
/// Source files larger than this are skipped by the scan fallback.
const MAX_SCAN_FILE_BYTES: u64 = 512 * 1024;

/// The built-in Vitest provider.
#[derive(Debug, Clone, Copy, Default)]
pub struct VitestProvider;

impl VitestProvider {
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl TestProvider for VitestProvider {
    fn id(&self) -> &'static str {
        PROVIDER_ID
    }

    fn label(&self) -> &'static str {
        PROVIDER_LABEL
    }

    /// Report the project root and nested package roots that have a Vitest
    /// config or a `vitest` dependency **and** an installed local Vitest
    /// binary (resolved by walking up from the package, bounded by the
    /// project root). Generated directories are excluded.
    fn roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
        let mut package_dirs: Vec<PathBuf> = Vec::new();
        if is_vitest_package(project_root) {
            package_dirs.push(project_root.to_path_buf());
        }
        collect_package_roots(project_root, 0, &mut package_dirs)?;

        let mut roots: Vec<TestRoot> = Vec::new();
        for dir in package_dirs {
            let Some(program) = resolve_local_binary(&dir, Some(project_root)) else {
                continue; // No installed local binary: never auto-install.
            };
            let _ = program; // Existence gate; paths are re-derived per call.
            let id = root_id(project_root, &dir);
            let label = package_label(&dir).unwrap_or_else(|| id.clone());
            let coverage = coverage_package_installed(&dir, project_root);
            roots.push(TestRoot {
                id,
                provider_id: PROVIDER_ID.to_owned(),
                label,
                cwd: dir,
                profiles: profiles(coverage),
            });
        }
        roots.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(roots)
    }

    /// Discover via `vitest list --json --includeTaskLocation`; fall back to
    /// a bounded source scan (locations unknown) when that command fails.
    fn discover(
        &self,
        root: &TestRoot,
        runner: &dyn CommandRunner,
    ) -> Result<TestCatalog, TestError> {
        let program = local_program(&root.cwd);
        let command = TestCommand {
            program,
            args: vec![
                OsString::from("list"),
                OsString::from("--json"),
                OsString::from("--includeTaskLocation"),
            ],
            cwd: root.cwd.clone(),
            env: Vec::new(),
        };
        let output = runner.capture(&command, &CancelToken::new())?;
        if output.exit_code == Some(0) {
            let entries: Vec<ListEntry> = serde_json::from_str(&output.stdout)
                .map_err(|error| TestError::Parse(format!("vitest list --json output: {error}")))?;
            let collected: Vec<CollectedTest> = entries
                .into_iter()
                .map(|entry| {
                    (
                        relativize(&entry.file, &root.cwd),
                        entry.name,
                        entry.location.map(|l| (l.line, l.column)),
                    )
                })
                .collect();
            return Ok(build_catalog(root, &collected));
        }

        // Unsupported/older `list` (or a crashed discovery process): scan
        // sources for names without ever running test bodies. Locations stay
        // unknown (None) — never guessed.
        let scanned = scan_source_tests(&root.cwd)?;
        if scanned.is_empty() {
            let detail = first_line(&output.stderr)
                .unwrap_or_else(|| format!("exit code {:?}", output.exit_code));
            return Err(TestError::Provider {
                provider: PROVIDER_ID.to_owned(),
                message: format!(
                    "vitest list --json --includeTaskLocation failed ({detail}) and the source scan found no test files"
                ),
            });
        }
        let collected: Vec<CollectedTest> = scanned
            .into_iter()
            .map(|(file, name)| (file, name, None))
            .collect();
        Ok(build_catalog(root, &collected))
    }

    /// Plan exact run argv: `run --reporter=tap --reporter=json
    /// --outputFile.json=<report_dir>/<run_id>.json --includeTaskLocation`
    /// plus an exact file filter and, for test items, a fully anchored
    /// regex-escaped literal full name via `-t` (argv, never a shell).
    /// Vitest 5.1.2 has no line CLI filter, so line/column remain
    /// navigation metadata. Coverage adds `--coverage` with all report
    /// paths inside the service-provided `report_dir` (outside the project).
    fn plan(
        &self,
        root: &TestRoot,
        profile: &TestProfile,
        scope: &TestScope,
        context: &TestPlanContext,
    ) -> Result<TestPlan, TestError> {
        let program = resolve_local_binary(&root.cwd, Some(&context.project_root))
            .unwrap_or_else(|| root.cwd.join("node_modules").join(".bin").join("vitest"));
        let coverage = profile.kind == TestProfileKind::Coverage;

        // Each planned command writes its own JSON report so multiple
        // commands (Items/Failed scopes) never overwrite one another;
        // `report_paths` lists them in command order.
        let report_path = |index: usize| {
            context
                .report_dir
                .join(format!("{}-{index}.json", context.run_id))
        };
        let base_args = |index: usize| {
            let mut args: Vec<OsString> = vec![OsString::from("run")];
            if coverage {
                args.push(OsString::from("--coverage"));
                args.push(OsString::from("--coverage.reporter=json"));
                args.push(OsString::from(format!(
                    "--coverage.reportsDirectory={}",
                    context.report_dir.display()
                )));
            }
            args.push(OsString::from("--reporter=tap"));
            args.push(OsString::from("--reporter=json"));
            args.push(OsString::from(format!(
                "--outputFile.json={}",
                report_path(index).display()
            )));
            args.push(OsString::from("--includeTaskLocation"));
            args
        };

        let commands = match scope {
            TestScope::All => vec![test_command(&program, base_args(0), root)],
            TestScope::File { file, .. } => {
                let mut scoped = base_args(0);
                scoped.push(file.clone().into_os_string());
                vec![test_command(&program, scoped, root)]
            }
            TestScope::Items { item_ids, .. } | TestScope::Failed { item_ids, .. } => {
                let mut commands = Vec::with_capacity(item_ids.len());
                for (index, item_id) in item_ids.iter().enumerate() {
                    let item = context
                        .catalog
                        .items
                        .iter()
                        .find(|item| item.id == *item_id && item.root_id == root.id)
                        .ok_or_else(|| TestError::Provider {
                            provider: PROVIDER_ID.to_owned(),
                            message: format!("test item {item_id} is not part of root {}", root.id),
                        })?;
                    let mut scoped = base_args(index);
                    match item.kind {
                        // The root item plans the unfiltered root command
                        // (same argv as `All`), never a file or `-t` filter.
                        TestItemKind::Root => {}
                        TestItemKind::File => {
                            scoped.push(item_file(root, item)?.into_os_string());
                        }
                        TestItemKind::Test => {
                            scoped.push(item_file(root, item)?.into_os_string());
                            scoped.push(OsString::from("-t"));
                            scoped.push(OsString::from(format!(
                                "^{}$",
                                escape_regexp_pattern(&item.label)
                            )));
                        }
                        TestItemKind::Suite => {
                            // Start-anchored literal prefix: run every test
                            // whose full name lives under this describe.
                            scoped.push(item_file(root, item)?.into_os_string());
                            scoped.push(OsString::from("-t"));
                            scoped.push(OsString::from(format!(
                                "^{}{}",
                                escape_regexp_pattern(&item.label),
                                NAME_SEPARATOR
                            )));
                        }
                        TestItemKind::Provider => {
                            return Err(TestError::Provider {
                                provider: PROVIDER_ID.to_owned(),
                                message: format!("test item {item_id} is not runnable"),
                            });
                        }
                    }
                    commands.push(test_command(&program, scoped, root));
                }
                commands
            }
        };

        let report_paths = (0..commands.len()).map(report_path).collect();

        Ok(TestPlan {
            commands,
            parser: Box::new(VitestReportParser::new(root.id.clone(), root.cwd.clone())),
            report_paths,
            coverage_report: coverage.then(|| context.report_dir.join("coverage-final.json")),
        })
    }
}

/// Resolve a catalog item's exact project-relative source file: the known
/// location when present, otherwise the file segment encoded in the stable
/// id (`root_id:relative_file:full_name`).
fn item_file(root: &TestRoot, item: &TestItem) -> Result<PathBuf, TestError> {
    if let Some(location) = &item.location {
        return Ok(location.file.clone());
    }
    let prefix = format!("{}:", root.id);
    let remainder = item
        .id
        .strip_prefix(&prefix)
        .ok_or_else(|| TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!("test item {} does not belong to root {}", item.id, root.id),
        })?;
    if item.kind == TestItemKind::File {
        return Ok(PathBuf::from(remainder));
    }
    let suffix = format!(":{}", item.label);
    remainder
        .strip_suffix(&suffix)
        .map(PathBuf::from)
        .ok_or_else(|| TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!("test item {} has no resolvable file path", item.id),
        })
}

fn test_command(program: &Path, args: Vec<OsString>, root: &TestRoot) -> TestCommand {
    TestCommand {
        program: program.to_path_buf().into_os_string(),
        args,
        cwd: root.cwd.clone(),
        env: Vec::new(),
    }
}

fn profiles(coverage_installed: bool) -> Vec<TestProfile> {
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
            reason: None, // Engine-managed re-runs; native watch not required.
        },
        TestProfile {
            id: "coverage".to_owned(),
            label: "Coverage".to_owned(),
            kind: TestProfileKind::Coverage,
            supported: coverage_installed,
            reason: (!coverage_installed).then(|| {
                "coverage provider package (@vitest/coverage-v8 or @vitest/coverage-istanbul) is not installed"
                    .to_owned()
            }),
        },
        TestProfile {
            id: "debug".to_owned(),
            label: "Debug".to_owned(),
            kind: TestProfileKind::Debug,
            supported: false,
            reason: Some(
                "no debug adapter (DAP) is configured for the Vitest provider in phase 2B"
                    .to_owned(),
            ),
        },
    ]
}

fn root_id(project_root: &Path, dir: &Path) -> String {
    let relative = dir.strip_prefix(project_root).unwrap_or(dir);
    if relative.as_os_str().is_empty() || relative == Path::new(".") {
        PROVIDER_ID.to_owned()
    } else {
        format!("{PROVIDER_ID}:{}", relative.display())
    }
}

fn local_program(dir: &Path) -> OsString {
    resolve_local_binary(dir, None)
        .unwrap_or_else(|| dir.join("node_modules").join(".bin").join("vitest"))
        .into_os_string()
}

/// Walk up from `dir` looking for `node_modules/.bin/vitest`, stopping at
/// `stop` (inclusive) when given — the project root in product flows.
fn resolve_local_binary(dir: &Path, stop: Option<&Path>) -> Option<PathBuf> {
    let mut current = Some(dir);
    while let Some(path) = current {
        let candidate = path.join("node_modules").join(".bin").join("vitest");
        if candidate.is_file() {
            return Some(candidate);
        }
        if stop.is_some_and(|stop| path == stop) {
            return None;
        }
        current = path.parent();
    }
    None
}

fn coverage_package_installed(dir: &Path, project_root: &Path) -> bool {
    let mut current = Some(dir);
    while let Some(path) = current {
        for package in ["@vitest/coverage-v8", "@vitest/coverage-istanbul"] {
            if path.join("node_modules").join(package).is_dir() {
                return true;
            }
        }
        if path == project_root {
            return false;
        }
        current = path.parent();
    }
    false
}

#[derive(Deserialize)]
struct PackageJson {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    dependencies: BTreeMap<String, serde_json::Value>,
    #[serde(default, rename = "devDependencies")]
    dev_dependencies: BTreeMap<String, serde_json::Value>,
    #[serde(default, rename = "peerDependencies")]
    peer_dependencies: BTreeMap<String, serde_json::Value>,
    #[serde(default, rename = "optionalDependencies")]
    optional_dependencies: BTreeMap<String, serde_json::Value>,
}

fn package_json(dir: &Path) -> Option<PackageJson> {
    let text = std::fs::read_to_string(dir.join("package.json")).ok()?;
    serde_json::from_str(&text).ok()
}

fn package_label(dir: &Path) -> Option<String> {
    package_json(dir)?.filter_name()
}

impl PackageJson {
    fn filter_name(self) -> Option<String> {
        self.name.filter(|name| !name.trim().is_empty())
    }
}

/// A package root is any directory with a `vitest.config.*` file or a
/// `package.json` listing `vitest` in any dependency section.
fn is_vitest_package(dir: &Path) -> bool {
    for extension in ["ts", "mts", "cts", "js", "mjs", "cjs"] {
        if dir.join(format!("vitest.config.{extension}")).is_file() {
            return true;
        }
    }
    if let Some(package) = package_json(dir) {
        for section in [
            &package.dependencies,
            &package.dev_dependencies,
            &package.peer_dependencies,
            &package.optional_dependencies,
        ] {
            if section.contains_key("vitest") {
                return true;
            }
        }
    }
    false
}

fn collect_package_roots(
    walk_dir: &Path,
    depth: usize,
    found: &mut Vec<PathBuf>,
) -> Result<(), TestError> {
    if depth > MAX_WALK_DEPTH {
        return Ok(());
    }
    let mut entries: Vec<_> = std::fs::read_dir(walk_dir)?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        if EXCLUDED_DIRS.contains(&entry.file_name().to_string_lossy().as_ref()) {
            continue;
        }
        if is_vitest_package(&path) {
            found.push(path.clone());
        }
        collect_package_roots(&path, depth + 1, found)?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct ListEntry {
    name: String,
    file: String,
    #[serde(default)]
    location: Option<ListLocation>,
}

#[derive(Deserialize)]
struct ListLocation {
    line: u32,
    column: u32,
}

fn relativize(path: &str, root: &Path) -> String {
    let candidate = Path::new(path);
    candidate
        .strip_prefix(root)
        .unwrap_or(candidate)
        .to_string_lossy()
        .into_owned()
}

/// One collected test: project-relative file, full `describe > test` name
/// and an optional `(line, column)` location.
type CollectedTest = (String, String, Option<(u32, u32)>);

fn item_id(root_id: &str, file: &str, name: &str) -> String {
    format!("{root_id}:{file}:{name}")
}

/// Build the root → file → suite → test tree from `(file, full_name,
/// location)` triples, splitting `describe > test` names into chained suite
/// nodes. Ids are provider + root + relative file + full name, so they are
/// stable across rediscovery. Tests with duplicate identical names in the
/// same file collapse to the first entry (Vitest itself cannot disambiguate
/// them via `-t` either).
fn build_catalog(root: &TestRoot, entries: &[CollectedTest]) -> TestCatalog {
    let mut items = vec![TestItem {
        id: root.id.clone(),
        root_id: root.id.clone(),
        parent_id: None,
        kind: TestItemKind::Root,
        label: root.label.clone(),
        location: None,
        runnable: true,
    }];
    let mut seen: BTreeSet<String> = BTreeSet::from([root.id.clone()]);
    let mut ordered: Vec<&CollectedTest> = entries.iter().collect();
    ordered.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));

    for (file, name, location) in ordered {
        let file_id = format!("{}:{}", root.id, file);
        if seen.insert(file_id.clone()) {
            items.push(TestItem {
                id: file_id.clone(),
                root_id: root.id.clone(),
                parent_id: Some(root.id.clone()),
                kind: TestItemKind::File,
                label: file.clone(),
                location: None,
                runnable: true,
            });
        }
        let parts: Vec<&str> = name.split(NAME_SEPARATOR).collect();
        let mut parent = file_id;
        for depth in 1..parts.len() {
            let suite_name = parts[..depth].join(NAME_SEPARATOR);
            let suite_id = item_id(&root.id, file, &suite_name);
            if seen.insert(suite_id.clone()) {
                items.push(TestItem {
                    id: suite_id.clone(),
                    root_id: root.id.clone(),
                    parent_id: Some(parent),
                    kind: TestItemKind::Suite,
                    label: suite_name,
                    location: None, // Synthesized suites never guess a line.
                    runnable: true,
                });
            }
            parent = suite_id;
        }
        let id = item_id(&root.id, file, name);
        if seen.insert(id.clone()) {
            items.push(TestItem {
                id,
                root_id: root.id.clone(),
                parent_id: Some(parent),
                kind: TestItemKind::Test,
                label: name.clone(),
                location: location.map(|(line, column)| TestLocation {
                    file: PathBuf::from(file),
                    line: Some(line),
                    column: Some(column),
                }),
                runnable: true,
            });
        }
    }
    TestCatalog {
        roots: vec![root.clone()],
        items,
    }
}

// ---------------------------------------------------------------------------
// Bounded source-scan fallback
// ---------------------------------------------------------------------------

fn is_test_file(name: &str) -> bool {
    let base = name.rsplit_once('.').map_or(name, |(base, _)| base);
    base.ends_with(".test") || base.ends_with(".spec")
}

fn collect_test_files(
    walk_dir: &Path,
    depth: usize,
    found: &mut Vec<PathBuf>,
) -> Result<(), TestError> {
    if depth > MAX_WALK_DEPTH {
        return Ok(());
    }
    let mut entries: Vec<_> = std::fs::read_dir(walk_dir)?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if EXCLUDED_DIRS.contains(&entry.file_name().to_string_lossy().as_ref()) {
                continue;
            }
            collect_test_files(&path, depth + 1, found)?;
        } else if is_test_file(&entry.file_name().to_string_lossy()) {
            found.push(path);
        }
    }
    Ok(())
}

/// Scan `*.test.*`/`*.spec.*` sources for `describe`/`it`/`test` names
/// without importing or executing anything. Bounded by file count, file
/// size, line count and per-file test count; locations stay unknown.
fn scan_source_tests(root: &Path) -> Result<Vec<(String, String)>, TestError> {
    let mut files: Vec<PathBuf> = Vec::new();
    collect_test_files(root, 0, &mut files)?;
    files.sort();
    files.truncate(MAX_SCAN_FILES);
    let mut out: Vec<(String, String)> = Vec::new();
    for path in files {
        scan_test_file(root, &path, &mut out)?;
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn scan_test_file(
    root: &Path,
    path: &Path,
    out: &mut Vec<(String, String)>,
) -> Result<(), TestError> {
    let Ok(metadata) = std::fs::metadata(path) else {
        return Ok(());
    };
    if metadata.len() > MAX_SCAN_FILE_BYTES {
        return Ok(());
    }
    let Ok(content) = std::fs::read_to_string(path) else {
        return Ok(());
    };
    let rel = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned();
    let mut describe_stack: Vec<(String, i32)> = Vec::new();
    let mut depth: i32 = 0;
    let mut tests = 0usize;

    for line in content.lines().take(MAX_SCAN_LINES) {
        let mut chars = line.char_indices().peekable();
        let mut quote: Option<char> = None;
        while let Some((index, ch)) = chars.next() {
            if let Some(open) = quote {
                if ch == '\\' {
                    chars.next();
                } else if ch == open {
                    quote = None;
                }
                continue;
            }
            match ch {
                '\'' | '"' | '`' => quote = Some(ch),
                '{' => depth += 1,
                '}' => depth -= 1,
                '(' => {
                    let word = preceding_word(line, index);
                    match word.as_str() {
                        "describe" | "suite" => {
                            if let Some(name) = read_string_argument(&line[index + 1..]) {
                                describe_stack.push((name, depth));
                            }
                        }
                        "it" | "test" if tests < MAX_TESTS_PER_FILE => {
                            if let Some(name) = read_string_argument(&line[index + 1..]) {
                                let full = if describe_stack.is_empty() {
                                    name
                                } else {
                                    let prefix: Vec<&str> = describe_stack
                                        .iter()
                                        .map(|(name, _)| name.as_str())
                                        .collect();
                                    format!("{}{NAME_SEPARATOR}{name}", prefix.join(NAME_SEPARATOR))
                                };
                                out.push((rel.clone(), full));
                                tests += 1;
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        describe_stack.retain(|(_, opened)| *opened < depth);
    }
    Ok(())
}

fn preceding_word(line: &str, index: usize) -> String {
    let bytes: Vec<char> = line.chars().collect();
    let end = index;
    let mut start = index;
    while start > 0 {
        let ch = bytes[start - 1];
        if ch.is_alphanumeric() || ch == '_' || ch == '$' {
            start -= 1;
        } else {
            break;
        }
    }
    bytes[start..end].iter().collect()
}

/// Read a single quoted string argument (`'…'`, `"…`, `` `…` ``) following
/// `(`; `it.each([...])('name')` (non-quote first argument) is skipped.
fn read_string_argument(input: &str) -> Option<String> {
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            continue;
        }
        if ch != '\'' && ch != '"' && ch != '`' {
            return None;
        }
        let quote = ch;
        let mut out = String::new();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => {
                    if let Some(next) = chars.next() {
                        out.push(next);
                    }
                }
                c if c == quote => return Some(out),
                c => out.push(c),
            }
        }
        return None;
    }
    None
}

fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

/// Escape every regular-expression metacharacter so the full test name
/// matches as a literal inside a `^…$` anchor.
fn escape_regexp_pattern(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 8);
    for ch in value.chars() {
        if matches!(
            ch,
            '.' | '*'
                | '+'
                | '?'
                | '^'
                | '$'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '|'
                | '\\'
                | '/'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

// ---------------------------------------------------------------------------
// Report parsers
// ---------------------------------------------------------------------------

/// Streaming TAP reporter parser plus the JSON report-file parser. Both map
/// to the normalized model with ids identical to discovery ids.
#[derive(Debug)]
pub struct VitestReportParser {
    root_id: String,
    root: PathBuf,
    line_buffer: String,
    block_depth: usize,
    file: Option<String>,
    suite_stack: Vec<String>,
    saw_tests: bool,
    collector_message: Option<String>,
    pending_failure: Option<PendingFailure>,
}

#[derive(Debug)]
struct PendingFailure {
    item_id: String,
    parent_id: Option<String>,
    suite_ids: Vec<String>,
    duration_ms: Option<u64>,
    error_name: Option<String>,
    message: Option<String>,
    stack: Option<String>,
    expected: Option<String>,
    actual: Option<String>,
    location: Option<TestLocation>,
    collector: bool,
}

impl VitestReportParser {
    #[must_use]
    pub fn new(root_id: String, root: PathBuf) -> Self {
        Self {
            root_id,
            root,
            line_buffer: String::new(),
            block_depth: 0,
            file: None,
            suite_stack: Vec::new(),
            saw_tests: false,
            collector_message: None,
            pending_failure: None,
        }
    }

    /// Parse the Vitest JSON reporter output (`--reporter=json
    /// --outputFile.json=…`) into normalized results. `ancestorTitles` +
    /// `title` are joined with ` > ` so ids match discovery ids exactly;
    /// a failed file with no assertions is a run-level `Errored`.
    pub fn parse_json_report(
        root_id: &str,
        root: &Path,
        json: &str,
    ) -> Result<Vec<TestResult>, TestError> {
        let report: JsonRunReport = serde_json::from_str(json)
            .map_err(|error| TestError::Parse(format!("vitest json report: {error}")))?;
        let reported_results = !report.test_results.is_empty();
        let mut results = Vec::new();
        let mut collector: Option<String> = None;
        for file_report in report.test_results {
            let file = relativize(&file_report.name, root);
            if file_report.assertion_results.is_empty() && file_report.status == "failed" {
                if !file_report.message.is_empty() {
                    collector = Some(match collector {
                        Some(existing) => format!("{existing}\n{}", file_report.message),
                        None => file_report.message.clone(),
                    });
                }
                continue;
            }
            let file_id = format!("{root_id}:{file}");
            for assertion in file_report.assertion_results {
                let full_name = if assertion.ancestor_titles.is_empty() {
                    assertion.title
                } else {
                    let mut parts = assertion.ancestor_titles.clone();
                    parts.push(assertion.title);
                    parts.join(NAME_SEPARATOR)
                };
                let suite_ids = ancestor_ids(root_id, &file, &full_name);
                let failure_message = assertion
                    .failure_messages
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|message| !message.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                results.push(TestResult {
                    item_id: item_id(root_id, &file, &full_name),
                    parent_id: Some(suite_ids.last().cloned().unwrap_or(file_id.clone())),
                    suite_ids,
                    status: json_status(&assertion.status)?,
                    duration_ms: assertion
                        .duration
                        .filter(|duration| *duration >= 0.0)
                        .map(|duration| duration.round() as u64),
                    failure_message: (!failure_message.is_empty())
                        .then(|| bound_failure(&failure_message)),
                    expected: None,
                    actual: None,
                    location: assertion.location.map(|location| TestLocation {
                        file: PathBuf::from(file.clone()),
                        line: Some(location.line),
                        column: Some(location.column),
                    }),
                    output: None,
                });
            }
        }
        if !reported_results && !report.success {
            collector = Some("vitest reported an unsuccessful run without test results".to_owned());
        }
        if let Some(message) = collector {
            results.push(run_level_errored(&message));
        }
        Ok(results)
    }

    /// Parse an istanbul JSON coverage summary (`--coverage.reporter=json`)
    /// into bounded integer basis points.
    pub fn parse_coverage_summary(json: &str) -> Result<TestCoverageSummary, TestError> {
        let files: BTreeMap<String, CoverageFile> = serde_json::from_str(json)
            .map_err(|error| TestError::Parse(format!("vitest coverage report: {error}")))?;
        let mut statements = (0u64, 0u64);
        let mut functions = (0u64, 0u64);
        let mut branches = (0u64, 0u64);
        let mut lines: BTreeSet<(String, u32)> = BTreeSet::new();
        let mut covered_lines: BTreeSet<(String, u32)> = BTreeSet::new();
        for (key, file) in files {
            for count in file.statements.values() {
                statements.1 += 1;
                if *count != 0 {
                    statements.0 += 1;
                }
            }
            for count in file.functions.values() {
                functions.1 += 1;
                if *count != 0 {
                    functions.0 += 1;
                }
            }
            for counts in file.branches.values() {
                for count in counts {
                    branches.1 += 1;
                    if *count != 0 {
                        branches.0 += 1;
                    }
                }
            }
            for (index, loc) in &file.statement_map {
                let line = loc.start.line;
                lines.insert((key.clone(), line));
                if file.statements.get(index).is_some_and(|count| *count != 0) {
                    covered_lines.insert((key.clone(), line));
                }
            }
        }
        Ok(TestCoverageSummary {
            statements_bps: basis_points(statements),
            lines_bps: basis_points((covered_lines.len() as u64, lines.len() as u64)),
            branches_bps: basis_points(branches),
            functions_bps: basis_points(functions),
        })
    }
}

impl TestOutputParser for VitestReportParser {
    /// Parse the live `--reporter=tap` stream: pass/fail/skip/todo lines,
    /// nested `describe` blocks reconstructed into ` > ` full names, and
    /// YAML-quoted error blocks for failure message, `at:` location and
    /// expected/actual.
    fn feed(&mut self, chunk: &str) -> Vec<TestResult> {
        self.line_buffer.push_str(chunk);
        let mut results = Vec::new();
        while let Some(newline) = self.line_buffer.find('\n') {
            let line: String = self.line_buffer[..newline].to_owned();
            self.line_buffer.drain(..=newline);
            self.process_tap_line(&line, &mut results);
        }
        results
    }

    /// Map the exit to a final run-level result: a file collector error or a
    /// non-zero/signal exit with no observed tests is `Errored` — never a
    /// fabricated pass; observed failures already carry the run outcome.
    fn finish(&mut self, exit: &CommandExit) -> Result<Vec<TestResult>, TestError> {
        if let Some(message) = self.collector_message.take() {
            return Ok(vec![run_level_errored(&message)]);
        }
        match exit.exit_code {
            Some(0) => Ok(Vec::new()),
            Some(_code) if self.saw_tests => Ok(Vec::new()),
            Some(code) => Ok(vec![run_level_errored(&format!(
                "vitest exited with code {code} without reporting any tests"
            ))]),
            None => Ok(vec![run_level_errored(
                "vitest process terminated before reporting results",
            )]),
        }
    }
}

fn ancestor_ids(root_id: &str, file: &str, full_name: &str) -> Vec<String> {
    let parts: Vec<&str> = full_name.split(NAME_SEPARATOR).collect();
    (1..parts.len())
        .map(|depth| item_id(root_id, file, &parts[..depth].join(NAME_SEPARATOR)))
        .collect()
}

fn json_status(status: &str) -> Result<TestStatus, TestError> {
    match status {
        "passed" => Ok(TestStatus::Passed),
        "failed" => Ok(TestStatus::Failed),
        "skipped" | "pending" | "todo" | "disabled" => Ok(TestStatus::Skipped),
        other => Err(TestError::Parse(format!(
            "unknown vitest json status '{other}'"
        ))),
    }
}

fn run_level_errored(message: &str) -> TestResult {
    TestResult {
        item_id: "run".to_owned(),
        parent_id: None,
        suite_ids: Vec::new(),
        status: TestStatus::Errored,
        duration_ms: None,
        failure_message: Some(bound_failure(message)),
        expected: None,
        actual: None,
        location: None,
        output: None,
    }
}

fn bound_failure(message: &str) -> String {
    if message.len() <= MAX_FAILURE_BYTES {
        return message.to_owned();
    }
    let mut cut = MAX_FAILURE_BYTES;
    while cut > 0 && !message.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\n{}", &message[..cut], crate::process::TRUNCATION_MARKER)
}

impl VitestReportParser {
    fn process_tap_line(&mut self, line: &str, results: &mut Vec<TestResult>) {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed == "TAP version 13" || trimmed.starts_with("1..") {
            return;
        }
        if self.pending_failure.is_some() {
            self.process_tap_error_block(trimmed, results);
            return;
        }
        if trimmed == "}" {
            self.block_depth = self.block_depth.saturating_sub(1);
            if self.block_depth > 0 {
                self.suite_stack.pop();
            }
            return;
        }
        if let Some(rest) = trimmed.strip_prefix("not ok ") {
            self.process_tap_test(rest, true, results);
        } else if let Some(rest) = trimmed.strip_prefix("ok ") {
            self.process_tap_test(rest, false, results);
        }
    }

    fn process_tap_test(&mut self, rest: &str, failed: bool, results: &mut Vec<TestResult>) {
        let Some((_, name_part)) = rest.split_once(" - ") else {
            return;
        };
        // Upstream Vitest 5.1.2 serializes a suite that has tasks as
        // `<name><comment> {` where the comment is `# SKIP`, `# TODO` or
        // `# time=…ms`. Strip the block opener *before* splitting the
        // comment; otherwise a real file line such as
        // `not ok 1 - file.ts # time=4.21ms {` loses the `{` and is
        // misclassified as a failing test.
        let raw = name_part.trim_end();
        let (raw, is_suite) = match raw.strip_suffix(" {") {
            Some(stripped) => (stripped, true),
            None => (raw, false),
        };
        let (name_part, comment) = match raw.split_once(" # ") {
            Some((name, comment)) => (name, Some(comment)),
            None => (raw, None),
        };
        let name = unescape_tap(name_part);

        if is_suite {
            if self.block_depth == 0 {
                self.file = Some(relativize(&name, &self.root));
                self.suite_stack.clear();
            } else {
                self.suite_stack.push(name);
            }
            self.block_depth += 1;
            return;
        }

        if self.block_depth == 0 {
            // A top-level non-block line is a file task with no tests (for
            // example a collector error); it is not a test result. The root
            // line is the file path.
            self.file = Some(relativize(&name, &self.root));
            self.suite_stack.clear();
            if failed {
                self.pending_failure = Some(PendingFailure {
                    item_id: String::new(),
                    parent_id: None,
                    suite_ids: Vec::new(),
                    duration_ms: None,
                    error_name: None,
                    message: None,
                    stack: None,
                    expected: None,
                    actual: None,
                    location: None,
                    collector: true,
                });
            }
            return;
        }

        let file = self.file.clone().unwrap_or_default();
        let full_name = if self.suite_stack.is_empty() {
            name
        } else {
            format!(
                "{}{NAME_SEPARATOR}{name}",
                self.suite_stack.join(NAME_SEPARATOR)
            )
        };
        let suite_ids = ancestor_ids(&self.root_id, &file, &full_name);
        let parent_id = suite_ids
            .last()
            .cloned()
            .unwrap_or_else(|| format!("{root_id}:{file}", root_id = self.root_id));
        let duration_ms = comment.and_then(parse_time_comment);

        if failed {
            self.pending_failure = Some(PendingFailure {
                item_id: item_id(&self.root_id, &file, &full_name),
                parent_id: Some(parent_id),
                suite_ids,
                duration_ms,
                error_name: None,
                message: None,
                stack: None,
                expected: None,
                actual: None,
                location: None,
                collector: false,
            });
            return;
        }
        self.saw_tests = true;
        let status = match comment {
            Some("SKIP") | Some("TODO") => TestStatus::Skipped,
            _ => TestStatus::Passed,
        };
        results.push(TestResult {
            item_id: item_id(&self.root_id, &file, &full_name),
            parent_id: Some(parent_id),
            suite_ids,
            status,
            duration_ms,
            failure_message: None,
            expected: None,
            actual: None,
            location: None,
            output: None,
        });
    }

    fn process_tap_error_block(&mut self, trimmed: &str, results: &mut Vec<TestResult>) {
        if trimmed == "---" || trimmed == "error:" {
            return;
        }
        if trimmed == "..." {
            let Some(pending) = self.pending_failure.take() else {
                return;
            };
            let composed = compose_failure_message(&pending);
            if pending.collector {
                self.collector_message = Some(match self.collector_message.take() {
                    Some(existing) => format!("{existing}\n{composed}"),
                    None => composed,
                });
            } else {
                self.saw_tests = true;
                results.push(TestResult {
                    item_id: pending.item_id,
                    parent_id: pending.parent_id,
                    suite_ids: pending.suite_ids,
                    status: TestStatus::Failed,
                    duration_ms: pending.duration_ms,
                    failure_message: Some(bound_failure(&composed)),
                    expected: pending.expected,
                    actual: pending.actual,
                    location: pending.location,
                    output: None,
                });
            }
            return;
        }
        let Some(pending) = self.pending_failure.as_mut() else {
            return;
        };
        if let Some(value) = trimmed.strip_prefix("message: ") {
            pending.message = Some(unquote_yaml(value));
        } else if let Some(value) = trimmed.strip_prefix("name: ") {
            pending.error_name = Some(unquote_yaml(value));
        } else if let Some(value) = trimmed.strip_prefix("stack: ") {
            pending.stack = Some(unquote_yaml(value));
        } else if let Some(value) = trimmed.strip_prefix("expected: ") {
            pending.expected = Some(unquote_yaml(value));
        } else if let Some(value) = trimmed.strip_prefix("actual: ") {
            pending.actual = Some(unquote_yaml(value));
        } else if let Some(value) = trimmed.strip_prefix("at: ") {
            pending.location = parse_at_location(&unquote_yaml(value), &self.root);
        }
    }
}

/// Compose the retained failure text from the TAP error block: the error
/// name (`name:`) prefixed to the `message:`, plus the `stack:` text on its
/// own line — all later bounded by `bound_failure` (≤ 512 KiB, char
/// boundary).
fn compose_failure_message(pending: &PendingFailure) -> String {
    let message = match (&pending.error_name, &pending.message) {
        (Some(name), Some(message)) => format!("{name}: {message}"),
        (Some(name), None) => name.clone(),
        (None, Some(message)) => message.clone(),
        (None, None) => "test failed".to_owned(),
    };
    match &pending.stack {
        Some(stack) => format!("{message}\n{stack}"),
        None => message,
    }
}

fn parse_time_comment(comment: &str) -> Option<u64> {
    let ms = comment
        .strip_prefix("time=")?
        .strip_suffix("ms")?
        .parse::<f64>()
        .ok()?;
    if ms < 0.0 {
        return None;
    }
    Some(ms.round() as u64)
}

fn unescape_tap(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut chars = name.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn unquote_yaml(value: &str) -> String {
    let trimmed = value.trim();
    let inner = trimmed
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(trimmed);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_at_location(value: &str, root: &Path) -> Option<TestLocation> {
    let mut parts = value.rsplitn(3, ':');
    let column = parts.next()?.parse().ok()?;
    let line = parts.next()?.parse().ok()?;
    let file = parts.next()?;
    Some(TestLocation {
        file: PathBuf::from(relativize(file, root)),
        line: Some(line),
        column: Some(column),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonRunReport {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    test_results: Vec<JsonFileReport>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonFileReport {
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    assertion_results: Vec<JsonAssertion>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonAssertion {
    #[serde(default)]
    ancestor_titles: Vec<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    failure_messages: Option<Vec<String>>,
    #[serde(default)]
    location: Option<JsonLocation>,
}

#[derive(Deserialize)]
struct JsonLocation {
    line: u32,
    column: u32,
}

#[derive(Deserialize)]
struct CoverageFile {
    #[serde(default, rename = "s")]
    statements: BTreeMap<String, i64>,
    #[serde(default, rename = "f")]
    functions: BTreeMap<String, i64>,
    #[serde(default, rename = "b")]
    branches: BTreeMap<String, Vec<i64>>,
    #[serde(default, rename = "statementMap")]
    statement_map: BTreeMap<String, CoverageLoc>,
}

#[derive(Deserialize)]
struct CoverageLoc {
    start: CoveragePoint,
}

#[derive(Deserialize)]
struct CoveragePoint {
    line: u32,
}

fn basis_points((covered, total): (u64, u64)) -> Option<u32> {
    if total == 0 {
        return None;
    }
    u32::try_from(covered * 10_000 / total).ok()
}
