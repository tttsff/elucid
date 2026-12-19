use engine_domain::ids::IdError;
use engine_domain::{
    Action, ActionId, ActionKind, ActionStatus, Frame, SessionId, SourceRef, SourceResolution,
    SpanId, Stage, Step, StepKind, StepStatus, TraceId,
};
use rusqlite::{Connection, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

const ACTION_COLUMNS: &str = "id, session_id, kind, label, trigger_text, root_trace_ids, started_at_ms, ended_at_ms, duration_ms, status, source_refs";
const STEP_COLUMNS: &str = "trace_id, span_id, action_id, parent_span_id, kind, stage, name, service, status, error, started_at_ms, duration_ms, attributes, source, source_resolution, call_site, frames";

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("id error: {0}")]
    Id(#[from] IdError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("stored value conversion failed: {0}")]
    Conversion(String),
    #[error("store lock poisoned")]
    Poisoned,
    #[error("action not found: {0}")]
    ActionNotFound(String),
    #[error("step not found: {0}")]
    StepNotFound(String),
}

pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    pub fn open(data_dir: &Path) -> Result<Self, StoreError> {
        std::fs::create_dir_all(data_dir)?;
        let db_path = data_dir.join("engine.db");
        let mut conn = Connection::open(db_path)?;

        conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY NOT NULL,
                applied_at_ms INTEGER NOT NULL
            );",
        )?;

        let applied: i64 = conn.query_row(
            "SELECT COUNT(*) FROM schema_migrations WHERE version = 1",
            [],
            |row| row.get(0),
        )?;
        if applied == 0 {
            let tx = conn.transaction()?;
            tx.execute_batch(include_str!("migrations/0001_initial.sql"))?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at_ms) VALUES (1, ?1)",
                params![now_ms()],
            )?;
            tx.commit()?;
        }

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn insert_action(&self, action: &Action) -> Result<(), StoreError> {
        let kind = enum_text(&action.kind)?;
        let status = enum_text(&action.status)?;
        let root_trace_ids = serde_json::to_string(&action.root_trace_ids)?;
        let source_refs = serde_json::to_string(&action.source_refs)?;
        let duration_ms = action
            .duration_ms
            .map(|value| {
                i64::try_from(value).map_err(|_| {
                    StoreError::Conversion(format!("action duration {value} exceeds i64"))
                })
            })
            .transpose()?;

        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO actions (
                id, session_id, kind, label, trigger_text, root_trace_ids, started_at_ms,
                ended_at_ms, duration_ms, status, source_refs
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                &action.id.0,
                &action.session_id.0,
                &kind,
                &action.label,
                &action.trigger,
                &root_trace_ids,
                &action.started_at_ms,
                &action.ended_at_ms,
                &duration_ms,
                &status,
                &source_refs,
            ],
        )?;
        for trace_id in &action.root_trace_ids {
            tx.execute(
                "INSERT INTO action_traces (action_id, trace_id) VALUES (?1, ?2)",
                params![&action.id.0, &trace_id.0],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn end_action(
        &self,
        action_id: &ActionId,
        ended_at_ms: i64,
        status: ActionStatus,
    ) -> Result<(), StoreError> {
        let status = enum_text(&status)?;
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE actions
             SET ended_at_ms = ?1,
                 duration_ms = CASE
                     WHEN ?1 > started_at_ms THEN ?1 - started_at_ms
                     ELSE 0
                 END,
                 status = ?2
             WHERE id = ?3",
            params![ended_at_ms, status, &action_id.0],
        )?;
        if changed == 0 {
            return Err(StoreError::ActionNotFound(action_id.0.clone()));
        }
        Ok(())
    }

    pub fn find_action_by_trace(&self, trace_id: &TraceId) -> Result<Option<ActionId>, StoreError> {
        let conn = self.lock()?;
        let mut statement =
            conn.prepare("SELECT action_id FROM action_traces WHERE trace_id = ?1")?;
        let mut rows = statement.query(params![&trace_id.0])?;
        match rows.next()? {
            Some(row) => {
                let action_id: String = row.get(0)?;
                Ok(Some(ActionId::parse(&action_id)?))
            }
            None => Ok(None),
        }
    }

    pub fn insert_step(&self, step: &Step) -> Result<(), StoreError> {
        let kind = enum_text(&step.kind)?;
        let stage = enum_text(&step.stage)?;
        let status = enum_text(&step.status)?;
        let source_resolution = enum_text(&step.source_resolution)?;
        let attributes = serde_json::to_string(&step.attributes)?;
        let source = serde_json::to_string(&step.source)?;
        let call_site = serde_json::to_string(&step.call_site)?;
        let frames = serde_json::to_string(&step.frames)?;
        let duration_ms = i64::try_from(step.duration_ms).map_err(|_| {
            StoreError::Conversion(format!("step duration {} exceeds i64", step.duration_ms))
        })?;
        let action_id = step.action_id.as_ref().map(|id| id.0.clone());
        let parent_id = step.parent_id.as_ref().map(|id| id.0.clone());

        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO steps (
                trace_id, span_id, action_id, parent_span_id, kind, stage, name, service,
                status, error, started_at_ms, duration_ms, attributes, source, source_resolution,
                call_site, frames
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
            ON CONFLICT(trace_id, span_id) DO UPDATE SET
                action_id = COALESCE(steps.action_id, excluded.action_id)",
            params![
                &step.trace_id.0,
                &step.id.0,
                &action_id,
                &parent_id,
                &kind,
                &stage,
                &step.name,
                &step.service,
                &status,
                &step.error,
                &step.started_at_ms,
                &duration_ms,
                &attributes,
                &source,
                &source_resolution,
                &call_site,
                &frames,
            ],
        )?;
        Ok(())
    }

    pub fn attach_steps_by_trace(
        &self,
        trace_id: &TraceId,
        action_id: &ActionId,
    ) -> Result<usize, StoreError> {
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE steps SET action_id = ?1 WHERE trace_id = ?2 AND action_id IS NULL",
            params![&action_id.0, &trace_id.0],
        )?;
        Ok(changed)
    }

    pub fn update_step_end(
        &self,
        trace_id: &TraceId,
        span_id: &SpanId,
        ended_at_ms: i64,
        status: StepStatus,
    ) -> Result<(), StoreError> {
        let status = enum_text(&status)?;
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE steps
             SET duration_ms = CASE
                     WHEN ?1 > started_at_ms THEN ?1 - started_at_ms
                     ELSE 0
                 END,
                 status = ?2
             WHERE trace_id = ?3 AND span_id = ?4",
            params![ended_at_ms, status, &trace_id.0, &span_id.0],
        )?;
        if changed == 0 {
            return Err(StoreError::StepNotFound(format!("{trace_id}/{span_id}")));
        }
        Ok(())
    }

    pub fn list_actions(&self) -> Result<Vec<Action>, StoreError> {
        let conn = self.lock()?;
        let sql =
            format!("SELECT {ACTION_COLUMNS} FROM actions ORDER BY started_at_ms DESC, id DESC");
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query([])?;
        let mut actions = Vec::new();
        while let Some(row) = rows.next()? {
            actions.push(action_from_row(row)?);
        }
        Ok(actions)
    }

    pub fn get_action(&self, action_id: &ActionId) -> Result<Option<Action>, StoreError> {
        let conn = self.lock()?;
        let sql = format!("SELECT {ACTION_COLUMNS} FROM actions WHERE id = ?1");
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![&action_id.0])?;
        match rows.next()? {
            Some(row) => Ok(Some(action_from_row(row)?)),
            None => Ok(None),
        }
    }

    pub fn steps_for_action(&self, action_id: &ActionId) -> Result<Vec<Step>, StoreError> {
        let conn = self.lock()?;
        let sql = format!(
            "SELECT {STEP_COLUMNS} FROM steps
             WHERE action_id = ?1
             ORDER BY started_at_ms ASC, span_id ASC"
        );
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![&action_id.0])?;
        let mut steps = Vec::new();
        while let Some(row) = rows.next()? {
            steps.push(step_from_row(row)?);
        }
        Ok(steps)
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, StoreError> {
        self.conn.lock().map_err(|_| StoreError::Poisoned)
    }
}

fn enum_text<T: Serialize>(value: &T) -> Result<String, StoreError> {
    match serde_json::to_value(value)? {
        Value::String(text) => Ok(text),
        other => Err(StoreError::Conversion(format!(
            "expected an enum string, got {other}"
        ))),
    }
}

fn enum_from_text<T: DeserializeOwned>(text: &str) -> Result<T, StoreError> {
    Ok(serde_json::from_value(Value::String(text.to_owned()))?)
}

fn optional_duration(value: Option<i64>) -> Result<Option<u64>, StoreError> {
    value
        .map(|seconds| {
            u64::try_from(seconds)
                .map_err(|_| StoreError::Conversion(format!("negative duration: {seconds}")))
        })
        .transpose()
}

fn action_from_row(row: &Row<'_>) -> Result<Action, StoreError> {
    let id: String = row.get(0)?;
    let session_id: String = row.get(1)?;
    let kind: ActionKind = enum_from_text(&row.get::<_, String>(2)?)?;
    let label: String = row.get(3)?;
    let trigger: Option<String> = row.get(4)?;
    let root_trace_ids: Vec<TraceId> = serde_json::from_str(&row.get::<_, String>(5)?)?;
    let started_at_ms: i64 = row.get(6)?;
    let ended_at_ms: Option<i64> = row.get(7)?;
    let duration_ms = optional_duration(row.get(8)?)?;
    let status: ActionStatus = enum_from_text(&row.get::<_, String>(9)?)?;
    let source_refs: Vec<SourceRef> = serde_json::from_str(&row.get::<_, String>(10)?)?;

    Ok(Action {
        id: ActionId::parse(&id)?,
        session_id: SessionId::parse(&session_id)?,
        kind,
        label,
        trigger,
        root_trace_ids,
        started_at_ms,
        ended_at_ms,
        duration_ms,
        status,
        source_refs,
    })
}

fn step_from_row(row: &Row<'_>) -> Result<Step, StoreError> {
    let trace_id: TraceId = TraceId::parse(&row.get::<_, String>(0)?)?;
    let id: SpanId = SpanId::parse(&row.get::<_, String>(1)?)?;
    let action_id = row
        .get::<_, Option<String>>(2)?
        .as_deref()
        .map(ActionId::parse)
        .transpose()?;
    let parent_id = row
        .get::<_, Option<String>>(3)?
        .as_deref()
        .map(SpanId::parse)
        .transpose()?;
    let kind: StepKind = enum_from_text(&row.get::<_, String>(4)?)?;
    let stage: Stage = enum_from_text(&row.get::<_, String>(5)?)?;
    let name: String = row.get(6)?;
    let service: Option<String> = row.get(7)?;
    let status: StepStatus = enum_from_text(&row.get::<_, String>(8)?)?;
    let error: Option<String> = row.get(9)?;
    let started_at_ms: i64 = row.get(10)?;
    let duration_ms = u64::try_from(row.get::<_, i64>(11)?)
        .map_err(|_| StoreError::Conversion("negative step duration".to_owned()))?;
    let attributes: Value = serde_json::from_str(&row.get::<_, String>(12)?)?;
    let source: Option<SourceRef> = serde_json::from_str(&row.get::<_, String>(13)?)?;
    let source_resolution: SourceResolution = enum_from_text(&row.get::<_, String>(14)?)?;
    let call_site: Option<SourceRef> = serde_json::from_str(&row.get::<_, String>(15)?)?;
    let frames: Vec<Frame> = serde_json::from_str(&row.get::<_, String>(16)?)?;

    Ok(Step {
        id,
        trace_id,
        action_id,
        parent_id,
        kind,
        stage,
        name,
        service,
        status,
        error,
        started_at_ms,
        duration_ms,
        attributes,
        source,
        source_resolution,
        call_site,
        frames,
    })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::Store;
    use engine_domain::{
        Action, ActionId, ActionKind, ActionStatus, Frame, SessionId, SourceRef, SourceResolution,
        SpanId, Stage, Step, StepKind, StepStatus, TraceId,
    };
    use tempfile::tempdir;

    fn action_id(value: &str) -> ActionId {
        ActionId::parse(value).unwrap()
    }

    fn trace_id(fill: char) -> TraceId {
        TraceId::parse(&fill.to_string().repeat(32)).unwrap()
    }

    fn span_id(value: &str) -> SpanId {
        SpanId::parse(value).unwrap()
    }

    fn sample_source() -> SourceRef {
        SourceRef {
            path: "web/src/App.tsx".into(),
            start_line: 14,
            start_column: 5,
            end_line: None,
            end_column: None,
            symbol: Some("loadOrder".into()),
            language: Some("tsx".into()),
            resolution: SourceResolution::Direct,
            resolved_by: Some("test".into()),
            file_hash: Some("abc123".into()),
        }
    }

    fn sample_action(
        action_id: ActionId,
        started_at_ms: i64,
        root_trace_ids: Vec<TraceId>,
    ) -> Action {
        Action {
            id: action_id,
            session_id: SessionId::parse("01ARZ3NDEKTSV4RRFFQ69G5FAX").unwrap(),
            kind: ActionKind::Ui,
            label: "Click \"Load order\"".into(),
            trigger: Some("button#load-order".into()),
            root_trace_ids,
            started_at_ms,
            ended_at_ms: None,
            duration_ms: None,
            status: ActionStatus::Running,
            source_refs: vec![sample_source()],
        }
    }

    fn sample_step(
        trace_id: TraceId,
        action_id: Option<ActionId>,
        span_id: SpanId,
        started_at_ms: i64,
    ) -> Step {
        Step {
            id: span_id,
            trace_id,
            action_id,
            parent_id: None,
            kind: StepKind::HttpServer,
            stage: Stage::Backend,
            name: "GET /api/orders/1".into(),
            service: Some("fixture-web-sql".into()),
            status: StepStatus::Unset,
            error: None,
            started_at_ms,
            duration_ms: 0,
            attributes: serde_json::json!({"http.request.method": "GET"}),
            source: Some(sample_source()),
            source_resolution: SourceResolution::Direct,
            call_site: Some(sample_source()),
            frames: vec![Frame {
                function: Some("loadOrder".into()),
                file: "web/src/App.tsx".into(),
                line: 14,
                column: 5,
                is_application: true,
            }],
        }
    }

    #[test]
    fn insert_action_persists_and_lists_newest_first() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();

        let older = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            1_000,
            vec![trace_id('a')],
        );
        let newer = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAW"),
            2_000,
            vec![trace_id('b')],
        );
        store.insert_action(&older).unwrap();
        store.insert_action(&newer).unwrap();

        assert_eq!(
            store.list_actions().unwrap(),
            vec![newer.clone(), older.clone()]
        );
        assert_eq!(store.get_action(&older.id).unwrap(), Some(older));
    }

    #[test]
    fn find_action_by_trace_uses_action_traces() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let trace_a = trace_id('a');
        let trace_b = trace_id('b');
        let trace_c = trace_id('c');
        let action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            1_000,
            vec![trace_a.clone(), trace_b.clone()],
        );
        store.insert_action(&action).unwrap();

        assert_eq!(
            store.find_action_by_trace(&trace_a).unwrap(),
            Some(action.id.clone())
        );
        assert_eq!(
            store.find_action_by_trace(&trace_b).unwrap(),
            Some(action.id.clone())
        );
        assert_eq!(store.find_action_by_trace(&trace_c).unwrap(), None);
    }

    #[test]
    fn steps_can_precede_action_and_attach_later() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let trace = trace_id('a');
        let step = sample_step(trace.clone(), None, span_id("1111111111111111"), 1_000);
        store.insert_step(&step).unwrap();

        let action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            900,
            vec![trace.clone()],
        );
        store.insert_action(&action).unwrap();

        assert_eq!(store.attach_steps_by_trace(&trace, &action.id).unwrap(), 1);
        assert_eq!(store.attach_steps_by_trace(&trace, &action.id).unwrap(), 0);

        let steps = store.steps_for_action(&action.id).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].id, span_id("1111111111111111"));
        assert_eq!(steps[0].action_id, Some(action.id));
    }

    #[test]
    fn insert_step_is_idempotent_and_preserves_pending_attachment() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let trace = trace_id('a');
        let action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            900,
            vec![trace.clone()],
        );
        store.insert_action(&action).unwrap();

        let pending = sample_step(trace.clone(), None, span_id("1111111111111111"), 1_000);
        store.insert_step(&pending).unwrap();
        store.insert_step(&pending).unwrap();
        assert!(store.steps_for_action(&action.id).unwrap().is_empty());

        let attached = sample_step(
            trace.clone(),
            Some(action.id.clone()),
            span_id("1111111111111111"),
            1_000,
        );
        store.insert_step(&attached).unwrap();
        store.insert_step(&pending).unwrap();

        let steps = store.steps_for_action(&action.id).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].action_id, Some(action.id));
    }

    #[test]
    fn end_action_and_update_step_end_set_duration_and_status() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let trace = trace_id('a');
        let action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            1_000,
            vec![trace.clone()],
        );
        store.insert_action(&action).unwrap();
        store
            .end_action(&action.id, 1_250, ActionStatus::Completed)
            .unwrap();
        let ended = store.get_action(&action.id).unwrap().unwrap();
        assert_eq!(ended.ended_at_ms, Some(1_250));
        assert_eq!(ended.duration_ms, Some(250));
        assert_eq!(ended.status, ActionStatus::Completed);

        let step = sample_step(
            trace.clone(),
            Some(action.id.clone()),
            span_id("1111111111111111"),
            1_100,
        );
        store.insert_step(&step).unwrap();
        store
            .update_step_end(
                &trace,
                &span_id("1111111111111111"),
                1_150,
                StepStatus::Error,
            )
            .unwrap();

        let steps = store.steps_for_action(&action.id).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].duration_ms, 50);
        assert_eq!(steps[0].status, StepStatus::Error);
    }

    #[test]
    fn store_survives_reopen() {
        let dir = tempdir().unwrap();
        let trace = trace_id('a');
        let action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            1_000,
            vec![trace.clone()],
        );
        let step = sample_step(
            trace,
            Some(action.id.clone()),
            span_id("1111111111111111"),
            1_100,
        );

        {
            let store = Store::open(dir.path()).unwrap();
            store.insert_action(&action).unwrap();
            store.insert_step(&step).unwrap();
        }

        let store = Store::open(dir.path()).unwrap();
        assert_eq!(store.get_action(&action.id).unwrap(), Some(action));
        assert_eq!(
            store
                .steps_for_action(&step.action_id.clone().unwrap())
                .unwrap(),
            vec![step]
        );
    }
}
