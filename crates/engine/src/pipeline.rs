use engine_adapter_api::{AdapterRegistry, AgentSummary, MapContext};
use engine_evidence::{
    ActionAssembler, ProjectFilesHandle, SourceMapResolver, normalize_otlp_trace,
    parse_browser_event, resolve_browser_event,
};
use engine_gateway::GatewayMessage;
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::mpsc;

pub(crate) async fn run_pipeline(
    mut rx: mpsc::Receiver<GatewayMessage>,
    project: ProjectFilesHandle,
    resolver: SourceMapResolver,
    assembler: ActionAssembler,
    agents: Arc<StdMutex<Vec<AgentSummary>>>,
    adapters: Arc<AdapterRegistry>,
) {
    while let Some(message) = rx.recv().await {
        match message {
            GatewayMessage::OtlpJson(value) => {
                let Some(projects) = project.current() else {
                    eprintln!("engine: ignored OTLP trace because no project snapshot is loaded");
                    continue;
                };
                match normalize_otlp_trace(&value, &projects) {
                    Ok(mut steps) => {
                        for step in &mut steps {
                            adapters.map(
                                step,
                                &MapContext {
                                    root: &projects.root,
                                    files: &projects,
                                },
                            );
                        }
                        if let Err(error) = assembler.handle_otlp_steps(steps) {
                            eprintln!("engine: could not store OTLP evidence: {error}");
                        }
                    }
                    Err(error) => eprintln!("engine: ignored malformed OTLP trace: {error}"),
                }
            }
            GatewayMessage::AgentHello(hello) => {
                let summary = AgentSummary {
                    agent_id: hello.agent_id,
                    agent_version: hello.agent_version,
                    protocol_version: hello.protocol_version,
                    pid: hello.pid,
                };
                let mut agents = agents
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                agents.retain(|agent| agent.agent_id != summary.agent_id);
                agents.push(summary);
                agents.sort_by(|left, right| left.agent_id.cmp(&right.agent_id));
            }
            GatewayMessage::BrowserEvent(value) => {
                let event = match parse_browser_event(&value) {
                    Ok(event) => event,
                    Err(error) => {
                        eprintln!("engine: ignored malformed browser event: {error}");
                        continue;
                    }
                };
                let resolved = resolve_browser_event(event, &resolver).await;
                if let Err(error) = assembler.handle_browser_event(resolved) {
                    eprintln!("engine: could not store browser evidence: {error}");
                }
            }
        }
    }
}
