use crate::EvidenceError;
use crate::ProjectFilesHandle;
use crate::browser_event::{BrowserValue, ResolvedBrowserEvent, ResolvedStack};
use crate::redact::{redact_action, redact_content, redact_step_evidence, redact_text};
use engine_adapter_api::{AdapterRegistry, MapContext};
use engine_domain::{
    Action, ActionId, ActionKind, ActionProvenance, ActionSource, ActionStatus, LinkProvenance,
    Payload, RawEvidence, RedactionState, SessionId, SpanId, Stage, Step, StepKind, StepLink,
    StepStatus, TraceId, ValueRef,
};
use engine_store::Store;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use url::Url;

/// A server span that started this far before/after the browser client window
/// may still be the same request. This is deliberately narrow; ambiguity is
/// preferred over a false link.
const INFERRED_WINDOW_MS: i64 = 2_000;
const VALUE_CAPTURE_MAX_BYTES: usize = 8 * 1024;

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
    values_mode: Arc<AtomicBool>,
    mapping: Option<(Arc<AdapterRegistry>, ProjectFilesHandle)>,
}

impl ActionAssembler {
    pub fn new(store: Arc<Store>, session_id: SessionId) -> Self {
        Self::with_values_mode(store, session_id, Arc::new(AtomicBool::new(false)))
    }

    pub fn with_values_mode(
        store: Arc<Store>,
        session_id: SessionId,
        values_mode: Arc<AtomicBool>,
    ) -> Self {
        Self {
            store,
            session_id,
            pending_ends: Mutex::new(HashMap::new()),
            values_mode,
            mapping: None,
        }
    }

    pub fn with_mapping(
        mut self,
        adapters: Arc<AdapterRegistry>,
        files: ProjectFilesHandle,
    ) -> Self {
        self.mapping = Some((adapters, files));
        self
    }

    fn map_step(&self, step: &mut Step) {
        let Some((adapters, files)) = &self.mapping else {
            return;
        };
        let Some(project) = files.current() else {
            return;
        };
        adapters.map(
            step,
            &MapContext {
                root: &project.root,
                files: &project,
            },
        );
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
                attributes,
            } => self.start_action(
                trace_id,
                root_span_id,
                label,
                trigger,
                timestamp_ms,
                stack,
                attributes,
            ),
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
            ResolvedBrowserEvent::Values {
                trace_id,
                span_id,
                values,
            } => self.capture_browser_values(trace_id, span_id, values),
        }
    }

    pub fn handle_otlp_steps(&self, mut steps: Vec<Step>) -> Result<(), EvidenceError> {
        for step in &mut steps {
            if let Some(action_id) = self.store.find_action_by_trace(&step.trace_id)? {
                step.action_id = Some(action_id);
            }
            redact_step_evidence(step);
            if self.values_mode.load(Ordering::Relaxed) {
                let values = otlp_values(step);
                self.capture_values(step, values)?;
            }
            self.store.insert_step(step)?;
        }

        let mut traces: Vec<TraceId> = steps.iter().map(|step| step.trace_id.clone()).collect();
        traces.sort_by(|left, right| left.0.cmp(&right.0));
        traces.dedup();
        for trace_id in traces {
            if self.store.find_action_by_trace(&trace_id)?.is_some() {
                continue;
            }
            let Some(root) = steps
                .iter()
                .filter(|step| step.trace_id == trace_id && step.parent_id.is_none())
                .min_by(|left, right| {
                    left.started_at_ms
                        .cmp(&right.started_at_ms)
                        .then_with(|| left.id.0.cmp(&right.id.0))
                })
            else {
                continue;
            };
            let mut action = self.action_for_root(root);
            redact_action(&mut action);
            self.store.insert_action(&action)?;
            self.store.attach_steps_by_trace(&trace_id, &action.id)?;
        }

        self.link_browser_clients()?;
        Ok(())
    }

    fn action_for_root(&self, root: &Step) -> Action {
        let inbound = root.kind == StepKind::HttpServer;
        let kind = if inbound {
            ActionKind::InboundRequest
        } else {
            ActionKind::Background
        };
        let label = if inbound {
            inbound_label(root)
        } else {
            root.name.clone()
        };
        let status = if root.status == StepStatus::Error {
            ActionStatus::Failed
        } else {
            ActionStatus::Completed
        };
        let duration_ms = Some(root.duration_ms);
        let ended_at_ms = Some(
            root.started_at_ms
                .saturating_add(i64::try_from(root.duration_ms).unwrap_or(i64::MAX)),
        );
        Action {
            id: ActionId::generate(),
            session_id: self.session_id.clone(),
            kind,
            label,
            trigger: None,
            root_trace_ids: vec![root.trace_id.clone()],
            started_at_ms: root.started_at_ms,
            ended_at_ms,
            duration_ms,
            status,
            source_refs: root.source.iter().cloned().collect(),
            root_provenance: Some(ActionProvenance {
                source: ActionSource::Otlp,
                adapter: root.adapter.clone(),
            }),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start_action(
        &self,
        trace_id: TraceId,
        root_span_id: SpanId,
        label: String,
        trigger: Option<String>,
        timestamp_ms: i64,
        stack: ResolvedStack,
        attributes: Value,
    ) -> Result<(), EvidenceError> {
        let ResolvedStack {
            frames,
            best_source,
            source_resolution,
        } = stack;
        let label = redact_text(&label).0;
        let trigger = trigger.map(|trigger| redact_text(&trigger).0);

        if let Some(action_id) = self.store.find_action_by_trace(&trace_id)? {
            let Some(action) = self.store.get_action(&action_id)? else {
                return Ok(());
            };
            if action.kind == ActionKind::Ui {
                // Duplicate browser start: idempotent.
                return Ok(());
            }
            let mut ui_step = self.ui_root_step(
                &trace_id,
                &root_span_id,
                &label,
                timestamp_ms,
                Some(action_id.clone()),
                frames,
                best_source.clone(),
                source_resolution,
                attributes.clone(),
            );
            self.map_step(&mut ui_step);
            redact_step_evidence(&mut ui_step);
            self.store.insert_step(&ui_step)?;
            self.store.merge_action_ui(
                &action_id,
                &label,
                trigger.as_deref(),
                timestamp_ms,
                &best_source.iter().cloned().collect::<Vec<_>>(),
                &ActionProvenance {
                    source: ActionSource::Browser,
                    adapter: None,
                },
            )?;
            self.apply_pending_end(&trace_id)?;
            return Ok(());
        }

        let action_id = ActionId::generate();
        let mut action = Action {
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
            root_provenance: Some(ActionProvenance {
                source: ActionSource::Browser,
                adapter: None,
            }),
        };
        redact_action(&mut action);
        let mut ui_step = self.ui_root_step(
            &trace_id,
            &root_span_id,
            &label,
            timestamp_ms,
            Some(action_id.clone()),
            frames,
            best_source,
            source_resolution,
            attributes,
        );
        self.map_step(&mut ui_step);
        redact_step_evidence(&mut ui_step);
        self.store.insert_action(&action)?;
        self.store.insert_step(&ui_step)?;
        self.store.attach_steps_by_trace(&trace_id, &action_id)?;
        self.apply_pending_end(&trace_id)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn ui_root_step(
        &self,
        trace_id: &TraceId,
        root_span_id: &SpanId,
        label: &str,
        timestamp_ms: i64,
        action_id: Option<ActionId>,
        frames: Vec<engine_domain::Frame>,
        best_source: Option<engine_domain::SourceRef>,
        source_resolution: engine_domain::SourceResolution,
        attributes: Value,
    ) -> Step {
        let raw_evidence = Some(RawEvidence::bounded(
            "browser",
            now_ms(),
            serde_json::json!({
                "type": "browser.action_started",
                "label": label,
                "timestampMs": timestamp_ms,
                "frames": frames,
                "attributes": attributes,
            }),
        ));
        Step {
            id: root_span_id.clone(),
            trace_id: trace_id.clone(),
            action_id,
            parent_id: None,
            kind: StepKind::UiEvent,
            stage: Stage::Ui,
            name: label.to_owned(),
            service: None,
            status: StepStatus::Unset,
            error: None,
            started_at_ms: timestamp_ms,
            duration_ms: 0,
            attributes,
            source: None,
            source_resolution,
            call_site: best_source,
            frames,
            links: Vec::new(),
            language: None,
            process_id: None,
            adapter: None,
            raw_evidence,
            values: Vec::new(),
        }
    }

    fn apply_pending_end(&self, trace_id: &TraceId) -> Result<(), EvidenceError> {
        let pending = self
            .pending_ends
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(trace_id);
        if let Some(pending) = pending {
            self.end_action(
                trace_id.clone(),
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
        let action_id = match self.store.find_action_by_trace(&trace_id)? {
            Some(action_id) => Some(action_id),
            None => {
                let parent_action = match parent_span_id.as_ref() {
                    Some(parent_id) => self.store.find_action_by_span(parent_id)?,
                    None => None,
                };
                match parent_action {
                    Some(action_id)
                        if self
                            .store
                            .get_action(&action_id)?
                            .is_some_and(|action| action.kind == ActionKind::Ui) =>
                    {
                        self.store.add_action_trace(&action_id, &trace_id)?;
                        Some(action_id)
                    }
                    _ => None,
                }
            }
        };
        let raw_evidence = Some(RawEvidence::bounded(
            "browser",
            now_ms(),
            serde_json::json!({
                "type": "browser.step",
                "kind": kind,
                "name": name,
                "startedAtMs": started_at_ms,
                "durationMs": duration_ms,
                "status": status,
                "error": error,
                "attributes": attributes,
                "frames": frames,
            }),
        ));
        let mut step = Step {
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
            raw_evidence,
            values: Vec::new(),
        };
        self.map_step(&mut step);
        redact_step_evidence(&mut step);
        self.store.insert_step(&step)?;
        if kind == StepKind::HttpClient {
            self.infer_link_for_client(&step)?;
        }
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

    fn capture_browser_values(
        &self,
        trace_id: TraceId,
        span_id: SpanId,
        values: Vec<BrowserValue>,
    ) -> Result<(), EvidenceError> {
        if !self.values_mode.load(Ordering::Relaxed) {
            return Ok(());
        }
        let Some(mut step) = self.store.find_step(&trace_id, &span_id)? else {
            return Ok(());
        };
        self.capture_values(&mut step, values)?;
        self.store.insert_step(&step)?;
        Ok(())
    }

    fn capture_values(
        &self,
        step: &mut Step,
        values: Vec<BrowserValue>,
    ) -> Result<(), EvidenceError> {
        for value in values {
            let binary = value.binary || !is_text_media(value.media_type.as_deref());
            let original_content_len = value.content.as_ref().map_or(0, String::len);
            let mut content = if binary {
                String::new()
            } else {
                value.content.unwrap_or_default()
            };
            let actual_size = u64::try_from(if binary {
                original_content_len
            } else {
                content.len()
            })
            .unwrap_or(u64::MAX);
            let original_size = value.size.unwrap_or(actual_size).max(actual_size);
            let mut truncated =
                value.truncated || value.size.is_some_and(|size| size > actual_size);
            if content.len() > VALUE_CAPTURE_MAX_BYTES {
                let mut end = VALUE_CAPTURE_MAX_BYTES;
                while end > 0 && !content.is_char_boundary(end) {
                    end -= 1;
                }
                content.truncate(end);
                truncated = true;
            }
            let (stored, redaction) = if binary {
                (String::new(), RedactionState::Clean)
            } else {
                redact_content(&content)
            };
            let label = value.label.map(|label| redact_text(&label).0);
            let bytes = stored.into_bytes();
            let hash = if binary {
                // Binary payloads are not stored; give each metadata ref a distinct
                // derived identifier so it is not confused with a missing payload.
                sha256_hex(
                    format!(
                        "binary:{}:{}:{}:{}:{}",
                        value.size.unwrap_or_default(),
                        value.media_type.as_deref().unwrap_or_default(),
                        label.as_deref().unwrap_or_default(),
                        truncated,
                        original_content_len
                    )
                    .as_bytes(),
                )
            } else {
                sha256_hex(&bytes)
            };
            if !binary {
                self.store.insert_payload(&Payload {
                    hash: hash.clone(),
                    media_type: value.media_type.clone(),
                    content: bytes,
                    truncated,
                    redaction,
                })?;
            }
            step.values.push(ValueRef {
                hash,
                media_type: value.media_type,
                size: original_size,
                truncated,
                redaction,
                label,
                binary,
            });
        }
        Ok(())
    }

    fn link_browser_clients(&self) -> Result<(), EvidenceError> {
        let clients = self
            .store
            .steps_for_session_kind(&self.session_id, StepKind::HttpClient)?;
        for client in clients {
            self.infer_link_for_client(&client)?;
        }
        Ok(())
    }

    fn infer_link_for_client(&self, client: &Step) -> Result<(), EvidenceError> {
        if client.kind != StepKind::HttpClient {
            return Ok(());
        }
        if self.store.trace_has_backend_step(&client.trace_id)? {
            return Ok(());
        }
        let Some((method, path)) = browser_request(client) else {
            return Ok(());
        };
        let servers = self
            .store
            .steps_for_session_kind(&self.session_id, StepKind::HttpServer)?;
        let client_end = client
            .started_at_ms
            .saturating_add(i64::try_from(client.duration_ms).unwrap_or(i64::MAX));
        let mut matches = Vec::new();
        for server in servers {
            if server.trace_id == client.trace_id {
                continue;
            }
            if server.started_at_ms < client.started_at_ms - INFERRED_WINDOW_MS
                || server.started_at_ms > client_end + INFERRED_WINDOW_MS
            {
                continue;
            }
            if server.service.is_none() {
                continue;
            }
            if let Some(action_id) = &server.action_id
                && self
                    .store
                    .get_action(action_id)?
                    .is_some_and(|action| action.kind == ActionKind::Ui)
            {
                continue;
            }
            let Some((server_method, server_path)) = server_request(&server) else {
                continue;
            };
            if server_method == method && server_path == path {
                matches.push(server);
            }
            if matches.len() > 1 {
                break;
            }
        }
        if matches.len() != 1 {
            return Ok(());
        }
        let server = &matches[0];
        if client
            .links
            .iter()
            .any(|link| link.trace_id == server.trace_id && link.span_id == server.id)
        {
            return Ok(());
        }
        let mut updated = client.clone();
        updated.links.push(StepLink {
            trace_id: server.trace_id.clone(),
            span_id: server.id.clone(),
            provenance: LinkProvenance::Inferred,
            reason: Some(format!(
                "unique OTLP HTTP server match for {method} {path} (service {}) within {INFERRED_WINDOW_MS} ms",
                server.service.as_deref().unwrap_or("unknown"),
            )),
            confidence: Some(0.6),
        });
        self.store.insert_step(&updated)?;
        Ok(())
    }
}

fn is_text_media(media_type: Option<&str>) -> bool {
    let Some(media_type) = media_type else {
        return true;
    };
    let lower = media_type.to_ascii_lowercase();
    lower.starts_with("text/")
        || lower.contains("json")
        || lower.contains("xml")
        || lower.contains("x-www-form-urlencoded")
        || lower.contains("javascript")
}

fn sha256_hex(content: &[u8]) -> String {
    Sha256::digest(content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn otlp_values(step: &Step) -> Vec<BrowserValue> {
    let Some(attributes) = step.attributes.as_object() else {
        return Vec::new();
    };
    attributes
        .iter()
        .filter(|(key, _)| {
            key.starts_with("db.query.parameter.")
                || key.starts_with("engine.value.")
                || *key == "http.request.body"
                || *key == "http.response.body"
        })
        .map(|(key, value)| {
            let content = match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            BrowserValue {
                label: Some(key.clone()),
                media_type: None,
                size: Some(u64::try_from(content.len()).unwrap_or(u64::MAX)),
                content: Some(content),
                truncated: false,
                binary: false,
            }
        })
        .collect()
}

fn inbound_label(root: &Step) -> String {
    let method = root
        .attributes
        .get("http.request.method")
        .or_else(|| root.attributes.get("http.method"))
        .and_then(Value::as_str);
    let route = root
        .attributes
        .get("http.route")
        .or_else(|| root.attributes.get("url.path"))
        .or_else(|| root.attributes.get("http.target"))
        .and_then(Value::as_str);
    match (method, route) {
        (Some(method), Some(route)) => format!("{method} {route}"),
        _ => root.name.clone(),
    }
}

fn browser_request(step: &Step) -> Option<(String, String)> {
    let method = step
        .attributes
        .get("http.request.method")
        .and_then(Value::as_str)?
        .to_ascii_uppercase();
    let url = step.attributes.get("url.full").and_then(Value::as_str)?;
    let path = Url::parse(url).ok()?.path().to_owned();
    Some((method, path))
}

fn server_request(step: &Step) -> Option<(String, String)> {
    let method = step
        .attributes
        .get("http.request.method")
        .or_else(|| step.attributes.get("http.method"))
        .and_then(Value::as_str)
        .map(str::to_ascii_uppercase)?;
    let path = step
        .attributes
        .get("url.path")
        .and_then(Value::as_str)
        .map(|path| path.split('?').next().unwrap_or(path).to_owned())
        .or_else(|| {
            step.attributes
                .get("http.target")
                .and_then(Value::as_str)
                .map(|path| path.split('?').next().unwrap_or(path).to_owned())
        })
        .or_else(|| {
            step.name
                .split_once(' ')
                .map(|(_, path)| path.split('?').next().unwrap_or(path).to_owned())
        })?;
    Some((method, path))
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

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
