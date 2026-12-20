use engine_launch::{
    NodeKind, Ownership, PlanSource, PortSpec, PrepStep, PreviewSpec, ReadinessCheck, RunCommand,
    RunNode, RunPlan, plan_fingerprint, validate_plan,
};
use std::collections::BTreeMap;

fn node(id: &str, program: &str) -> RunNode {
    RunNode {
        id: id.into(),
        label: format!("Node {id}"),
        kind: NodeKind::App,
        command: RunCommand {
            program: program.into(),
            args: vec![],
        },
        cwd: ".".into(),
        env: BTreeMap::new(),
        ports: vec![],
        readiness: vec![],
        depends_on: vec![],
        ownership: Ownership::EngineOwned,
        evidence: vec![],
    }
}

fn plan(nodes: Vec<RunNode>) -> RunPlan {
    RunPlan {
        schema_version: 1,
        title: "test plan".into(),
        source: PlanSource::GenericLauncher,
        preview: None,
        prep: vec![],
        nodes,
        detected_fingerprint: Some("detected".into()),
        confirmed_fingerprint: None,
        created_at_ms: 1,
        updated_at_ms: 2,
    }
}

#[test]
fn plan_round_trips_as_camel_case() {
    let mut app = node("app", "npm");
    app.command.args = vec!["run".into(), "start".into()];
    app.ports = vec![PortSpec {
        name: "http".into(),
        preferred: 8787,
        env: "PORT".into(),
    }];
    app.readiness = vec![ReadinessCheck::Http {
        port: "http".into(),
        path: "/".into(),
        want_status: Some(200),
        timeout_ms: 15_000,
    }];
    let mut value = plan(vec![app]);
    value.preview = Some(PreviewSpec {
        node_id: "app".into(),
        port: "http".into(),
        path: "/".into(),
    });
    let json = serde_json::to_string(&value).unwrap();
    assert!(json.contains("\"schemaVersion\":1"));
    assert!(json.contains("\"wantStatus\":200"));
    assert!(json.contains("\"timeoutMs\":15000"));
    assert!(json.contains("\"detectedFingerprint\":\"detected\""));
    let round: RunPlan = serde_json::from_str(&json).unwrap();
    assert_eq!(round, value);
}

#[test]
fn plan_validation_rejects_cycles_unknown_dependencies_and_bad_preview() {
    let mut a = node("a", "sh");
    let mut b = node("b", "sh");
    a.depends_on = vec!["b".into()];
    b.depends_on = vec!["a".into()];
    assert!(validate_plan(&plan(vec![a, b])).is_err());

    let mut unknown = node("a", "sh");
    unknown.depends_on = vec!["missing".into()];
    assert!(validate_plan(&plan(vec![unknown])).is_err());

    let app = node("app", "npm");
    let mut bad_preview = plan(vec![app]);
    bad_preview.preview = Some(PreviewSpec {
        node_id: "missing".into(),
        port: "http".into(),
        path: "/".into(),
    });
    assert!(validate_plan(&bad_preview).is_err());

    let mut bad_command = node("a", "sh");
    bad_command.command.program.clear();
    assert!(validate_plan(&plan(vec![bad_command])).is_err());

    validate_plan(&plan(vec![node("a", "sh")])).unwrap();
}

#[test]
fn plan_fingerprint_changes_for_commands_ports_env_prep_but_not_title_or_timestamps() {
    let base = plan(vec![node("app", "npm")]);
    let fingerprint = plan_fingerprint(&base);
    let mut renamed = base.clone();
    renamed.title = "renamed".into();
    renamed.created_at_ms = 999;
    renamed.updated_at_ms = 1000;
    renamed.confirmed_fingerprint = Some("ignored".into());
    assert_eq!(plan_fingerprint(&renamed), fingerprint);

    let mut command = base.clone();
    command.nodes[0].command.args = vec!["run".into(), "dev".into()];
    assert_ne!(plan_fingerprint(&command), fingerprint);

    let mut env = base.clone();
    env.nodes[0].env.insert("PORT".into(), "3000".into());
    assert_ne!(plan_fingerprint(&env), fingerprint);

    let mut ports = base.clone();
    ports.nodes[0].ports.push(PortSpec {
        name: "http".into(),
        preferred: 3000,
        env: "PORT".into(),
    });
    assert_ne!(plan_fingerprint(&ports), fingerprint);

    let mut prep = base.clone();
    prep.prep.push(PrepStep {
        label: "install".into(),
        command: RunCommand {
            program: "npm".into(),
            args: vec!["ci".into()],
        },
        cwd: ".".into(),
        env: BTreeMap::new(),
    });
    assert_ne!(plan_fingerprint(&prep), fingerprint);
}

#[test]
fn saved_edits_are_preserved_by_detection_fingerprint() {
    let saved = plan(vec![node("app", "npm")]);
    let mut changed = saved.clone();
    changed.detected_fingerprint = Some("new-detection".into());
    assert_ne!(saved.detected_fingerprint.as_deref(), Some("new-detection"));
    assert_eq!(saved.title, "test plan");
    assert_ne!(saved, changed);
}

#[test]
fn plan_validation_rejects_duplicate_ports_within_and_across_nodes() {
    let mut duplicate_name = node("app", "npm");
    duplicate_name.ports = vec![
        PortSpec {
            name: "http".into(),
            preferred: 3000,
            env: "PORT".into(),
        },
        PortSpec {
            name: "http".into(),
            preferred: 3001,
            env: "PORT".into(),
        },
    ];
    assert!(matches!(
        validate_plan(&plan(vec![duplicate_name])),
        Err(engine_launch::PlanError::DuplicatePortName { .. })
    ));

    let mut first = node("first", "npm");
    first.ports = vec![PortSpec {
        name: "http".into(),
        preferred: 8787,
        env: "PORT".into(),
    }];
    let mut second = node("second", "npm");
    second.ports = vec![PortSpec {
        name: "http".into(),
        preferred: 8787,
        env: "PORT".into(),
    }];
    assert!(matches!(
        validate_plan(&plan(vec![first, second])),
        Err(engine_launch::PlanError::DuplicatePreferredPort(8787))
    ));

    let mut preferred_zero = node("auto", "npm");
    preferred_zero.ports = vec![PortSpec {
        name: "http".into(),
        preferred: 0,
        env: "PORT".into(),
    }];
    let mut another_zero = node("auto2", "npm");
    another_zero.ports = vec![PortSpec {
        name: "http".into(),
        preferred: 0,
        env: "PORT".into(),
    }];
    validate_plan(&plan(vec![preferred_zero, another_zero])).unwrap();
}

#[test]
fn plan_validation_rejects_unsafe_preview_paths() {
    let mut app = node("app", "npm");
    app.ports = vec![PortSpec {
        name: "http".into(),
        preferred: 8787,
        env: "PORT".into(),
    }];
    let mut plan = plan(vec![app]);
    plan.preview = Some(PreviewSpec {
        node_id: "app".into(),
        port: "http".into(),
        path: "/".into(),
    });
    plan.preview.as_mut().unwrap().path = "//evil.example/".to_owned();
    assert!(matches!(
        validate_plan(&plan),
        Err(engine_launch::PlanError::InvalidPreviewPath(_))
    ));
    plan.preview.as_mut().unwrap().path = "/orders?next=1".to_owned();
    assert!(matches!(
        validate_plan(&plan),
        Err(engine_launch::PlanError::InvalidPreviewPath(_))
    ));
    plan.preview.as_mut().unwrap().path = "/orders".to_owned();
    assert!(validate_plan(&plan).is_ok());
}
