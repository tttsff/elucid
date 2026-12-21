use engine_launch::{DetectionInput, NodeKind, PlanSource, ReadinessCheck, detect_run_plans};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

fn web_sql_input(node_modules: bool, dist: bool) -> DetectionInput {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web-sql");
    let mut files = BTreeMap::new();
    for name in ["package.json", "package-lock.json", "README.md"] {
        files.insert(
            name.to_owned(),
            fs::read_to_string(root.join(name)).unwrap(),
        );
    }
    DetectionInput {
        files,
        has_node_modules: node_modules,
        has_dist: dist,
        kiri_available: false,
    }
}

fn args(node: &engine_launch::RunNode) -> Vec<&str> {
    node.command.args.iter().map(String::as_str).collect()
}

#[test]
fn detect_package_script_finds_web_sql_start_with_readme_port_evidence() {
    let outcome = detect_run_plans(&web_sql_input(true, true));
    assert!(!outcome.fingerprint.is_empty());
    let candidate = outcome
        .candidates
        .iter()
        .find(|plan| {
            plan.nodes
                .iter()
                .any(|node| node.command.program == "npm" && args(node) == ["run", "start"])
        })
        .expect("npm run start candidate");
    assert_eq!(candidate.source, PlanSource::GenericLauncher);
    let app = &candidate.nodes[0];
    assert_eq!(app.kind, NodeKind::App);
    assert_eq!(app.cwd, ".");
    assert_eq!(app.ports[0].preferred, 8787);
    assert_eq!(app.ports[0].env, "PORT");
    assert!(
        matches!(app.readiness.first(), Some(ReadinessCheck::Http { path, .. }) if path == "/")
    );
    assert_eq!(
        candidate
            .preview
            .as_ref()
            .map(|preview| preview.node_id.as_str()),
        Some(app.id.as_str())
    );
    assert!(
        app.evidence
            .iter()
            .any(|evidence| evidence.path == "package.json")
    );
    assert!(
        app.evidence
            .iter()
            .any(|evidence| evidence.path == "README.md")
    );
    assert!(candidate.prep.is_empty());

    let missing = detect_run_plans(&web_sql_input(false, false));
    let candidate = missing
        .candidates
        .iter()
        .find(|plan| {
            plan.nodes
                .iter()
                .any(|node| node.command.program == "npm" && args(node) == ["run", "start"])
        })
        .expect("candidate with prep");
    let prep = candidate
        .prep
        .iter()
        .map(|step| (step.command.program.as_str(), step.command.args.join(" ")))
        .collect::<Vec<_>>();
    assert!(prep.contains(&("npm", "ci".to_string())));
    assert!(prep.contains(&("npm", "run build".to_string())));
}

#[test]
fn detect_dev_candidate_skips_build_prep_but_production_start_keeps_it() {
    let package = r#"{
      "name": "prep-matrix",
      "scripts": { "dev": "vite", "start": "node server.js", "build": "vite build" }
    }"#;
    let input = DetectionInput {
        files: BTreeMap::from([("package.json".to_owned(), package.to_owned())]),
        has_node_modules: false,
        has_dist: false,
        kiri_available: false,
    };
    let outcome = detect_run_plans(&input);
    let prep_for = |script: &str| -> Vec<String> {
        outcome
            .candidates
            .iter()
            .find(|plan| {
                plan.nodes.iter().any(|node| {
                    node.command.program == "npm"
                        && node.command.args.last().map(String::as_str) == Some(script)
                })
            })
            .unwrap_or_else(|| panic!("npm run {script} candidate"))
            .prep
            .iter()
            .map(|step| format!("{} {}", step.command.program, step.command.args.join(" ")))
            .collect()
    };
    let dev = prep_for("dev");
    assert!(dev.contains(&"npm install".to_owned()));
    assert!(!dev.contains(&"npm run build".to_owned()));
    let start = prep_for("start");
    assert!(start.contains(&"npm install".to_owned()));
    assert!(start.contains(&"npm run build".to_owned()));
    let titles = outcome
        .candidates
        .iter()
        .map(|plan| plan.title.as_str())
        .collect::<Vec<_>>();
    assert!(titles.contains(&"Run package script dev with npm"));
    assert!(titles.contains(&"Run package script start with npm"));
}

#[test]
fn detect_returns_every_package_script_candidate_instead_of_silently_picking_one() {
    let package = r#"{
      "name": "ambiguous",
      "scripts": { "dev": "vite --port 4000", "start": "node server.js" }
    }"#;
    let input = DetectionInput {
        files: BTreeMap::from([("package.json".to_owned(), package.to_owned())]),
        has_node_modules: true,
        has_dist: true,
        kiri_available: false,
    };
    let outcome = detect_run_plans(&input);
    let scripts = outcome
        .candidates
        .iter()
        .flat_map(|plan| plan.nodes.iter())
        .filter(|node| node.command.program == "npm")
        .map(|node| node.command.args.join(" "))
        .collect::<Vec<_>>();
    assert!(scripts.contains(&"run dev".to_string()));
    assert!(scripts.contains(&"run start".to_string()));
    assert!(
        outcome
            .candidates
            .iter()
            .all(|plan| !plan.title.contains("web-sql"))
    );
}

#[test]
fn detect_compose_makefile_and_readme_candidates_report_ambiguity_and_absence() {
    let compose = "services:\n  web:\n    image: nginx\n    ports:\n      - \"8080:80\"\n";
    let makefile = "dev:\n\tnpm run dev\nstart:\n\tnpm start\n";
    let readme = "Run the app:\n\n```sh\nnpm start\n```\nIt listens on http://localhost:9123.\n";
    let files = BTreeMap::from([
        ("compose.yaml".to_owned(), compose.to_owned()),
        ("Makefile".to_owned(), makefile.to_owned()),
        ("README.md".to_owned(), readme.to_owned()),
    ]);
    let available = detect_run_plans(&DetectionInput {
        files: files.clone(),
        has_node_modules: false,
        has_dist: false,
        kiri_available: true,
    });
    assert!(available.candidates.iter().any(|plan| {
        plan.nodes
            .iter()
            .any(|node| node.kind == NodeKind::Compose && node.command.program == "kiri")
    }));
    assert!(available.candidates.iter().any(|plan| {
        plan.nodes
            .iter()
            .any(|node| node.command.program == "make" && args(node) == ["dev"])
    }));
    assert!(
        available
            .candidates
            .iter()
            .any(|plan| plan.nodes.iter().any(|node| node.command.program == "npm"))
    );

    let no_kiri = detect_run_plans(&DetectionInput {
        files: files.clone(),
        has_node_modules: false,
        has_dist: false,
        kiri_available: false,
    });
    assert!(
        no_kiri
            .candidates
            .iter()
            .all(|plan| plan.nodes.iter().all(|node| node.kind != NodeKind::Compose))
    );
    assert!(
        no_kiri
            .warnings
            .iter()
            .any(|warning| warning.contains("Kiri"))
    );

    let none = detect_run_plans(&DetectionInput {
        files: BTreeMap::from([(
            "README.md".to_owned(),
            "This project is documentation only.\n".to_owned(),
        )]),
        has_node_modules: false,
        has_dist: false,
        kiri_available: false,
    });
    assert!(none.candidates.is_empty());
    assert!(!none.warnings.is_empty());
}

#[test]
fn detect_translates_readme_docker_compose_to_kiri_and_never_proposes_docker() {
    let readme = "Run everything:\n\n```sh\ndocker compose up\n```\n";
    let files = BTreeMap::from([("README.md".to_owned(), readme.to_owned())]);
    let available = detect_run_plans(&DetectionInput {
        files: files.clone(),
        has_node_modules: false,
        has_dist: false,
        kiri_available: true,
    });
    let plan = available
        .candidates
        .iter()
        .find(|plan| plan.nodes.iter().any(|node| node.kind == NodeKind::Compose))
        .expect("README docker compose should produce a Kiri Compose candidate");
    let node = &plan.nodes[0];
    assert_eq!(node.command.program, "kiri");
    assert_eq!(args(node), ["compose", "up"]);
    assert!(available.candidates.iter().all(|plan| {
        plan.nodes
            .iter()
            .all(|node| node.command.program != "docker")
    }));

    let unavailable = detect_run_plans(&DetectionInput {
        files,
        has_node_modules: false,
        has_dist: false,
        kiri_available: false,
    });
    assert!(unavailable.candidates.is_empty());
    assert!(
        unavailable
            .warnings
            .iter()
            .any(|warning| warning.contains("Kiri"))
    );

    // An explicit Kiri command is accepted only when the Kiri CLI exists.
    let readme = "```sh\nkiri compose up\n```\n";
    let explicit = detect_run_plans(&DetectionInput {
        files: BTreeMap::from([("README.md".to_owned(), readme.to_owned())]),
        has_node_modules: false,
        has_dist: false,
        kiri_available: true,
    });
    assert!(
        explicit
            .candidates
            .iter()
            .any(|plan| plan.nodes.iter().any(|node| node.command.program == "kiri"))
    );
}
