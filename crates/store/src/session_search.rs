//! Bounded session recall reads and the P3-17 full agent-data wipe.
//!
//! Session recall searches only retained user/assistant messages. The FTS
//! index and every query repeat the role filter, so tool/context/tool-result
//! rows can never be returned. Raw message text is returned to the Engine,
//! which redacts it with `engine-secrets` before snippets or reads leave the
//! recall boundary.
//!
//! The administrative wipes here are deliberately separate from the existing
//! whole-evidence delete. They enumerate their own categories and counts; the
//! full wipe is never an alias for the narrower command.

use super::agent_memory::{bounded_fts_query, limit_i64, search_limit};
use super::{AgentDeleteCounts, Store, StoreError};
use rusqlite::params;
use serde::Serialize;
use std::path::Path;

/// Maximum number of user/assistant messages returned by one bounded read.
pub const SESSION_MESSAGE_PAGE_MAX: usize = 50;

/// One raw FTS hit. `content` is the complete stored message and must be
/// redacted before it is returned to a caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMessageSearchHit {
    pub message_id: String,
    pub session_id: String,
    pub project_root: String,
    pub session_title: String,
    pub role: String,
    pub content: String,
    pub created_at_ms: i64,
}

/// One raw retained user/assistant message. `content` must be redacted before
/// it is returned to a caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSessionMessageRecord {
    pub message_id: String,
    pub role: String,
    pub content: String,
    pub created_at_ms: i64,
}

/// One bounded page of retained user/assistant messages. `total` counts all
/// user/assistant rows in the session; tool/context/tool-result rows are
/// excluded from both the page and the total.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSessionMessagePage {
    pub total: u64,
    pub messages: Vec<AgentSessionMessageRecord>,
}

fn count_on(conn: &rusqlite::Connection, sql: &str) -> Result<u64, StoreError> {
    let value: i64 = conn.query_row(sql, [], |row| row.get(0))?;
    u64::try_from(value.max(0)).map_err(|_| StoreError::Conversion("negative row count".to_owned()))
}

impl Store {
    /// Bounded session FTS query. Only indexed user/assistant rows can match,
    /// and the role filter is repeated in the query. `project_root` is `None`
    /// only for the user-driven all-project History search; the agent recall
    /// path must gate `all_projects` before calling.
    pub fn search_agent_messages(
        &self,
        query: &str,
        project_root: Option<&Path>,
        limit: usize,
    ) -> Result<Vec<AgentMessageSearchHit>, StoreError> {
        let limit = search_limit(limit);
        if limit == 0 {
            return Ok(Vec::new());
        }
        let Some(match_query) = bounded_fts_query(query)? else {
            return Ok(Vec::new());
        };
        let root = project_root.map(|root| root.to_string_lossy().into_owned());
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT m.id, m.session_id, s.project_root, s.title, m.role, m.content,
                    m.created_at_ms
             FROM agent_messages_fts
             JOIN agent_messages m ON m.rowid = agent_messages_fts.rowid
             JOIN agent_sessions s ON s.id = m.session_id
             WHERE agent_messages_fts MATCH ?1
               AND m.role IN ('user', 'assistant')
               AND (?2 IS NULL OR s.project_root = ?2)
             ORDER BY bm25(agent_messages_fts), m.created_at_ms DESC, m.rowid ASC
             LIMIT ?3",
        )?;
        let mut rows =
            statement.query(params![&match_query, root.as_deref(), limit_i64(limit)?])?;
        let mut hits = Vec::new();
        while let Some(row) = rows.next()? {
            hits.push(AgentMessageSearchHit {
                message_id: row.get(0)?,
                session_id: row.get(1)?,
                project_root: row.get(2)?,
                session_title: row.get(3)?,
                role: row.get(4)?,
                content: row.get(5)?,
                created_at_ms: row.get(6)?,
            });
        }
        Ok(hits)
    }

    /// Distinct project roots that currently own retained agent sessions.
    /// Used only to resolve opaque History project filters; no content or
    /// counts are returned to the webview from this method directly.
    pub fn agent_session_projects(&self) -> Result<Vec<String>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT DISTINCT project_root FROM agent_sessions ORDER BY project_root ASC",
        )?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut projects = Vec::new();
        for row in rows {
            projects.push(row?);
        }
        Ok(projects)
    }

    /// Bounded read of retained user/assistant messages, oldest first. Tool,
    /// context and tool-result rows are never selected or counted. The caller
    /// must redact every returned content field before exposing it.
    pub fn agent_session_message_page(
        &self,
        session_id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<AgentSessionMessagePage, StoreError> {
        let limit = limit.min(SESSION_MESSAGE_PAGE_MAX);
        let conn = self.lock()?;
        let total: i64 = conn.query_row(
            "SELECT COUNT(*) FROM agent_messages
             WHERE session_id = ?1 AND role IN ('user', 'assistant')",
            params![session_id],
            |row| row.get(0),
        )?;
        let total = u64::try_from(total.max(0))
            .map_err(|_| StoreError::Conversion("negative row count".to_owned()))?;
        if limit == 0 {
            return Ok(AgentSessionMessagePage {
                total,
                messages: Vec::new(),
            });
        }
        let mut statement = conn.prepare(
            "SELECT id, role, content, created_at_ms
             FROM agent_messages
             WHERE session_id = ?1 AND role IN ('user', 'assistant')
             ORDER BY created_at_ms ASC, rowid ASC
             LIMIT ?2 OFFSET ?3",
        )?;
        let offset = i64::try_from(offset).unwrap_or(i64::MAX);
        let rows = statement.query_map(params![session_id, limit_i64(limit)?, offset], |row| {
            Ok(AgentSessionMessageRecord {
                message_id: row.get(0)?,
                role: row.get(1)?,
                content: row.get(2)?,
                created_at_ms: row.get(3)?,
            })
        })?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(row?);
        }
        Ok(AgentSessionMessagePage { total, messages })
    }

    /// P3-17 full breadth wipe. In one transaction it removes all retained
    /// evidence, agent sessions/messages/file changes and their indexes, all
    /// memory/profile/proposals/import batches and their indexes, and all skill
    /// preference/pin rows. It preserves skill roots, optional-root records,
    /// app settings, exports/backups and provider/web copies. File-layer
    /// staging and tokens are owned by the Engine and are not touched here.
    ///
    /// This method intentionally has its own SQL, enumerates its own counts and
    /// must never become an unnamed alias for the narrower whole-evidence
    /// delete.
    pub fn wipe_agent_data(&self) -> Result<AgentDeleteCounts, StoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let counts = AgentDeleteCounts {
            actions: Some(count_on(&tx, "SELECT COUNT(*) FROM actions")?),
            steps: Some(count_on(&tx, "SELECT COUNT(*) FROM steps")?),
            payloads: Some(count_on(&tx, "SELECT COUNT(*) FROM payloads")?),
            run_sessions: Some(count_on(&tx, "SELECT COUNT(*) FROM run_sessions")?),
            answers: Some(count_on(&tx, "SELECT COUNT(*) FROM ai_answers")?),
            agent_sessions: Some(count_on(&tx, "SELECT COUNT(*) FROM agent_sessions")?),
            agent_messages: Some(count_on(&tx, "SELECT COUNT(*) FROM agent_messages")?),
            agent_file_changes: Some(count_on(&tx, "SELECT COUNT(*) FROM agent_file_changes")?),
            memory_profiles: Some(count_on(&tx, "SELECT COUNT(*) FROM agent_profile")?),
            memory_entries: Some(count_on(&tx, "SELECT COUNT(*) FROM memory_entries")?),
            memory_proposals: Some(count_on(&tx, "SELECT COUNT(*) FROM memory_proposals")?),
            import_batches: Some(count_on(&tx, "SELECT COUNT(*) FROM import_batches")?),
            import_batch_items: Some(count_on(&tx, "SELECT COUNT(*) FROM import_batch_items")?),
            memory_index_rows: Some(count_on(&tx, "SELECT COUNT(*) FROM memory_entries")?),
            session_index_rows: Some(count_on(
                &tx,
                "SELECT COUNT(*) FROM agent_messages WHERE role IN ('user', 'assistant')",
            )?),
            skill_preferences: Some(count_on(&tx, "SELECT COUNT(*) FROM skill_preferences")?),
            skill_pins: Some(count_on(
                &tx,
                "SELECT COUNT(*) FROM skill_preferences
                 WHERE scope <> 'bundled' AND pinned_at_ms IS NOT NULL",
            )?),
            ..AgentDeleteCounts::default()
        };
        tx.execute("DELETE FROM actions", [])?;
        tx.execute("DELETE FROM steps", [])?;
        tx.execute("DELETE FROM payloads", [])?;
        tx.execute("DELETE FROM run_sessions", [])?;
        tx.execute("DELETE FROM ai_answers", [])?;
        tx.execute("DELETE FROM agent_file_changes", [])?;
        tx.execute("DELETE FROM agent_messages", [])?;
        tx.execute("DELETE FROM agent_sessions", [])?;
        tx.execute("DELETE FROM memory_proposals", [])?;
        tx.execute("DELETE FROM memory_entries", [])?;
        tx.execute("DELETE FROM import_batches", [])?;
        tx.execute("DELETE FROM agent_profile", [])?;
        tx.execute("DELETE FROM skill_preferences", [])?;
        tx.commit()?;
        Ok(counts)
    }
}
