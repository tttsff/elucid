use super::{Store, StoreError, now_ms, path_text};
use rusqlite::{OptionalExtension, params};
use std::path::Path;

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
}
