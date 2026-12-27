use engine_workspace::write_guard::{
    ApplyKind, ApplyPhase, DirtyProbeResponse, DirtyReport, PathSet, ProjectGeneration,
    WorkspaceWriteGuard, WriteGuardCheck, WriteRefusal, WriteReservation,
};
use std::collections::BTreeMap;

fn paths(values: &[&str]) -> PathSet {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn reservation(id: &str, generation: ProjectGeneration, values: &[&str]) -> WriteReservation {
    WriteReservation {
        id: id.to_owned(),
        generation,
        paths: paths(values),
        base_hashes: values
            .iter()
            .map(|value| ((*value).to_owned(), format!("hash-{value}")))
            .collect::<BTreeMap<_, _>>(),
        base_read_only: PathSet::new(),
    }
}

fn clean_probe(guard: &mut WorkspaceWriteGuard, values: &[&str]) {
    let probe = guard.begin_probe(paths(values));
    guard
        .answer_probe(DirtyProbeResponse {
            request_id: probe.request_id,
            generation: probe.generation,
            dirty_paths: PathSet::new(),
        })
        .unwrap();
}

#[test]
fn probes_are_required_and_stale_or_dirty_answers_fail_closed() {
    let mut guard = WorkspaceWriteGuard::new(1);
    let reservation = reservation("write-1", 1, &["a.ts"]);
    assert_eq!(
        guard.reserve(reservation.clone()),
        Err(WriteRefusal::MissingProbe)
    );

    let probe = guard.begin_probe(paths(&["a.ts"]));
    assert_eq!(
        guard.answer_probe(DirtyProbeResponse {
            request_id: probe.request_id.clone(),
            generation: 2,
            dirty_paths: PathSet::new(),
        }),
        Err(WriteRefusal::Project)
    );
    guard
        .answer_probe(DirtyProbeResponse {
            request_id: probe.request_id,
            generation: 1,
            dirty_paths: paths(&["a.ts"]),
        })
        .unwrap();
    assert_eq!(guard.reserve(reservation.clone()), Err(WriteRefusal::Dirty));

    clean_probe(&mut guard, &["a.ts"]);
    guard.reserve(reservation.clone()).unwrap();
    assert_eq!(
        guard.sync_dirty(DirtyReport {
            generation: 2,
            dirty_paths: PathSet::new(),
        }),
        Err(WriteRefusal::Project)
    );
    guard
        .sync_dirty(DirtyReport {
            generation: 1,
            dirty_paths: PathSet::new(),
        })
        .unwrap();
    assert_eq!(
        guard.revalidate("write-1", &reservation.base_hashes),
        WriteGuardCheck::Refused(WriteRefusal::MissingProbe)
    );

    let expired = guard.begin_probe(paths(&["a.ts"]));
    assert_eq!(
        guard.expire_probe(&expired.request_id),
        Err(WriteRefusal::Timeout)
    );
}

#[test]
fn reservations_detect_overlap_base_drift_and_allow_clean_read_only() {
    let mut guard = WorkspaceWriteGuard::new(1);
    clean_probe(&mut guard, &["a.ts", "b.ts"]);
    let first = reservation("write-1", 1, &["a.ts", "b.ts"]);
    guard.reserve(first.clone()).unwrap();
    assert_eq!(
        guard.reserve(reservation("write-2", 1, &["b.ts"])),
        Err(WriteRefusal::Reserved)
    );

    let mut changed = first.base_hashes.clone();
    changed.insert("a.ts".to_owned(), "changed".to_owned());
    assert_eq!(
        guard.revalidate("write-1", &changed),
        WriteGuardCheck::Refused(WriteRefusal::BaseDrift)
    );
    assert_eq!(
        guard.revalidate("write-1", &first.base_hashes),
        WriteGuardCheck::Allowed
    );

    let mut read_only = reservation("write-read-only", 1, &["c.ts"]);
    read_only.base_read_only = paths(&["c.ts"]);
    clean_probe(&mut guard, &["c.ts"]);
    guard.reserve(read_only.clone()).unwrap();
    assert_eq!(
        guard.revalidate("write-read-only", &read_only.base_hashes),
        WriteGuardCheck::Allowed
    );
    assert!(guard.release("write-1"));
}

#[test]
fn apply_gates_share_hold_and_loss_semantics_for_hunk_and_replace() {
    let mut guard = WorkspaceWriteGuard::new(1);
    let hunk_paths = paths(&["a.ts"]);
    let replace_paths = paths(&["b.ts"]);
    guard.acquire_hold(1, &hunk_paths).unwrap();
    guard.acquire_hold(1, &replace_paths).unwrap();
    assert_eq!(guard.close_path("a.ts"), Err(WriteRefusal::HoldActive));
    assert_eq!(guard.open_path("a.ts"), Err(WriteRefusal::HoldActive));

    guard
        .begin_apply("hunk-1".to_owned(), ApplyKind::Hunk, hunk_paths.clone())
        .unwrap();
    guard
        .begin_apply(
            "replace-1".to_owned(),
            ApplyKind::Replace,
            replace_paths.clone(),
        )
        .unwrap();
    assert_eq!(guard.apply_phase("hunk-1"), Some(ApplyPhase::Preparing));
    assert_eq!(guard.confirm_apply("hunk-1", 2), Err(WriteRefusal::Project));
    guard.confirm_apply("hunk-1", 1).unwrap();
    guard.begin_apply_write("hunk-1").unwrap();
    assert_eq!(guard.apply_phase("hunk-1"), Some(ApplyPhase::Writing));

    guard.hold_lost("a.ts");
    assert_eq!(guard.apply_phase("hunk-1"), Some(ApplyPhase::Aborted));
    guard
        .abort_apply("replace-1", WriteRefusal::HoldLost)
        .unwrap();
    assert!(!guard.release_hold("b.ts"));
    guard.close_path("b.ts").unwrap();
    guard.open_path("b.ts").unwrap();
}

#[test]
fn project_switch_clears_old_reservations_and_probes() {
    let mut guard = WorkspaceWriteGuard::new(1);
    clean_probe(&mut guard, &["a.ts"]);
    let reservation = reservation("write-1", 1, &["a.ts"]);
    guard.reserve(reservation.clone()).unwrap();
    guard.switch_project(2);
    assert_eq!(
        guard.revalidate("write-1", &reservation.base_hashes),
        WriteGuardCheck::Refused(WriteRefusal::NotFound)
    );
    assert_eq!(guard.reserve(reservation), Err(WriteRefusal::Project));
}
