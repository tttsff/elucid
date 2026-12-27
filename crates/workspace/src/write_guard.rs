use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

pub type ProjectGeneration = u64;
pub type PathSet = BTreeSet<String>;
pub type HashMap = BTreeMap<String, String>;

static REQUEST_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirtyReport {
    pub generation: ProjectGeneration,
    pub dirty_paths: PathSet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DirtyProbe {
    pub request_id: String,
    pub generation: ProjectGeneration,
    pub paths: PathSet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DirtyProbeResponse {
    pub request_id: String,
    pub generation: ProjectGeneration,
    pub dirty_paths: PathSet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyCommitRequest {
    pub apply_id: String,
    pub kind: ApplyKind,
    pub paths: PathSet,
    pub probe: DirtyProbe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteReservation {
    pub id: String,
    pub generation: ProjectGeneration,
    pub paths: PathSet,
    pub base_hashes: HashMap,
    pub base_read_only: PathSet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteRefusal {
    Dirty,
    MissingProbe,
    StaleProbe,
    BaseDrift,
    Reserved,
    NotFound,
    Project,
    AwaitingConfirmation,
    HoldActive,
    HoldLost,
    Timeout,
    Closed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteGuardCheck {
    Allowed,
    Refused(WriteRefusal),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyKind {
    Hunk,
    Replace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyPhase {
    Preparing,
    AwaitingConfirm,
    Confirmed,
    Writing,
    Aborted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyGate {
    id: String,
    kind: ApplyKind,
    generation: ProjectGeneration,
    paths: PathSet,
    phase: ApplyPhase,
    refusal: Option<WriteRefusal>,
}

impl ApplyGate {
    pub fn new(id: String, kind: ApplyKind, generation: ProjectGeneration, paths: PathSet) -> Self {
        Self {
            id,
            kind,
            generation,
            paths,
            phase: ApplyPhase::Preparing,
            refusal: None,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn kind(&self) -> ApplyKind {
        self.kind
    }
    pub fn generation(&self) -> ProjectGeneration {
        self.generation
    }
    pub fn paths(&self) -> &PathSet {
        &self.paths
    }
    pub fn phase(&self) -> ApplyPhase {
        self.phase
    }
    pub fn refusal(&self) -> Option<&WriteRefusal> {
        self.refusal.as_ref()
    }

    pub fn request_confirmation(&mut self) -> Result<(), WriteRefusal> {
        if self.phase != ApplyPhase::Preparing {
            return Err(WriteRefusal::AwaitingConfirmation);
        }
        self.phase = ApplyPhase::AwaitingConfirm;
        Ok(())
    }

    pub fn confirm(&mut self, generation: ProjectGeneration) -> Result<(), WriteRefusal> {
        if generation != self.generation {
            return Err(WriteRefusal::Project);
        }
        if self.phase != ApplyPhase::AwaitingConfirm {
            return Err(WriteRefusal::AwaitingConfirmation);
        }
        self.phase = ApplyPhase::Confirmed;
        Ok(())
    }

    pub fn begin_write(&mut self) -> Result<(), WriteRefusal> {
        if self.phase != ApplyPhase::Confirmed {
            return Err(WriteRefusal::AwaitingConfirmation);
        }
        self.phase = ApplyPhase::Writing;
        Ok(())
    }

    pub fn abort(&mut self, reason: WriteRefusal) {
        self.phase = ApplyPhase::Aborted;
        self.refusal = Some(reason);
    }
}

#[derive(Debug, Clone)]
struct SuccessfulProbe {
    generation: ProjectGeneration,
    paths: PathSet,
}

#[derive(Debug, Clone)]
struct Hold {
    generation: ProjectGeneration,
    valid: bool,
}

pub struct WorkspaceWriteGuard {
    generation: ProjectGeneration,
    dirty_paths: PathSet,
    pending_probes: BTreeMap<String, PathSet>,
    probe: Option<SuccessfulProbe>,
    reservations: BTreeMap<String, WriteReservation>,
    holds: BTreeMap<String, Hold>,
    closed_paths: PathSet,
    apply_gates: BTreeMap<String, ApplyGate>,
}

impl WorkspaceWriteGuard {
    pub fn new(generation: ProjectGeneration) -> Self {
        Self {
            generation,
            dirty_paths: PathSet::new(),
            pending_probes: BTreeMap::new(),
            probe: None,
            reservations: BTreeMap::new(),
            holds: BTreeMap::new(),
            closed_paths: PathSet::new(),
            apply_gates: BTreeMap::new(),
        }
    }

    pub fn generation(&self) -> ProjectGeneration {
        self.generation
    }

    pub fn switch_project(&mut self, generation: ProjectGeneration) {
        self.generation = generation;
        self.dirty_paths.clear();
        self.pending_probes.clear();
        self.probe = None;
        self.reservations.clear();
        self.holds.clear();
        self.closed_paths.clear();
        self.apply_gates.clear();
    }

    pub fn sync_dirty(&mut self, report: DirtyReport) -> Result<(), WriteRefusal> {
        if report.generation != self.generation {
            return Err(WriteRefusal::Project);
        }
        self.dirty_paths = report.dirty_paths;
        self.probe = None;
        Ok(())
    }

    pub fn begin_probe(&mut self, paths: PathSet) -> DirtyProbe {
        let request_id = format!(
            "dirty-probe-{}",
            REQUEST_SEQUENCE.fetch_add(1, Ordering::Relaxed) + 1
        );
        self.pending_probes
            .insert(request_id.clone(), paths.clone());
        DirtyProbe {
            request_id,
            generation: self.generation,
            paths,
        }
    }

    pub fn answer_probe(&mut self, response: DirtyProbeResponse) -> Result<(), WriteRefusal> {
        if response.generation != self.generation {
            return Err(WriteRefusal::Project);
        }
        let paths = self
            .pending_probes
            .remove(&response.request_id)
            .ok_or(WriteRefusal::StaleProbe)?;
        self.dirty_paths = response.dirty_paths;
        self.probe = Some(SuccessfulProbe {
            generation: response.generation,
            paths,
        });
        Ok(())
    }

    pub fn expire_probe(&mut self, request_id: &str) -> Result<(), WriteRefusal> {
        if self.pending_probes.remove(request_id).is_none() {
            return Err(WriteRefusal::NotFound);
        }
        Err(WriteRefusal::Timeout)
    }

    pub fn reserve(&mut self, reservation: WriteReservation) -> Result<(), WriteRefusal> {
        if reservation.generation != self.generation {
            return Err(WriteRefusal::Project);
        }
        self.require_probe(&reservation.paths)?;
        if self
            .dirty_paths
            .intersection(&reservation.paths)
            .next()
            .is_some()
        {
            return Err(WriteRefusal::Dirty);
        }
        if self
            .reservations
            .values()
            .any(|current| !current.paths.is_disjoint(&reservation.paths))
        {
            return Err(WriteRefusal::Reserved);
        }
        if reservation
            .paths
            .iter()
            .any(|path| self.holds.get(path).is_some_and(|hold| !hold.valid))
        {
            return Err(WriteRefusal::HoldLost);
        }
        self.reservations
            .insert(reservation.id.clone(), reservation);
        Ok(())
    }

    pub fn release(&mut self, reservation_id: &str) -> bool {
        self.reservations.remove(reservation_id).is_some()
    }

    pub fn revalidate(&self, reservation_id: &str, current_hashes: &HashMap) -> WriteGuardCheck {
        let Some(reservation) = self.reservations.get(reservation_id) else {
            return WriteGuardCheck::Refused(WriteRefusal::NotFound);
        };
        if reservation.generation != self.generation {
            return WriteGuardCheck::Refused(WriteRefusal::Project);
        }
        if let Err(refusal) = self.require_probe(&reservation.paths) {
            return WriteGuardCheck::Refused(refusal);
        }
        if self
            .dirty_paths
            .intersection(&reservation.paths)
            .next()
            .is_some()
        {
            return WriteGuardCheck::Refused(WriteRefusal::Dirty);
        }
        if reservation
            .paths
            .iter()
            .any(|path| current_hashes.get(path) != reservation.base_hashes.get(path))
        {
            return WriteGuardCheck::Refused(WriteRefusal::BaseDrift);
        }
        if reservation.paths.iter().any(|path| {
            self.holds
                .get(path)
                .is_some_and(|hold| !hold.valid || hold.generation != self.generation)
        }) {
            return WriteGuardCheck::Refused(WriteRefusal::HoldLost);
        }
        WriteGuardCheck::Allowed
    }

    pub fn acquire_hold(
        &mut self,
        generation: ProjectGeneration,
        paths: &PathSet,
    ) -> Result<(), WriteRefusal> {
        if generation != self.generation {
            return Err(WriteRefusal::Project);
        }
        if paths.iter().any(|path| self.holds.contains_key(path)) {
            return Err(WriteRefusal::HoldActive);
        }
        if paths.iter().any(|path| self.closed_paths.contains(path)) {
            return Err(WriteRefusal::Closed);
        }
        for path in paths {
            self.holds.insert(
                path.clone(),
                Hold {
                    generation,
                    valid: true,
                },
            );
        }
        Ok(())
    }

    pub fn release_hold(&mut self, path: &str) -> bool {
        self.holds.remove(path).is_some()
    }

    pub fn close_path(&mut self, path: &str) -> Result<(), WriteRefusal> {
        if self.holds.contains_key(path) {
            return Err(WriteRefusal::HoldActive);
        }
        self.closed_paths.insert(path.to_owned());
        Ok(())
    }

    pub fn open_path(&mut self, path: &str) -> Result<(), WriteRefusal> {
        if self.holds.contains_key(path) {
            return Err(WriteRefusal::HoldActive);
        }
        self.closed_paths.remove(path);
        Ok(())
    }

    pub fn hold_lost(&mut self, path: &str) {
        if let Some(hold) = self.holds.get_mut(path) {
            hold.valid = false;
        }
        for gate in self.apply_gates.values_mut() {
            if gate.paths.contains(path) && gate.phase != ApplyPhase::Aborted {
                gate.abort(WriteRefusal::HoldLost);
            }
        }
    }

    pub fn begin_apply(
        &mut self,
        id: String,
        kind: ApplyKind,
        paths: PathSet,
    ) -> Result<(), WriteRefusal> {
        if paths.is_empty() {
            return Err(WriteRefusal::NotFound);
        }
        if paths
            .iter()
            .any(|path| self.holds.get(path).is_none_or(|hold| !hold.valid))
        {
            return Err(WriteRefusal::HoldLost);
        }
        if self.apply_gates.contains_key(&id) {
            return Err(WriteRefusal::Reserved);
        }
        self.apply_gates
            .insert(id.clone(), ApplyGate::new(id, kind, self.generation, paths));
        Ok(())
    }

    pub fn confirm_apply(
        &mut self,
        id: &str,
        generation: ProjectGeneration,
    ) -> Result<(), WriteRefusal> {
        if generation != self.generation {
            return Err(WriteRefusal::Project);
        }
        let gate = self.apply_gates.get_mut(id).ok_or(WriteRefusal::NotFound)?;
        gate.request_confirmation()?;
        gate.confirm(generation)
    }

    pub fn begin_apply_write(&mut self, id: &str) -> Result<(), WriteRefusal> {
        self.apply_gates
            .get_mut(id)
            .ok_or(WriteRefusal::NotFound)?
            .begin_write()
    }

    pub fn abort_apply(&mut self, id: &str, reason: WriteRefusal) -> Result<(), WriteRefusal> {
        let gate = self.apply_gates.get_mut(id).ok_or(WriteRefusal::NotFound)?;
        let paths = gate.paths.clone();
        gate.abort(reason);
        for path in paths {
            self.holds.remove(&path);
        }
        Ok(())
    }

    pub fn apply_phase(&self, id: &str) -> Option<ApplyPhase> {
        self.apply_gates.get(id).map(ApplyGate::phase)
    }

    fn require_probe(&self, paths: &PathSet) -> Result<(), WriteRefusal> {
        let Some(probe) = &self.probe else {
            return Err(WriteRefusal::MissingProbe);
        };
        if probe.generation != self.generation {
            return Err(WriteRefusal::Project);
        }
        if !probe.paths.is_superset(paths) {
            return Err(WriteRefusal::StaleProbe);
        }
        Ok(())
    }
}
