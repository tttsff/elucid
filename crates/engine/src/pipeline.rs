use engine_code::ProjectFiles;
use engine_evidence::{
    ActionAssembler, SourceMapResolver, normalize_otlp_trace, parse_browser_event,
    resolve_browser_event,
};
use engine_gateway::GatewayMessage;
use std::sync::Arc;
use tokio::sync::mpsc;

pub(crate) async fn run_pipeline(
    mut rx: mpsc::Receiver<GatewayMessage>,
    project: Arc<ProjectFiles>,
    resolver: SourceMapResolver,
    assembler: ActionAssembler,
) {
    while let Some(message) = rx.recv().await {
        match message {
            GatewayMessage::OtlpJson(value) => match normalize_otlp_trace(&value, &project) {
                Ok(steps) => {
                    if let Err(error) = assembler.handle_otlp_steps(steps) {
                        eprintln!("engine: could not store OTLP evidence: {error}");
                    }
                }
                Err(error) => eprintln!("engine: ignored malformed OTLP trace: {error}"),
            },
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
