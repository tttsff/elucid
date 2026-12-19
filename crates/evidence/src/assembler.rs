use crate::EvidenceError;
use crate::browser_event::{ResolvedBrowserEvent, ResolvedStack};
use engine_domain::{
    Action, ActionId, ActionKind, ActionStatus, SessionId, SpanId, Stage, Step, StepKind,
    StepStatus, TraceId,
};
use engine_store::Store;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
struct PendingActionEnd {
    root_span_id: SpanId,
    timestamp_ms: i64,
    status: ActionStatus,
}

pub struct ActionAssembler {
    store: Arc<Store>,
    session_id: SessionId,
    pending_ends: Mutex<HashMap<TraceId, PendingActionEnd>>,
}

impl ActionAssembler {
    pub fn new(store: Arc<Store>, session_id: SessionId) -> Self {
        Self {
            store,
            session_id,
            pending_ends: Mutex::new(HashMap::new()),
        }
    }

    pub fn handle_browser_event(&self, event: ResolvedBrowserEvent) -> Result<(), EvidenceError> {
        match event {
            ResolvedBrowserEvent::ActionStarted {
                trace_id,
                root_span_id,
                label,
                trigger,
                timestamp_ms,
                stack,
            } => self.start_action(trace_id, root_span_id, label, trigger, timestamp_ms, stack),
            ResolvedBrowserEvent::Step {
                trace_id,
                span_id,
                parent_span_id,
                kind,
                name,
                started_at_ms,
                duration_ms,
                status,
                error,
                attributes,
                stack,
            } => self.insert_browser_step(
                trace_id,
                span_id,
                parent_span_id,
                kind,
                name,
                started_at_ms,
                duration_ms,
                status,
                error,
                attributes,
                stack,
            ),
            ResolvedBrowserEvent::ActionEnded {
                trace_id,
                root_span_id,
                timestamp_ms,
                status,
            } => self.end_action(trace_id, root_span_id, timestamp_ms, status),
        }
    }

    pub fn handle_otlp_steps(&self, mut steps: Vec<Step>) -> Result<(), EvidenceError> {
        for step in &mut steps {
            if let Some(action_id) = self.store.find_action_by_trace(&step.trace_id)? {
                step.action_id = Some(action_id);
            }
            self.store.insert_step(step)?;
        }
        Ok(())
    }

    fn start_action(
        &self,
        trace_id: TraceId,
        root_span_id: SpanId,
        label: String,
        trigger: Option<String>,
        timestamp_ms: i64,
        stack: ResolvedStack,
    ) -> Result<(), EvidenceError> {
        if self.store.find_action_by_trace(&trace_id)?.is_some() {
            return Ok(());
        }

        let ResolvedStack {
            frames,
            best_source,
            source_resolution,
        } = stack;
        let action_id = ActionId::generate();
        let action = Action {
            id: action_id.clone(),
            session_id: self.session_id.clone(),
            kind: ActionKind::Ui,
            label: label.clone(),
            trigger,
            root_trace_ids: vec![trace_id.clone()],
            started_at_ms: timestamp_ms,
            ended_at_ms: None,
            duration_ms: None,
            status: ActionStatus::Running,
            source_refs: best_source.iter().cloned().collect(),
            root_provenance: None,
        };
        let ui_step = Step {
            id: root_span_id,
            trace_id: trace_id.clone(),
            action_id: Some(action_id.clone()),
            parent_id: None,
            kind: StepKind::UiEvent,
            stage: Stage::Ui,
            name: label,
            service: None,
            status: StepStatus::Unset,
            error: None,
            started_at_ms: timestamp_ms,
            duration_ms: 0,
            attributes: Value::Null,
            source: None,
            source_resolution,
            call_site: best_source,
            frames,
            links: Vec::new(),
            language: None,
            process_id: None,
            adapter: None,
            raw_evidence: None,
            values: Vec::new(),
        };

        self.store.insert_action(&action)?;
        self.store.insert_step(&ui_step)?;
        self.store.attach_steps_by_trace(&trace_id, &action_id)?;
        let pending = self
            .pending_ends
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&trace_id);
        if let Some(pending) = pending {
            self.end_action(
                trace_id,
                pending.root_span_id,
                pending.timestamp_ms,
                pending.status,
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_browser_step(
        &self,
        trace_id: TraceId,
        span_id: SpanId,
        parent_span_id: Option<SpanId>,
        kind: StepKind,
        name: String,
        started_at_ms: i64,
        duration_ms: u64,
        status: StepStatus,
        error: Option<String>,
        attributes: Value,
        stack: ResolvedStack,
    ) -> Result<(), EvidenceError> {
        let ResolvedStack {
            frames,
            best_source,
            source_resolution,
        } = stack;
        let action_id = self.store.find_action_by_trace(&trace_id)?;
        let step = Step {
            id: span_id,
            trace_id,
            action_id,
            parent_id: parent_span_id,
            kind,
            stage: stage_for(kind),
            name,
            service: None,
            status,
            error,
            started_at_ms,
            duration_ms,
            attributes,
            source: None,
            source_resolution,
            call_site: best_source,
            frames,
            links: Vec::new(),
            language: None,
            process_id: None,
            adapter: None,
            raw_evidence: None,
            values: Vec::new(),
        };
        self.store.insert_step(&step)?;
        Ok(())
    }

    fn end_action(
        &self,
        trace_id: TraceId,
        root_span_id: SpanId,
        timestamp_ms: i64,
        status: ActionStatus,
    ) -> Result<(), EvidenceError> {
        let Some(action_id) = self.store.find_action_by_trace(&trace_id)? else {
            self.pending_ends
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(
                    trace_id,
                    PendingActionEnd {
                        root_span_id,
                        timestamp_ms,
                        status,
                    },
                );
            return Ok(());
        };
        let Some(action) = self.store.get_action(&action_id)? else {
            return Ok(());
        };
        if action.ended_at_ms.is_some() {
            return Ok(());
        }

        self.store.end_action(&action_id, timestamp_ms, status)?;
        self.store.update_step_end(
            &trace_id,
            &root_span_id,
            timestamp_ms,
            step_status_for(status),
        )?;
        Ok(())
    }
}

fn stage_for(kind: StepKind) -> Stage {
    match kind {
        StepKind::UiEvent | StepKind::Navigation | StepKind::Console | StepKind::Error => Stage::Ui,
        StepKind::HttpClient | StepKind::WebSocket => Stage::Network,
        StepKind::HttpServer => Stage::Backend,
        StepKind::DbQuery | StepKind::Cache => Stage::Data,
        StepKind::QueuePublish | StepKind::QueueConsume | StepKind::CloudCall => Stage::External,
        StepKind::Process => Stage::Process,
        StepKind::Method | StepKind::Log | StepKind::Other => Stage::Unknown,
    }
}

fn step_status_for(status: ActionStatus) -> StepStatus {
    match status {
        ActionStatus::Completed => StepStatus::Ok,
        ActionStatus::Failed => StepStatus::Error,
        ActionStatus::Running => StepStatus::Unset,
    }
}
