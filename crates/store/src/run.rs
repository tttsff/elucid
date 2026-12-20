use super::{Store, StoreError, now_ms, path_text};
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSessionRecord {
    pub session_id: String,
    pub project_root: String,
    pub plan_json: String,
    pub state: String,
    pub started_at_ms: i64,
    pub finished_at_ms: Option<i64>,
    pub error: Option<String>,
}

fn session_row(row: &Row<'_>) -> rusqlite::Result<RunSessionRecord> {
    Ok(RunSessionRecord {
        session_id: row.get(0)?,
        project_root: row.get(1)?,
        plan_json: row.get(2)?,
        state: row.get(3)?,
        started_at_ms: row.get(4)?,
        finished_at_ms: row.get(5)?,
        error: row.get(6)?,
    })
}

impl Store {
    /// Persist the one saved run plan for a canonical project root. Detection
    /// never writes here; the Engine saves user-confirmed/edited plans.
    pub fn save_run_plan(&self, project_root: &Path, plan_json: &str) -> Result<(), StoreError> {
        let root_text = path_text(project_root);
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO run_plans (project_root, plan_json, updated_at_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(project_root) DO UPDATE SET
                 plan_json = excluded.plan_json,
                 updated_at_ms = excluded.updated_at_ms",
            params![&root_text, plan_json, now_ms()],
        )?;
        Ok(())
    }

    pub fn load_run_plan(&self, project_root: &Path) -> Result<Option<String>, StoreError> {
        let root_text = path_text(project_root);
        let conn = self.lock()?;
        let plan = conn
            .query_row(
                "SELECT plan_json FROM run_plans WHERE project_root = ?1",
                params![&root_text],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(plan)
    }

    pub fn delete_run_plan(&self, project_root: &Path) -> Result<(), StoreError> {
        let root_text = path_text(project_root);
        let conn = self.lock()?;
        conn.execute(
            "DELETE FROM run_plans WHERE project_root = ?1",
            params![&root_text],
        )?;
        Ok(())
    }
    pub fn save_run_session(&self, session: &RunSessionRecord) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO run_sessions (
                session_id, project_root, plan_json, state, started_at_ms, finished_at_ms, error
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(session_id) DO UPDATE SET
                project_root = excluded.project_root,
                plan_json = excluded.plan_json,
                state = excluded.state,
                started_at_ms = excluded.started_at_ms,
                finished_at_ms = excluded.finished_at_ms,
                error = excluded.error",
            params![
                &session.session_id,
                &session.project_root,
                &session.plan_json,
                &session.state,
                session.started_at_ms,
                session.finished_at_ms,
                session.error.as_deref(),
            ],
        )?;
        // A process can emit evidence before the Engine persists its session
        // row. Attach those actions once the project root is known.
        conn.execute(
            "UPDATE actions SET project_root = ?1
             WHERE session_id = ?2 AND project_root IS NULL",
            params![&session.project_root, &session.session_id],
        )?;
        Ok(())
    }

    pub fn finish_run_session(
        &self,
        session_id: &str,
        state: &str,
        finished_at_ms: i64,
        error: Option<&str>,
    ) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE run_sessions
             SET state = ?2, finished_at_ms = ?3, error = ?4
             WHERE session_id = ?1",
            params![session_id, state, finished_at_ms, error],
        )?;
        Ok(())
    }

    pub fn load_run_session(
        &self,
        session_id: &str,
    ) -> Result<Option<RunSessionRecord>, StoreError> {
        let conn = self.lock()?;
        let record = conn
            .query_row(
                "SELECT session_id, project_root, plan_json, state, started_at_ms, finished_at_ms, error
                 FROM run_sessions WHERE session_id = ?1",
                params![session_id],
                session_row,
            )
            .optional()?;
        Ok(record)
    }

    pub fn list_run_sessions(
        &self,
        project_root: &Path,
        limit: usize,
    ) -> Result<Vec<RunSessionRecord>, StoreError> {
        let root_text = path_text(project_root);
        let limit = i64::try_from(limit)
            .map_err(|_| StoreError::Conversion("run-session limit exceeds i64".to_owned()))?;
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT session_id, project_root, plan_json, state, started_at_ms, finished_at_ms, error
             FROM run_sessions
             WHERE project_root = ?1
             ORDER BY started_at_ms DESC, session_id DESC
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![&root_text, limit], session_row)?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row?);
        }
        Ok(records)
    }

    /// Called after the single-instance lock is acquired and stale process
    /// groups are cleaned. Rows still marked running from a dead Engine are
    /// reclassified as interrupted with a bounded error string.
    pub fn interrupt_running_sessions(
        &self,
        finished_at_ms: i64,
        error: &str,
    ) -> Result<usize, StoreError> {
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE run_sessions
             SET state = 'interrupted', finished_at_ms = ?1, error = ?2
             WHERE state = 'running'",
            params![finished_at_ms, error],
        )?;
        Ok(changed)
    }
}
