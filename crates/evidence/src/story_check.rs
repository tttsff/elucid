//! Checks on recorded Stories: repeated database queries and before/after
//! comparison. Everything here reads stored evidence and never changes it.

use crate::redact::mask_sql_literals;
use engine_domain::{
    Action, SourceRef, SpanId, Stage, Step, StepKind, StepStatus, Story, StoryStep, TraceId,
};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::OnceLock;

/// Runs of one masked query in one Story before it is worth a warning. Two to
/// four runs are usually separate lookups; a loop over rows passes five quickly.
/// There is no minimum duration, because a local database answers in well under
/// a millisecond and would hide the loop that is slow in production.
pub const REPEATED_QUERY_MIN_RUNS: usize = 5;

/// A time difference counts only when it passes both limits. One run of each
/// Story is a single sample, so scheduling, garbage collection and caches alone
/// can move short steps by a large percentage and long steps by many
/// milliseconds.
pub const TIMING_MIN_DELTA_MS: u64 = 100;
pub const TIMING_MIN_PERCENT: u64 = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepeatedQuery {
    /// Hash of the query shape. Lets a caller remember a dismissal without
    /// storing any SQL.
    pub id: String,
    pub statement: String,
    pub count: usize,
    pub total_duration_ms: u64,
    /// Where the query was issued, most runs first.
    pub locations: Vec<QueryLocation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryLocation {
    /// The step that carries `source`: the query itself, or the closest caller
    /// when the database span has no source of its own.
    pub step_id: SpanId,
    pub source: Option<SourceRef>,
    pub count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TimingChange {
    Unchanged,
    Slower,
    Faster,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryComparison {
    pub before: StoryTotals,
    pub after: StoryTotals,
    pub timing: TimingChange,
    pub rows: Vec<ComparedStep>,
    pub timing_min_delta_ms: u64,
    pub timing_min_percent: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryTotals {
    pub action: Action,
    pub queries: usize,
}

/// All runs of one step, matched between the two Stories.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparedStep {
    pub kind: StepKind,
    pub stage: Stage,
    pub title: String,
    pub before: Option<StepRuns>,
    pub after: Option<StepRuns>,
    pub timing: TimingChange,
    pub new_errors: Vec<String>,
    /// Errors seen before that did not happen after.
    pub gone_errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepRuns {
    /// The first failing run, otherwise the first run.
    pub step_id: SpanId,
    pub source: Option<SourceRef>,
    pub count: usize,
    pub total_duration_ms: u64,
    /// Each different error once.
    pub errors: Vec<String>,
}

pub fn repeated_queries(story: &Story) -> Vec<RepeatedQuery> {
    let by_id: HashMap<(&TraceId, &SpanId), &Step> = story
        .steps
        .iter()
        .map(|item| ((&item.step.trace_id, &item.step.id), &item.step))
        .collect();
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, RepeatedQuery> = HashMap::new();

    for item in distinct_steps(story) {
        let step = &item.step;
        let Some(statement) = masked_statement(step) else {
            continue;
        };
        let shape = query_shape(&statement);
        if is_transaction_control(&shape) {
            continue;
        }
        let group = groups.entry(shape.clone()).or_insert_with(|| {
            order.push(shape.clone());
            RepeatedQuery {
                id: sha256_hex(&shape),
                statement,
                count: 0,
                total_duration_ms: 0,
                locations: Vec::new(),
            }
        });
        group.count += 1;
        group.total_duration_ms = group.total_duration_ms.saturating_add(step.duration_ms);
        let (owner, source) = located_step(step, &by_id);
        match group
            .locations
            .iter_mut()
            .find(|location| line_of(location.source.as_ref()) == line_of(source))
        {
            Some(location) => location.count += 1,
            None => group.locations.push(QueryLocation {
                step_id: owner.id.clone(),
                source: source.cloned(),
                count: 1,
            }),
        }
    }

    let mut repeated: Vec<RepeatedQuery> = order
        .into_iter()
        .filter_map(|shape| groups.remove(&shape))
        .filter(|group| group.count >= REPEATED_QUERY_MIN_RUNS)
        .collect();
    for group in &mut repeated {
        group
            .locations
            .sort_by_key(|location| std::cmp::Reverse(location.count));
    }
    repeated.sort_by_key(|group| std::cmp::Reverse(group.count));
    repeated
}

pub fn compare_stories(before: &Story, after: &Story) -> StoryComparison {
    let old = StepGroups::collect(before);
    let new = StepGroups::collect(after);

    // Keep the order of the earlier Story and place each new step after the
    // step it followed in the later one.
    let mut keys = old.order.clone();
    let mut insert_at = 0;
    for key in &new.order {
        match keys.iter().position(|known| known == key) {
            Some(position) => insert_at = position + 1,
            None => {
                keys.insert(insert_at, key.clone());
                insert_at += 1;
            }
        }
    }

    let rows = keys
        .iter()
        .filter_map(|key| {
            let left = old.groups.get(key);
            let right = new.groups.get(key);
            let shown = right.or(left)?;
            Some(ComparedStep {
                kind: shown.kind,
                stage: shown.stage,
                title: shown.title.clone(),
                timing: match (left, right) {
                    (Some(left), Some(right)) => {
                        timing_change(left.runs.total_duration_ms, right.runs.total_duration_ms)
                    }
                    _ => TimingChange::Unchanged,
                },
                new_errors: errors_only_in(right, left),
                gone_errors: errors_only_in(left, right),
                before: left.map(|group| group.runs.clone()),
                after: right.map(|group| group.runs.clone()),
            })
        })
        .collect();

    StoryComparison {
        timing: match (before.action.duration_ms, after.action.duration_ms) {
            (Some(before), Some(after)) => timing_change(before, after),
            _ => TimingChange::Unchanged,
        },
        before: totals(before, &old),
        after: totals(after, &new),
        rows,
        timing_min_delta_ms: TIMING_MIN_DELTA_MS,
        timing_min_percent: TIMING_MIN_PERCENT,
    }
}

fn totals(story: &Story, groups: &StepGroups) -> StoryTotals {
    StoryTotals {
        action: story.action.clone(),
        queries: groups
            .groups
            .values()
            .filter(|group| group.kind == StepKind::DbQuery)
            .map(|group| group.runs.count)
            .sum(),
    }
}

/// The percentage is measured against the shorter run, so swapping the two
/// Stories turns "slower" into "faster" and never into "unchanged".
fn timing_change(before_ms: u64, after_ms: u64) -> TimingChange {
    let delta = before_ms.abs_diff(after_ms);
    let shorter = before_ms.min(after_ms);
    if delta < TIMING_MIN_DELTA_MS
        || delta.saturating_mul(100) < shorter.saturating_mul(TIMING_MIN_PERCENT)
    {
        TimingChange::Unchanged
    } else if after_ms > before_ms {
        TimingChange::Slower
    } else {
        TimingChange::Faster
    }
}

type StepKey = (StepKind, String);

struct StepGroup {
    kind: StepKind,
    stage: Stage,
    title: String,
    runs: StepRuns,
    /// Comparable form of each entry in `runs.errors`.
    stable_errors: Vec<String>,
}

struct StepGroups {
    order: Vec<StepKey>,
    groups: HashMap<StepKey, StepGroup>,
}

impl StepGroups {
    fn collect(story: &Story) -> Self {
        let mut order = Vec::new();
        let mut groups: HashMap<StepKey, StepGroup> = HashMap::new();
        for item in distinct_steps(story) {
            let step = &item.step;
            let (key, title) = match masked_statement(step) {
                Some(statement) => ((step.kind, query_shape(&statement)), statement),
                None => ((step.kind, stable_name(step)), item.title.clone()),
            };
            let group = groups.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                StepGroup {
                    kind: step.kind,
                    stage: step.stage,
                    title,
                    runs: StepRuns {
                        step_id: step.id.clone(),
                        source: step.source.as_ref().or(step.call_site.as_ref()).cloned(),
                        count: 0,
                        total_duration_ms: 0,
                        errors: Vec::new(),
                    },
                    stable_errors: Vec::new(),
                }
            });
            group.runs.count += 1;
            group.runs.total_duration_ms = group
                .runs
                .total_duration_ms
                .saturating_add(step.duration_ms);
            if let Some(error) = step_error(step) {
                if group.stable_errors.is_empty() {
                    group.runs.step_id = step.id.clone();
                    group.runs.source = step.source.as_ref().or(step.call_site.as_ref()).cloned();
                }
                let stable = mask_volatile(&error);
                if !group.stable_errors.contains(&stable) {
                    group.stable_errors.push(stable);
                    group.runs.errors.push(error);
                }
            }
        }
        Self { order, groups }
    }
}

fn errors_only_in(group: Option<&StepGroup>, other: Option<&StepGroup>) -> Vec<String> {
    let Some(group) = group else {
        return Vec::new();
    };
    group
        .stable_errors
        .iter()
        .zip(&group.runs.errors)
        .filter(|(stable, _)| !other.is_some_and(|other| other.stable_errors.contains(stable)))
        .map(|(_, error)| error.clone())
        .collect()
}

/// Story steps without the inner copy of a query that two instrumentation
/// layers both reported, for example an ORM span around its driver span.
fn distinct_steps(story: &Story) -> Vec<&StoryStep> {
    let mut ancestors: Vec<Option<String>> = Vec::new();
    let mut distinct = Vec::with_capacity(story.steps.len());
    for item in &story.steps {
        let depth = usize::try_from(item.depth).unwrap_or(usize::MAX);
        ancestors.truncate(depth);
        let shape = masked_statement(&item.step).map(|statement| query_shape(&statement));
        if shape.is_none() || !ancestors.contains(&shape) {
            distinct.push(item);
        }
        ancestors.push(shape);
    }
    distinct
}

fn masked_statement(step: &Step) -> Option<String> {
    if step.kind != StepKind::DbQuery {
        return None;
    }
    let statement = ["db.query.text", "db.statement"]
        .iter()
        .find_map(|key| step.attributes.get(*key).and_then(Value::as_str))?
        .trim();
    (!statement.is_empty()).then(|| mask_sql_literals(statement))
}

/// Same query text regardless of layout and of how many values an `IN` list or
/// a `VALUES` row holds.
fn query_shape(masked: &str) -> String {
    static LIST: OnceLock<Regex> = OnceLock::new();
    let list = LIST.get_or_init(|| {
        Regex::new(r"\(\s*(?:\?|\$\d+|%s)(?:\s*,\s*(?:\?|\$\d+|%s))*\s*\)")
            .expect("placeholder list regex is valid")
    });
    let compact = masked.split_whitespace().collect::<Vec<_>>().join(" ");
    list.replace_all(&compact, "(?)")
        .trim_end_matches(';')
        .to_owned()
}

fn is_transaction_control(shape: &str) -> bool {
    let first = shape
        .split(|character: char| !character.is_ascii_alphabetic())
        .next()
        .unwrap_or_default();
    [
        "begin",
        "start",
        "commit",
        "rollback",
        "savepoint",
        "release",
    ]
    .iter()
    .any(|keyword| first.eq_ignore_ascii_case(keyword))
}

/// Step name without the parts that differ between two runs of the same code:
/// ids, ports and query strings.
fn stable_name(step: &Step) -> String {
    let name = match step.kind {
        StepKind::HttpClient
        | StepKind::HttpServer
        | StepKind::Navigation
        | StepKind::WebSocket => step.name.split('?').next().unwrap_or_default(),
        _ => step.name.as_str(),
    };
    mask_volatile(name)
}

fn mask_volatile(text: &str) -> String {
    static VOLATILE: OnceLock<Regex> = OnceLock::new();
    VOLATILE
        .get_or_init(|| {
            Regex::new(
                r"\b(?:[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}|[0-9a-fA-F]{16,}|\d+)\b",
            )
            .expect("volatile text regex is valid")
        })
        .replace_all(text, "#")
        .into_owned()
}

fn step_error(step: &Step) -> Option<String> {
    let http_status = ["http.response.status_code", "http.status_code"]
        .iter()
        .find_map(|key| step.attributes.get(*key).and_then(Value::as_u64))
        .filter(|status| *status >= 400)
        .map(|status| format!("HTTP {status}"));
    let failed = step.status == StepStatus::Error || step.kind == StepKind::Error;
    // The browser recorder reports any answered request as ok, so the response
    // status has to be read separately.
    if !failed {
        return http_status;
    }
    step.error
        .as_deref()
        .map(str::trim)
        .filter(|error| !error.is_empty())
        .map(str::to_owned)
        .or(http_status)
        .or_else(|| Some("Failed without a message".to_owned()))
}

/// The step itself when it has a source line, otherwise its closest caller
/// that does. Automatic database instrumentation rarely records a line.
fn located_step<'a>(
    step: &'a Step,
    by_id: &HashMap<(&TraceId, &SpanId), &'a Step>,
) -> (&'a Step, Option<&'a SourceRef>) {
    let mut current = step;
    for _ in 0..=by_id.len() {
        if let Some(source) = current.source.as_ref().or(current.call_site.as_ref()) {
            return (current, Some(source));
        }
        let Some(parent) = current
            .parent_id
            .as_ref()
            .and_then(|parent| by_id.get(&(&current.trace_id, parent)))
        else {
            break;
        };
        current = parent;
    }
    (step, None)
}

fn line_of(source: Option<&SourceRef>) -> Option<(&str, u32)> {
    source.map(|source| (source.path.as_str(), source.start_line))
}

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_story;
    use engine_domain::{ActionId, ActionKind, ActionStatus, SessionId, SourceResolution};
    use serde_json::json;

    const ORDER_SQL: &str = "SELECT id, item FROM orders WHERE customer_id = ?";

    struct Recording {
        steps: Vec<Step>,
    }

    impl Recording {
        fn new() -> Self {
            Self { steps: Vec::new() }
        }

        fn add(&mut self, parent: Option<&SpanId>, kind: StepKind, name: &str) -> &mut Step {
            let number = self.steps.len() + 1;
            self.steps.push(Step {
                id: SpanId::parse(&format!("{number:016x}")).unwrap(),
                trace_id: TraceId::parse("0123456789abcdef0123456789abcdef").unwrap(),
                action_id: None,
                parent_id: parent.cloned(),
                kind,
                stage: match kind {
                    StepKind::DbQuery => Stage::Data,
                    StepKind::HttpClient => Stage::Network,
                    _ => Stage::Backend,
                },
                name: name.to_owned(),
                service: None,
                status: StepStatus::Ok,
                error: None,
                started_at_ms: i64::try_from(number).unwrap(),
                duration_ms: 1,
                attributes: json!({}),
                source: None,
                source_resolution: SourceResolution::Unknown,
                call_site: None,
                frames: Vec::new(),
                links: Vec::new(),
                language: None,
                process_id: None,
                adapter: None,
                raw_evidence: None,
                values: Vec::new(),
            });
            self.steps.last_mut().unwrap()
        }

        fn query(&mut self, parent: Option<&SpanId>, statement: &str) -> &mut Step {
            let step = self.add(parent, StepKind::DbQuery, "SELECT");
            step.attributes = json!({"db.system": "sqlite", "db.statement": statement});
            step
        }

        fn story(&self, duration_ms: Option<u64>) -> Story {
            let action = Action {
                id: ActionId::generate(),
                session_id: SessionId::generate(),
                kind: ActionKind::Ui,
                label: "Click \"Load orders\"".into(),
                trigger: None,
                root_trace_ids: Vec::new(),
                started_at_ms: 0,
                ended_at_ms: None,
                duration_ms,
                status: ActionStatus::Completed,
                source_refs: Vec::new(),
                root_provenance: None,
            };
            build_story(&action, &self.steps)
        }
    }

    fn source(path: &str, line: u32) -> SourceRef {
        SourceRef {
            path: path.into(),
            start_line: line,
            start_column: 1,
            end_line: None,
            end_column: None,
            symbol: None,
            language: None,
            resolution: SourceResolution::Direct,
            resolved_by: None,
            file_hash: None,
            ucm_node_id: None,
        }
    }

    fn row<'a>(comparison: &'a StoryComparison, title: &str) -> &'a ComparedStep {
        comparison
            .rows
            .iter()
            .find(|row| row.title == title)
            .unwrap_or_else(|| panic!("no row {title}: {:?}", comparison.rows))
    }

    #[test]
    fn repeated_query_is_reported_from_the_fifth_run() {
        let mut recording = Recording::new();
        for id in 0..REPEATED_QUERY_MIN_RUNS - 1 {
            recording
                .query(None, &format!("SELECT * FROM orders WHERE id = {id}"))
                .source = Some(source("src/orders.js", 12));
        }
        assert!(repeated_queries(&recording.story(None)).is_empty());

        recording
            .query(None, "SELECT *\n  FROM orders\n  WHERE id = 99;")
            .source = Some(source("src/orders.js", 30));
        let repeated = repeated_queries(&recording.story(None));
        assert_eq!(repeated.len(), 1);
        assert_eq!(repeated[0].count, 5);
        assert_eq!(repeated[0].total_duration_ms, 5);
        assert_eq!(repeated[0].statement, "SELECT * FROM orders WHERE id = ?");
        let lines: Vec<(u32, usize)> = repeated[0]
            .locations
            .iter()
            .map(|location| (location.source.as_ref().unwrap().start_line, location.count))
            .collect();
        assert_eq!(lines, vec![(12, 4), (30, 1)]);
    }

    #[test]
    fn different_queries_and_transaction_control_do_not_add_up() {
        let mut recording = Recording::new();
        for index in 0..8 {
            recording.query(None, "BEGIN");
            recording.query(None, &format!("SELECT * FROM table_{index}"));
            recording.query(None, "COMMIT");
        }
        assert!(repeated_queries(&recording.story(None)).is_empty());
    }

    #[test]
    fn in_lists_of_different_length_are_the_same_query() {
        assert_eq!(
            query_shape("SELECT a FROM t WHERE id IN (?, ?, ?)"),
            query_shape("SELECT a FROM t WHERE id IN ($1,$2);"),
        );
        assert_ne!(
            query_shape("SELECT a FROM t WHERE id IN (?)"),
            query_shape("SELECT a FROM u WHERE id IN (?)"),
        );
    }

    #[test]
    fn nested_spans_for_one_query_count_once() {
        let mut recording = Recording::new();
        for _ in 0..3 {
            let orm = recording.query(None, ORDER_SQL).id.clone();
            recording.query(Some(&orm), ORDER_SQL);
        }
        let story = recording.story(None);
        assert!(repeated_queries(&story).is_empty());
        assert_eq!(compare_stories(&story, &story).before.queries, 3);
    }

    #[test]
    fn query_without_a_line_links_to_the_closest_caller() {
        let mut recording = Recording::new();
        let method = recording.add(None, StepKind::Method, "OrderService.load");
        method.source = Some(source("src/OrderService.java", 41));
        let method_id = method.id.clone();
        for _ in 0..5 {
            recording.query(Some(&method_id), ORDER_SQL);
        }
        let repeated = repeated_queries(&recording.story(None));
        assert_eq!(repeated[0].locations.len(), 1);
        let location = &repeated[0].locations[0];
        assert_eq!(location.step_id, method_id);
        assert_eq!(location.source.as_ref().unwrap().start_line, 41);
        assert_eq!(location.count, 5);
    }

    #[test]
    fn unmasked_legacy_statements_never_leave_the_check() {
        let mut recording = Recording::new();
        for _ in 0..5 {
            recording.query(None, "SELECT * FROM users WHERE email = 'ada@example.com'");
        }
        let text = serde_json::to_string(&repeated_queries(&recording.story(None))).unwrap();
        assert!(!text.contains("ada@example.com"), "{text}");
    }

    #[test]
    fn timing_needs_both_a_large_delta_and_a_large_share() {
        assert_eq!(timing_change(2, 40), TimingChange::Unchanged);
        assert_eq!(timing_change(10, 109), TimingChange::Unchanged);
        assert_eq!(timing_change(10, 110), TimingChange::Slower);
        assert_eq!(timing_change(1_000, 1_499), TimingChange::Unchanged);
        assert_eq!(timing_change(1_000, 1_500), TimingChange::Slower);
        assert_eq!(timing_change(1_500, 1_000), TimingChange::Faster);
        assert_eq!(timing_change(0, 0), TimingChange::Unchanged);
    }

    #[test]
    fn identical_runs_with_new_ids_and_ports_show_no_change() {
        let record = |order: u32, port: u32, duration_ms: u64| {
            let mut recording = Recording::new();
            let request = recording.add(
                None,
                StepKind::HttpClient,
                &format!("GET http://127.0.0.1:{port}/api/orders/{order}?t={order}"),
            );
            request.duration_ms = duration_ms;
            let request = request.id.clone();
            recording.query(
                Some(&request),
                &format!("SELECT 1 FROM t WHERE id = {order}"),
            );
            recording.story(Some(700 + duration_ms))
        };
        let comparison = compare_stories(&record(1, 4100, 12), &record(27, 4200, 31));
        assert_eq!(comparison.timing, TimingChange::Unchanged);
        assert_eq!(comparison.rows.len(), 2);
        for row in &comparison.rows {
            assert!(row.before.is_some() && row.after.is_some(), "{row:?}");
            assert_eq!(row.timing, TimingChange::Unchanged);
            assert!(row.new_errors.is_empty() && row.gone_errors.is_empty());
        }
    }

    #[test]
    fn comparison_reports_errors_missing_steps_timing_and_query_counts() {
        let mut before = Recording::new();
        let request = before.add(None, StepKind::HttpClient, "GET /api/orders");
        request.duration_ms = 20;
        request.attributes = json!({"http.response.status_code": 200});
        let request = request.id.clone();
        before.query(Some(&request), ORDER_SQL);
        before.add(Some(&request), StepKind::Cache, "cache.set orders");

        let mut after = Recording::new();
        let request = after.add(None, StepKind::HttpClient, "GET /api/orders");
        request.duration_ms = 420;
        request.attributes = json!({"http.response.status_code": 500});
        let request = request.id.clone();
        after.add(Some(&request), StepKind::Method, "audit");
        for _ in 0..6 {
            after.query(Some(&request), ORDER_SQL);
        }
        let failed = after.query(Some(&request), ORDER_SQL);
        failed.status = StepStatus::Error;
        failed.error = Some("database is locked".into());
        let failed = failed.id.clone();

        let (before, after) = (before.story(Some(720)), after.story(Some(1_120)));
        let comparison = compare_stories(&before, &after);
        let titles: Vec<&str> = comparison
            .rows
            .iter()
            .map(|row| row.title.as_str())
            .collect();
        assert_eq!(
            titles,
            vec!["GET /api/orders", "audit", ORDER_SQL, "cache.set orders"]
        );
        assert_eq!(
            (comparison.before.queries, comparison.after.queries),
            (1, 7)
        );
        assert_eq!(comparison.timing, TimingChange::Slower);

        let request = row(&comparison, "GET /api/orders");
        assert_eq!(request.timing, TimingChange::Slower);
        assert_eq!(request.new_errors, vec!["HTTP 500"]);
        let query = row(&comparison, ORDER_SQL);
        assert_eq!(query.new_errors, vec!["database is locked"]);
        assert_eq!(query.after.as_ref().unwrap().step_id, failed);
        assert_eq!(query.timing, TimingChange::Unchanged);
        assert!(row(&comparison, "cache.set orders").after.is_none());
        assert!(row(&comparison, "audit").before.is_none());

        let reversed = compare_stories(&after, &before);
        let request = row(&reversed, "GET /api/orders");
        assert_eq!(request.timing, TimingChange::Faster);
        assert!(request.new_errors.is_empty());
        assert_eq!(request.gone_errors, vec!["HTTP 500"]);
    }

    #[test]
    fn an_error_that_was_already_there_is_not_new() {
        let record = |order: u32, message: &str| {
            let mut recording = Recording::new();
            let step = recording.add(None, StepKind::HttpServer, "GET /api/orders");
            step.status = StepStatus::Error;
            step.error = Some(format!("{message} {order}"));
            recording.story(None)
        };
        let same = compare_stories(&record(1, "no order"), &record(2, "no order"));
        assert!(same.rows[0].new_errors.is_empty());
        assert_eq!(
            same.rows[0].after.as_ref().unwrap().errors,
            vec!["no order 2"]
        );
        let changed = compare_stories(&record(1, "no order"), &record(1, "timeout for"));
        assert_eq!(changed.rows[0].new_errors, vec!["timeout for 1"]);
        assert_eq!(changed.rows[0].gone_errors, vec!["no order 1"]);
    }
}
