use super::{Store, StoreError};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use std::path::{Component, Path};

const SKILL_ROOT_COLUMNS: &str =
    "r.id, r.scope, r.project_root, r.kind, r.path, r.read_only, r.added_at_ms, r.updated_at_ms";
const SKILL_PREFERENCE_COLUMNS: &str = "p.key, p.scope, p.project_root, p.root_id, \
    p.relative_path, p.name, p.enabled, p.manifest_digest, p.manifest, p.pinned_at_ms, \
    p.reviewed_at_ms, p.created_at_ms, p.updated_at_ms";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillRootScope {
    Project,
    User,
}

impl SkillRootScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::User => "user",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "project" => Some(Self::Project),
            "user" => Some(Self::User),
            _ => None,
        }
    }
}

/// Candidate scope, matching the persisted scope strings. Optional roots carry
/// a `root_id`; default roots and bundled content do not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillScope {
    ProjectNative,
    ProjectCrossClient,
    ProjectOptional,
    UserNative,
    UserCrossClient,
    UserOptional,
    Bundled,
}

impl SkillScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProjectNative => "project_native",
            Self::ProjectCrossClient => "project_cross_client",
            Self::ProjectOptional => "project_optional",
            Self::UserNative => "user_native",
            Self::UserCrossClient => "user_cross_client",
            Self::UserOptional => "user_optional",
            Self::Bundled => "bundled",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "project_native" => Some(Self::ProjectNative),
            "project_cross_client" => Some(Self::ProjectCrossClient),
            "project_optional" => Some(Self::ProjectOptional),
            "user_native" => Some(Self::UserNative),
            "user_cross_client" => Some(Self::UserCrossClient),
            "user_optional" => Some(Self::UserOptional),
            "bundled" => Some(Self::Bundled),
            _ => None,
        }
    }

    pub const fn root_scope(self) -> Option<SkillRootScope> {
        match self {
            Self::ProjectNative | Self::ProjectCrossClient | Self::ProjectOptional => {
                Some(SkillRootScope::Project)
            }
            Self::UserNative | Self::UserCrossClient | Self::UserOptional => {
                Some(SkillRootScope::User)
            }
            Self::Bundled => None,
        }
    }

    pub const fn is_optional(self) -> bool {
        matches!(self, Self::ProjectOptional | Self::UserOptional)
    }

    pub const fn is_bundled(self) -> bool {
        matches!(self, Self::Bundled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRootRecord {
    pub id: String,
    pub scope: SkillRootScope,
    pub project_root: Option<String>,
    pub kind: String,
    pub path: String,
    pub read_only: bool,
    pub added_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillPreferenceRecord {
    pub key: String,
    pub scope: SkillScope,
    pub project_root: Option<String>,
    pub root_id: Option<String>,
    pub relative_path: String,
    pub name: String,
    pub enabled: bool,
    pub manifest_digest: Option<String>,
    pub manifest: String,
    pub pinned_at_ms: Option<i64>,
    pub reviewed_at_ms: Option<i64>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRootRemoval {
    pub root_removed: bool,
    pub preferences_removed: u64,
}

fn validate_root_binding(
    scope: SkillRootScope,
    project_root: Option<&str>,
) -> Result<(), StoreError> {
    match scope {
        SkillRootScope::Project => match project_root {
            Some(root) if !root.trim().is_empty() && !root.contains('\0') => Ok(()),
            _ => Err(StoreError::InvalidAgentData(
                "a project skill root requires a canonical project root".to_owned(),
            )),
        },
        SkillRootScope::User => {
            if project_root.is_some() {
                return Err(StoreError::InvalidAgentData(
                    "a user skill root must not carry a project root".to_owned(),
                ));
            }
            Ok(())
        }
    }
}

fn validate_relative_path(field: &str, value: &str) -> Result<(), StoreError> {
    if value.is_empty() || value.contains('\0') {
        return Err(StoreError::InvalidAgentData(format!(
            "{field} must not be empty"
        )));
    }
    let path = Path::new(value);
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(StoreError::InvalidAgentData(format!(
            "{field} must be a confined relative path"
        )));
    }
    Ok(())
}

fn validate_absolute_path(field: &str, value: &str) -> Result<(), StoreError> {
    if value.is_empty() || value.contains('\0') || !Path::new(value).is_absolute() {
        return Err(StoreError::InvalidAgentData(format!(
            "{field} must be an absolute path"
        )));
    }
    Ok(())
}

fn validate_digest(field: &str, value: &str) -> Result<(), StoreError> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(StoreError::InvalidAgentData(format!(
            "{field} must be a 64-character hexadecimal SHA-256 digest"
        )));
    }
    Ok(())
}

fn validate_json(field: &str, value: &str) -> Result<(), StoreError> {
    serde_json::from_str::<serde_json::Value>(value)
        .map(|_| ())
        .map_err(|_| StoreError::InvalidAgentData(format!("{field} must be valid JSON")))
}

fn validate_root(root: &SkillRootRecord) -> Result<(), StoreError> {
    if root.id.trim().is_empty() {
        return Err(StoreError::InvalidAgentData(
            "skill root id must not be empty".to_owned(),
        ));
    }
    if root.kind.trim().is_empty() {
        return Err(StoreError::InvalidAgentData(
            "skill root kind must not be empty".to_owned(),
        ));
    }
    validate_root_binding(root.scope, root.project_root.as_deref())?;
    match root.scope {
        SkillRootScope::Project => validate_relative_path("skill root path", &root.path),
        SkillRootScope::User => validate_absolute_path("skill root path", &root.path),
    }
}

fn validate_preference(preference: &SkillPreferenceRecord) -> Result<(), StoreError> {
    if preference.key.trim().is_empty() {
        return Err(StoreError::InvalidAgentData(
            "skill preference key must not be empty".to_owned(),
        ));
    }
    if preference.name.trim().is_empty() {
        return Err(StoreError::InvalidAgentData(
            "skill preference name must not be empty".to_owned(),
        ));
    }
    validate_relative_path("skill preference relative path", &preference.relative_path)?;
    validate_json("skill preference manifest", &preference.manifest)?;
    if let Some(digest) = preference.manifest_digest.as_deref() {
        validate_digest("skill preference manifest digest", digest)?;
    }
    match preference.scope.root_scope() {
        Some(SkillRootScope::Project) => match preference.project_root.as_deref() {
            Some(root) if !root.trim().is_empty() && !root.contains('\0') => {}
            _ => {
                return Err(StoreError::InvalidAgentData(
                    "a project skill preference requires a canonical project root".to_owned(),
                ));
            }
        },
        Some(SkillRootScope::User) | None => {
            if preference.project_root.is_some() {
                return Err(StoreError::InvalidAgentData(
                    "a user or bundled skill preference must not carry a project root".to_owned(),
                ));
            }
        }
    }
    if preference.scope.is_optional() {
        if preference.root_id.is_none() {
            return Err(StoreError::InvalidAgentData(
                "an optional-root skill preference requires a root id".to_owned(),
            ));
        }
    } else if preference.root_id.is_some() {
        return Err(StoreError::InvalidAgentData(
            "a default or bundled skill preference must not carry a root id".to_owned(),
        ));
    }
    if preference.enabled
        && !preference.scope.is_bundled()
        && (preference.manifest_digest.is_none() || preference.pinned_at_ms.is_none())
    {
        return Err(StoreError::InvalidAgentData(
            "an enabled non-bundled skill requires a manifest pin".to_owned(),
        ));
    }
    Ok(())
}

fn root_from_row(row: &rusqlite::Row<'_>) -> Result<SkillRootRecord, StoreError> {
    let scope_text: String = row.get(1)?;
    let scope = SkillRootScope::parse(&scope_text)
        .ok_or_else(|| StoreError::Conversion(format!("unknown skill root scope: {scope_text}")))?;
    Ok(SkillRootRecord {
        id: row.get(0)?,
        scope,
        project_root: row.get(2)?,
        kind: row.get(3)?,
        path: row.get(4)?,
        read_only: row.get(5)?,
        added_at_ms: row.get(6)?,
        updated_at_ms: row.get(7)?,
    })
}

fn preference_from_row(row: &rusqlite::Row<'_>) -> Result<SkillPreferenceRecord, StoreError> {
    let scope_text: String = row.get(1)?;
    let scope = SkillScope::parse(&scope_text).ok_or_else(|| {
        StoreError::Conversion(format!("unknown skill preference scope: {scope_text}"))
    })?;
    Ok(SkillPreferenceRecord {
        key: row.get(0)?,
        scope,
        project_root: row.get(2)?,
        root_id: row.get(3)?,
        relative_path: row.get(4)?,
        name: row.get(5)?,
        enabled: row.get(6)?,
        manifest_digest: row.get(7)?,
        manifest: row.get(8)?,
        pinned_at_ms: row.get(9)?,
        reviewed_at_ms: row.get(10)?,
        created_at_ms: row.get(11)?,
        updated_at_ms: row.get(12)?,
    })
}

fn upsert_skill_preference_on(
    conn: &rusqlite::Connection,
    preference: &SkillPreferenceRecord,
) -> Result<(), StoreError> {
    validate_preference(preference)?;
    if let Some(root_id) = preference.root_id.as_deref() {
        let root = conn
            .query_row(
                "SELECT scope, project_root FROM skill_roots WHERE id = ?1",
                params![root_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )
            .optional()?
            .ok_or_else(|| {
                StoreError::InvalidAgentData("a skill preference root must exist".to_owned())
            })?;
        let expected_scope = preference.scope.root_scope();
        if expected_scope.is_none()
            || Some(root.0.as_str()) != expected_scope.map(|scope| scope.as_str())
        {
            return Err(StoreError::InvalidAgentData(
                "a skill preference root must match its scope".to_owned(),
            ));
        }
        if root.1.as_deref() != preference.project_root.as_deref() {
            return Err(StoreError::InvalidAgentData(
                "a skill preference root must match its project binding".to_owned(),
            ));
        }
    }
    conn.execute(
        "INSERT INTO skill_preferences (
            key, scope, project_root, root_id, relative_path, name, enabled,
            manifest_digest, manifest, pinned_at_ms, reviewed_at_ms,
            created_at_ms, updated_at_ms
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(key) DO UPDATE SET
            scope = excluded.scope,
            project_root = excluded.project_root,
            root_id = excluded.root_id,
            relative_path = excluded.relative_path,
            name = excluded.name,
            enabled = excluded.enabled,
            manifest_digest = excluded.manifest_digest,
            manifest = excluded.manifest,
            pinned_at_ms = excluded.pinned_at_ms,
            reviewed_at_ms = excluded.reviewed_at_ms,
            updated_at_ms = excluded.updated_at_ms",
        params![
            &preference.key,
            preference.scope.as_str(),
            preference.project_root.as_deref(),
            preference.root_id.as_deref(),
            &preference.relative_path,
            &preference.name,
            preference.enabled,
            preference.manifest_digest.as_deref(),
            &preference.manifest,
            preference.pinned_at_ms,
            preference.reviewed_at_ms,
            preference.created_at_ms,
            preference.updated_at_ms,
        ],
    )?;
    Ok(())
}

fn apply_key_updates_on(
    conn: &rusqlite::Connection,
    updates: &[(String, String)],
    now_ms: i64,
) -> Result<u64, StoreError> {
    let mut moving = Vec::new();
    let mut seen_old = std::collections::BTreeSet::new();
    for (index, (old, new)) in updates.iter().enumerate() {
        if old.trim().is_empty()
            || new.trim().is_empty()
            || old.contains('\0')
            || new.contains('\0')
        {
            return Err(StoreError::InvalidAgentData(
                "skill preference keys must not be empty".to_owned(),
            ));
        }
        if old == new {
            continue;
        }
        if !seen_old.insert(old.clone()) {
            return Err(StoreError::InvalidAgentData(
                "a preference key may only be reassigned once per transaction".to_owned(),
            ));
        }
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM skill_preferences WHERE key = ?1",
                params![old],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(StoreError::InvalidAgentData(
                "a skill preference key being reassigned does not exist".to_owned(),
            ));
        }
        let temp = format!("__elucid_key_move_{now_ms}_{index}_{old}");
        let temp_exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM skill_preferences WHERE key = ?1",
                params![&temp],
                |row| row.get(0),
            )
            .optional()?;
        if temp_exists.is_some() {
            return Err(StoreError::InvalidAgentData(
                "a temporary preference key conflicts with an existing row".to_owned(),
            ));
        }
        conn.execute(
            "UPDATE skill_preferences SET key = ?1, updated_at_ms = ?2 WHERE key = ?3",
            params![&temp, now_ms, old],
        )?;
        moving.push((temp, new.clone()));
    }
    let mut changed = 0u64;
    for (temp, new) in moving {
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM skill_preferences WHERE key = ?1",
                params![&new],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_some() {
            return Err(StoreError::InvalidAgentData(
                "a skill preference key reassignment would collide".to_owned(),
            ));
        }
        conn.execute(
            "UPDATE skill_preferences SET key = ?1 WHERE key = ?2",
            params![&new, &temp],
        )?;
        changed = changed.saturating_add(1);
    }
    Ok(changed)
}

impl Store {
    pub fn add_skill_root(&self, root: &SkillRootRecord) -> Result<(), StoreError> {
        validate_root(root)?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO skill_roots (
                id, scope, project_root, kind, path, read_only, added_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                &root.id,
                root.scope.as_str(),
                root.project_root.as_deref(),
                &root.kind,
                &root.path,
                root.read_only,
                root.added_at_ms,
                root.updated_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn skill_roots(&self) -> Result<Vec<SkillRootRecord>, StoreError> {
        let sql = format!(
            "SELECT {SKILL_ROOT_COLUMNS}
             FROM skill_roots r
             ORDER BY r.scope ASC, r.project_root ASC, r.path ASC, r.id ASC"
        );
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query([])?;
        let mut roots = Vec::new();
        while let Some(row) = rows.next()? {
            roots.push(root_from_row(row)?);
        }
        Ok(roots)
    }

    /// User-global roots plus project roots bound to `project_root`.
    pub fn skill_roots_for_project(
        &self,
        project_root: &str,
    ) -> Result<Vec<SkillRootRecord>, StoreError> {
        if project_root.trim().is_empty() || project_root.contains('\0') {
            return Err(StoreError::InvalidAgentData(
                "a project skill root query requires a canonical project root".to_owned(),
            ));
        }
        let sql = format!(
            "SELECT {SKILL_ROOT_COLUMNS}
             FROM skill_roots r
             WHERE (r.scope = 'project' AND r.project_root = ?1)
                OR (r.scope = 'user' AND r.project_root IS NULL)
             ORDER BY CASE r.scope WHEN 'project' THEN 0 ELSE 1 END,
                      r.path ASC, r.id ASC"
        );
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![project_root])?;
        let mut roots = Vec::new();
        while let Some(row) = rows.next()? {
            roots.push(root_from_row(row)?);
        }
        Ok(roots)
    }

    pub fn skill_root(&self, id: &str) -> Result<Option<SkillRootRecord>, StoreError> {
        let sql = format!("SELECT {SKILL_ROOT_COLUMNS} FROM skill_roots r WHERE r.id = ?1");
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![id])?;
        match rows.next()? {
            Some(row) => Ok(Some(root_from_row(row)?)),
            None => Ok(None),
        }
    }

    /// Scoped removal: the caller must name the root's scope binding. A
    /// mismatched binding removes nothing. Preferences for the root are revoked
    /// in the same transaction; re-adding the root starts with no preferences.
    pub fn remove_skill_root(
        &self,
        id: &str,
        scope: SkillRootScope,
        project_root: Option<&str>,
    ) -> Result<SkillRootRemoval, StoreError> {
        if id.trim().is_empty() {
            return Err(StoreError::InvalidAgentData(
                "skill root id must not be empty".to_owned(),
            ));
        }
        validate_root_binding(scope, project_root)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let existing = tx
            .query_row(
                "SELECT scope, project_root FROM skill_roots WHERE id = ?1",
                params![id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )
            .optional()?;
        let Some((existing_scope, existing_root)) = existing else {
            return Ok(SkillRootRemoval::default());
        };
        if existing_scope != scope.as_str() || existing_root.as_deref() != project_root {
            return Ok(SkillRootRemoval::default());
        }
        let preferences: i64 = tx.query_row(
            "SELECT COUNT(*) FROM skill_preferences WHERE root_id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        tx.execute(
            "DELETE FROM skill_preferences WHERE root_id = ?1",
            params![id],
        )?;
        let root_removed = tx.execute("DELETE FROM skill_roots WHERE id = ?1", params![id])? > 0;
        tx.commit()?;
        Ok(SkillRootRemoval {
            root_removed,
            preferences_removed: u64::try_from(preferences.max(0))
                .map_err(|_| StoreError::Conversion("negative preference count".to_owned()))?,
        })
    }

    pub fn set_skill_preference(
        &self,
        preference: &SkillPreferenceRecord,
    ) -> Result<(), StoreError> {
        let conn = self.lock()?;
        upsert_skill_preference_on(&conn, preference)
    }

    /// Apply a batch of preference upserts and preference-key reassignments in
    /// one transaction. Any validation error, duplicate key or store failure
    /// rolls the whole batch back.
    pub fn apply_skill_preferences(
        &self,
        preferences: &[SkillPreferenceRecord],
        key_updates: &[(String, String)],
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let mut seen = std::collections::BTreeSet::new();
        for preference in preferences {
            validate_preference(preference)?;
            if !seen.insert(preference.key.clone()) {
                return Err(StoreError::InvalidAgentData(
                    "a skill preference batch must not contain duplicate keys".to_owned(),
                ));
            }
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        apply_key_updates_on(&tx, key_updates, now_ms)?;
        for preference in preferences {
            upsert_skill_preference_on(&tx, preference)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Atomically reassign preference primary keys (and therefore their pins)
    /// when global collision extension allocates a longer key.
    pub fn reassign_skill_preference_keys(
        &self,
        updates: &[(String, String)],
        now_ms: i64,
    ) -> Result<u64, StoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changed = apply_key_updates_on(&tx, updates, now_ms)?;
        tx.commit()?;
        Ok(changed)
    }

    pub fn skill_preferences(&self) -> Result<Vec<SkillPreferenceRecord>, StoreError> {
        let sql = format!(
            "SELECT {SKILL_PREFERENCE_COLUMNS}
             FROM skill_preferences p
             ORDER BY p.scope ASC, p.project_root ASC, p.relative_path ASC, p.key ASC"
        );
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query([])?;
        let mut preferences = Vec::new();
        while let Some(row) = rows.next()? {
            preferences.push(preference_from_row(row)?);
        }
        Ok(preferences)
    }

    pub fn skill_preference(&self, key: &str) -> Result<Option<SkillPreferenceRecord>, StoreError> {
        let sql = format!(
            "SELECT {SKILL_PREFERENCE_COLUMNS}
             FROM skill_preferences p WHERE p.key = ?1"
        );
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![key])?;
        match rows.next()? {
            Some(row) => Ok(Some(preference_from_row(row)?)),
            None => Ok(None),
        }
    }

    pub fn skill_preferences_for_root(
        &self,
        root_id: &str,
    ) -> Result<Vec<SkillPreferenceRecord>, StoreError> {
        let sql = format!(
            "SELECT {SKILL_PREFERENCE_COLUMNS}
             FROM skill_preferences p
             WHERE p.root_id = ?1
             ORDER BY p.relative_path ASC, p.key ASC"
        );
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![root_id])?;
        let mut preferences = Vec::new();
        while let Some(row) = rows.next()? {
            preferences.push(preference_from_row(row)?);
        }
        Ok(preferences)
    }

    /// Preferences applicable to a project: bound project preferences plus
    /// user-global and bundled preferences.
    pub fn skill_preferences_for_project(
        &self,
        project_root: &str,
    ) -> Result<Vec<SkillPreferenceRecord>, StoreError> {
        if project_root.trim().is_empty() || project_root.contains('\0') {
            return Err(StoreError::InvalidAgentData(
                "a project skill preference query requires a canonical project root".to_owned(),
            ));
        }
        let sql = format!(
            "SELECT {SKILL_PREFERENCE_COLUMNS}
             FROM skill_preferences p
             WHERE p.project_root IS NULL OR p.project_root = ?1
             ORDER BY p.scope ASC, p.relative_path ASC, p.key ASC"
        );
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![project_root])?;
        let mut preferences = Vec::new();
        while let Some(row) = rows.next()? {
            preferences.push(preference_from_row(row)?);
        }
        Ok(preferences)
    }

    pub fn delete_skill_preference(&self, key: &str) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        let deleted = conn.execute("DELETE FROM skill_preferences WHERE key = ?1", params![key])?;
        Ok(deleted > 0)
    }
}
