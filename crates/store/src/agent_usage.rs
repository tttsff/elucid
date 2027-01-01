//! Token usage per agent request. Rows belong to a session and disappear with
//! it. A missing count is stored as NULL and an estimate carries its own flag,
//! so neither can be mistaken for a number from the provider.

use super::{Store, StoreError};
use rusqlite::{OptionalExtension, Row, params};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentUsageRecord {
    pub session_id: String,
    pub model: String,
    /// The context size configured for the provider when the request was sent.
    pub context_tokens: u32,
    pub input_tokens: Option<u64>,
    pub input_estimated: bool,
    pub output_tokens: Option<u64>,
    pub output_estimated: bool,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentUsageSummary {
    pub requests: u64,
    pub reported_input_tokens: u64,
    pub reported_output_tokens: u64,
    pub estimated_input_tokens: u64,
    pub estimated_output_tokens: u64,
    /// Requests where the input or output count is unknown.
    pub incomplete_requests: u64,
    /// Replies stored before the session's first usage row.
    pub unrecorded_replies: u64,
    pub latest: Option<AgentUsageRecord>,
}

fn to_db(value: Option<u64>) -> Option<i64> {
    value.map(|value| i64::try_from(value).unwrap_or(i64::MAX))
}

fn from_db(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

fn row_to_usage(row: &Row<'_>) -> rusqlite::Result<AgentUsageRecord> {
    Ok(AgentUsageRecord {
        session_id: row.get(0)?,
        model: row.get(1)?,
        context_tokens: u32::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
        input_tokens: row.get::<_, Option<i64>>(3)?.map(from_db),
        input_estimated: row.get(4)?,
        output_tokens: row.get::<_, Option<i64>>(5)?.map(from_db),
        output_estimated: row.get(6)?,
        created_at_ms: row.get(7)?,
    })
}

impl Store {
    pub fn insert_agent_usage(&self, usage: &AgentUsageRecord) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO agent_usage
                (session_id, model, context_tokens, input_tokens, input_estimated,
                 output_tokens, output_estimated, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                &usage.session_id,
                &usage.model,
                i64::from(usage.context_tokens),
                to_db(usage.input_tokens),
                usage.input_estimated,
                to_db(usage.output_tokens),
                usage.output_estimated,
                usage.created_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn agent_usage(&self, session_id: &str) -> Result<AgentUsageSummary, StoreError> {
        let conn = self.lock()?;
        // TOTAL instead of SUM: it returns a float and cannot fail on overflow.
        let mut summary = conn.query_row(
            "SELECT COUNT(*),
                TOTAL(CASE WHEN input_estimated = 0 THEN input_tokens END),
                TOTAL(CASE WHEN output_estimated = 0 THEN output_tokens END),
                TOTAL(CASE WHEN input_estimated = 1 THEN input_tokens END),
                TOTAL(CASE WHEN output_estimated = 1 THEN output_tokens END),
                COUNT(CASE WHEN input_tokens IS NULL OR output_tokens IS NULL THEN 1 END),
                (SELECT COUNT(*) FROM agent_messages
                 WHERE session_id = ?1 AND role = 'assistant'
                   AND created_at_ms < COALESCE(
                       (SELECT MIN(created_at_ms) FROM agent_usage WHERE session_id = ?1),
                       9223372036854775807))
             FROM agent_usage WHERE session_id = ?1",
            params![session_id],
            |row| {
                let tokens = |index: usize| row.get::<_, f64>(index).map(|value| value as u64);
                Ok(AgentUsageSummary {
                    requests: from_db(row.get(0)?),
                    reported_input_tokens: tokens(1)?,
                    reported_output_tokens: tokens(2)?,
                    estimated_input_tokens: tokens(3)?,
                    estimated_output_tokens: tokens(4)?,
                    incomplete_requests: from_db(row.get(5)?),
                    unrecorded_replies: from_db(row.get(6)?),
                    latest: None,
                })
            },
        )?;
        summary.latest = conn
            .query_row(
                "SELECT session_id, model, context_tokens, input_tokens, input_estimated,
                        output_tokens, output_estimated, created_at_ms
                 FROM agent_usage WHERE session_id = ?1 ORDER BY id DESC LIMIT 1",
                params![session_id],
                row_to_usage,
            )
            .optional()?;
        Ok(summary)
    }
}
