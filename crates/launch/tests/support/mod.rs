#![allow(dead_code)]

use engine_launch::{
    NodeKind, Ownership, PlanSource, PortSpec, PreviewSpec, ReadinessCheck, RunCommand, RunNode,
    RunPlan,
};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub const HTTP_SERVER: &str = "const http=require('node:http');const port=Number(process.env.PORT);const s=http.createServer((q,r)=>{r.writeHead(200);r.end('ok')});s.listen(port,'127.0.0.1',()=>console.log('ready '+port));";

pub fn node(id: &str, program: &str, args: &[&str]) -> RunNode {
    RunNode {
        id: id.to_owned(),
        label: format!("Node {id}"),
        kind: NodeKind::App,
        command: RunCommand {
            program: program.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        },
        cwd: ".".to_owned(),
        env: BTreeMap::new(),
        ports: Vec::new(),
        readiness: vec![ReadinessCheck::Process { timeout_ms: 5_000 }],
        depends_on: Vec::new(),
        ownership: Ownership::EngineOwned,
        evidence: Vec::new(),
    }
}

pub fn http_node(id: &str, preferred: u16) -> RunNode {
    RunNode {
        id: id.to_owned(),
        label: format!("HTTP {id}"),
        kind: NodeKind::App,
        command: RunCommand {
            program: "node".to_owned(),
            args: vec!["-e".to_owned(), HTTP_SERVER.to_owned()],
        },
        cwd: ".".to_owned(),
        env: BTreeMap::new(),
        ports: vec![PortSpec {
            name: "http".to_owned(),
            preferred,
            env: "PORT".to_owned(),
        }],
        readiness: vec![ReadinessCheck::Http {
            port: "http".to_owned(),
            path: "/".to_owned(),
            want_status: Some(200),
            timeout_ms: 8_000,
        }],
        depends_on: Vec::new(),
        ownership: Ownership::EngineOwned,
        evidence: Vec::new(),
    }
}

pub fn log_readiness(mut node: RunNode, pattern: &str) -> RunNode {
    node.readiness = vec![ReadinessCheck::Log {
        pattern: pattern.to_owned(),
        timeout_ms: 8_000,
    }];
    node
}

pub fn plan(
    nodes: Vec<RunNode>,
    prep: Vec<engine_launch::PrepStep>,
    preview: Option<PreviewSpec>,
) -> RunPlan {
    RunPlan {
        schema_version: 1,
        title: "supervisor test".to_owned(),
        source: PlanSource::Manual,
        preview,
        prep,
        nodes,
        detected_fingerprint: Some("test".to_owned()),
        confirmed_fingerprint: Some("test".to_owned()),
        created_at_ms: 1,
        updated_at_ms: 2,
    }
}

pub fn wait_until(mut condition: impl FnMut() -> bool, timeout: Duration, message: &str) {
    let deadline = Instant::now() + timeout;
    loop {
        if condition() {
            return;
        }
        assert!(Instant::now() < deadline, "{message}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn session_files(data_dir: &std::path::Path) -> usize {
    std::fs::read_dir(data_dir.join("sessions"))
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.path().is_file())
                .count()
        })
        .unwrap_or(0)
}
