use super::{Store, StoreError, path_text};
use engine_search::{EmbeddingModelInfo, SearchChunk, VectorRecord};
use rusqlite::{OptionalExtension, Row, Transaction, params};

const CHUNK_COLUMNS: &str = "c.chunk_id, c.path, c.language, c.kind, c.symbol_name, c.qualified_name, c.origin, c.confidence, c.start_line, c.end_line, c.title, c.body, c.document, c.content_hash, c.tokens";

#[derive(Debug, Clone, PartialEq)]
pub struct LexicalHit {
    pub chunk: SearchChunk,
    /// Positive relevance: the negated SQLite FTS5 bm25 score.
    pub score: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchCoverage {
    pub total_chunks: usize,
    pub embedded_chunks: usize,
}

pub(crate) fn replace_search_chunks(
    tx: &Transaction<'_>,
    project_root: &str,
    chunks: &[SearchChunk],
) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM search_chunks WHERE project_root = ?1",
        params![project_root],
    )?;
    {
        let mut statement = tx.prepare(
            "INSERT INTO search_chunks (
                project_root, chunk_id, path, language, kind, symbol_name,
                qualified_name, origin, confidence, start_line, end_line,
                title, body, document, content_hash, tokens
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        )?;
        for chunk in chunks {
            statement.execute(params![
                project_root,
                &chunk.id,
                &chunk.path,
                chunk.language.as_deref(),
                &chunk.kind,
                chunk.symbol_name.as_deref(),
                chunk.qualified_name.as_deref(),
                chunk.origin.as_deref(),
                chunk.confidence.as_deref(),
                i64::from(chunk.start_line),
                i64::from(chunk.end_line),
                &chunk.title,
                &chunk.body,
                &chunk.document,
                &chunk.content_hash,
                &chunk.tokens,
            ])?;
        }
    }
    tx.execute(
        "DELETE FROM search_vectors
         WHERE project_root = ?1
           AND chunk_id NOT IN (SELECT chunk_id FROM search_chunks WHERE project_root = ?1)",
        params![project_root],
    )?;
    Ok(())
}

impl Store {
    pub fn save_search_vectors(
        &self,
        project_root: &std::path::Path,
        info: &EmbeddingModelInfo,
        vectors: &[(String, Vec<f32>)],
        content_hashes: &[(String, String)],
    ) -> Result<(), StoreError> {
        let root_text = path_text(project_root);
        let dimension = i64::try_from(info.dimension)
            .map_err(|_| StoreError::Conversion("embedding dimension exceeds i64".to_owned()))?;
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        {
            let mut statement = tx.prepare(
                "INSERT INTO search_vectors (
                    project_root, chunk_id, model_id, model_version,
                    prompt_version, dimension, content_hash, vector
                 )
                 SELECT ?1, c.chunk_id, ?2, ?3, ?4, ?5, c.content_hash, ?6
                 FROM search_chunks c
                 WHERE c.project_root = ?1 AND c.chunk_id = ?7 AND c.content_hash = ?8
                 ON CONFLICT(project_root, chunk_id, model_id, model_version, prompt_version)
                 DO UPDATE SET
                    dimension = excluded.dimension,
                    content_hash = excluded.content_hash,
                    vector = excluded.vector",
            )?;
            for (chunk_id, vector) in vectors {
                if vector.len() != info.dimension {
                    return Err(StoreError::Conversion(format!(
                        "vector for chunk {chunk_id} has {} dimensions, expected {}",
                        vector.len(),
                        info.dimension
                    )));
                }
                let Some(content_hash) = content_hashes
                    .iter()
                    .find(|(id, _)| id == chunk_id)
                    .map(|(_, hash)| hash)
                else {
                    return Err(StoreError::Conversion(format!(
                        "no content hash supplied for chunk {chunk_id}"
                    )));
                };
                let mut blob = Vec::with_capacity(vector.len() * 4);
                for value in vector {
                    blob.extend_from_slice(&value.to_le_bytes());
                }
                let written = statement.execute(params![
                    &root_text,
                    &info.id,
                    &info.version,
                    &info.prompt_version,
                    dimension,
                    blob,
                    chunk_id,
                    content_hash,
                ])?;
                if written == 0 {
                    return Err(StoreError::Conversion(format!(
                        "chunk {chunk_id} changed while its vector was being saved"
                    )));
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_search_vectors(
        &self,
        project_root: &std::path::Path,
        info: &EmbeddingModelInfo,
    ) -> Result<Vec<VectorRecord>, StoreError> {
        let root_text = path_text(project_root);
        let dimension = i64::try_from(info.dimension)
            .map_err(|_| StoreError::Conversion("embedding dimension exceeds i64".to_owned()))?;
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT chunk_id, vector, dimension, content_hash
             FROM search_vectors
             WHERE project_root = ?1
               AND model_id = ?2
               AND model_version = ?3
               AND prompt_version = ?4
               AND dimension = ?5
             ORDER BY chunk_id",
        )?;
        let mut rows = statement.query(params![
            &root_text,
            &info.id,
            &info.version,
            &info.prompt_version,
            dimension
        ])?;
        let mut records = Vec::new();
        while let Some(row) = rows.next()? {
            let chunk_id: String = row.get(0)?;
            let blob: Vec<u8> = row.get(1)?;
            let dimension: i64 = row.get(2)?;
            let content_hash: String = row.get(3)?;
            let expected_bytes = dimension.checked_mul(4).ok_or_else(|| {
                StoreError::Conversion("stored vector dimension overflows".to_owned())
            })?;
            if i64::try_from(blob.len()).ok() != Some(expected_bytes) {
                return Err(StoreError::Conversion(format!(
                    "stored vector for chunk {chunk_id} has {} bytes, expected {expected_bytes}",
                    blob.len()
                )));
            }
            let vector = blob
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| f32::from_le_bytes(*bytes))
                .collect::<Vec<_>>();
            records.push(VectorRecord {
                chunk_id,
                vector,
                content_hash,
            });
        }
        Ok(records)
    }

    pub fn search_coverage(
        &self,
        project_root: &std::path::Path,
        info: &EmbeddingModelInfo,
    ) -> Result<SearchCoverage, StoreError> {
        let root_text = path_text(project_root);
        let dimension = i64::try_from(info.dimension)
            .map_err(|_| StoreError::Conversion("embedding dimension exceeds i64".to_owned()))?;
        let conn = self.lock()?;
        let total: i64 = conn.query_row(
            "SELECT COUNT(*) FROM search_chunks WHERE project_root = ?1",
            params![&root_text],
            |row| row.get(0),
        )?;
        let embedded: i64 = conn.query_row(
            "SELECT COUNT(*)
             FROM search_chunks c
             JOIN search_vectors v
               ON v.project_root = c.project_root
              AND v.chunk_id = c.chunk_id
              AND v.content_hash = c.content_hash
             WHERE c.project_root = ?1
               AND v.model_id = ?2
               AND v.model_version = ?3
               AND v.prompt_version = ?4
               AND v.dimension = ?5",
            params![
                &root_text,
                &info.id,
                &info.version,
                &info.prompt_version,
                dimension
            ],
            |row| row.get(0),
        )?;
        Ok(SearchCoverage {
            total_chunks: usize::try_from(total)
                .map_err(|_| StoreError::Conversion("chunk count exceeds usize".to_owned()))?,
            embedded_chunks: usize::try_from(embedded)
                .map_err(|_| StoreError::Conversion("vector count exceeds usize".to_owned()))?,
        })
    }

    /// The first `limit` chunks without a current vector.
    pub fn chunks_missing_vectors(
        &self,
        project_root: &std::path::Path,
        info: &EmbeddingModelInfo,
        limit: usize,
    ) -> Result<Vec<SearchChunk>, StoreError> {
        let root_text = path_text(project_root);
        let dimension = i64::try_from(info.dimension)
            .map_err(|_| StoreError::Conversion("embedding dimension exceeds i64".to_owned()))?;
        let conn = self.lock()?;
        let sql = format!(
            "SELECT {CHUNK_COLUMNS}
             FROM search_chunks c
             WHERE c.project_root = ?1
               AND NOT EXISTS (
                   SELECT 1 FROM search_vectors v
                   WHERE v.project_root = c.project_root
                     AND v.chunk_id = c.chunk_id
                     AND v.model_id = ?2
                     AND v.model_version = ?3
                     AND v.prompt_version = ?4
                     AND v.dimension = ?5
                     AND v.content_hash = c.content_hash
               )
             ORDER BY c.id
             LIMIT ?6"
        );
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map(
            params![
                &root_text,
                &info.id,
                &info.version,
                &info.prompt_version,
                dimension,
                i64::try_from(limit).unwrap_or(i64::MAX)
            ],
            row_to_chunk,
        )?;
        let mut chunks = Vec::new();
        for row in rows {
            chunks.push(row?);
        }
        Ok(chunks)
    }

    pub fn search_lexical(
        &self,
        project_root: &std::path::Path,
        fts_query: &str,
        limit: usize,
    ) -> Result<Vec<LexicalHit>, StoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let root_text = path_text(project_root);
        let limit = i64::try_from(limit)
            .map_err(|_| StoreError::Conversion("search limit exceeds i64".to_owned()))?;
        let conn = self.lock()?;
        let sql = format!(
            "SELECT {CHUNK_COLUMNS}, bm25(search_chunks_fts)
             FROM search_chunks_fts
             JOIN search_chunks c ON c.id = search_chunks_fts.rowid
             WHERE search_chunks_fts MATCH ?1 AND c.project_root = ?2
             ORDER BY bm25(search_chunks_fts) ASC
             LIMIT ?3"
        );
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map(params![fts_query, &root_text, limit], |row| {
            let chunk = row_to_chunk(row)?;
            let rank: f64 = row.get(15)?;
            Ok(LexicalHit {
                chunk,
                score: (-rank) as f32,
            })
        })?;
        let mut hits = Vec::new();
        for row in rows {
            hits.push(row?);
        }
        Ok(hits)
    }

    pub fn load_search_chunks(
        &self,
        project_root: &std::path::Path,
    ) -> Result<Vec<SearchChunk>, StoreError> {
        let root_text = path_text(project_root);
        let conn = self.lock()?;
        let sql = format!(
            "SELECT {CHUNK_COLUMNS} FROM search_chunks c
             WHERE c.project_root = ?1 ORDER BY c.id"
        );
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map(params![&root_text], row_to_chunk)?;
        let mut chunks = Vec::new();
        for row in rows {
            chunks.push(row?);
        }
        Ok(chunks)
    }

    pub fn clear_search_index(&self, project_root: &std::path::Path) -> Result<(), StoreError> {
        let root_text = path_text(project_root);
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM search_vectors WHERE project_root = ?1",
            params![&root_text],
        )?;
        tx.execute(
            "DELETE FROM search_chunks WHERE project_root = ?1",
            params![&root_text],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn search_setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        let conn = self.lock()?;
        Ok(conn
            .query_row(
                "SELECT value FROM search_settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_search_setting(&self, key: &str, value: Option<&str>) -> Result<(), StoreError> {
        let conn = self.lock()?;
        match value {
            Some(value) => {
                conn.execute(
                    "INSERT INTO search_settings (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![key, value],
                )?;
            }
            None => {
                conn.execute("DELETE FROM search_settings WHERE key = ?1", params![key])?;
            }
        }
        Ok(())
    }
}

fn row_to_chunk(row: &Row<'_>) -> rusqlite::Result<SearchChunk> {
    let start_line: i64 = row.get(8)?;
    let end_line: i64 = row.get(9)?;
    let start_line = u32::try_from(start_line)
        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(8, start_line))?;
    let end_line = u32::try_from(end_line)
        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(9, end_line))?;
    Ok(SearchChunk {
        id: row.get(0)?,
        path: row.get(1)?,
        language: row.get(2)?,
        kind: row.get(3)?,
        symbol_name: row.get(4)?,
        qualified_name: row.get(5)?,
        origin: row.get(6)?,
        confidence: row.get(7)?,
        start_line,
        end_line,
        title: row.get(10)?,
        body: row.get(11)?,
        document: row.get(12)?,
        content_hash: row.get(13)?,
        tokens: row.get(14)?,
    })
}
