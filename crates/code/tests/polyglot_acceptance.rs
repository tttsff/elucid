use engine_code::{FileState, ProjectFiles, ScanPolicy, scan_project};
use engine_ucm::{
    UcmNode, UcmNodeKind, architecture, callees, callers, dependencies, find_definition, impact,
    neighborhood, outline, references, search_symbols,
};
use std::path::{Path, PathBuf};

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/polyglot-code")
}

fn scan() -> ProjectFiles {
    scan_project(&fixture_root(), &ScanPolicy::default()).unwrap()
}

fn node<'a>(files: &'a ProjectFiles, file: &str, name: &str, kind: UcmNodeKind) -> &'a UcmNode {
    files
        .ucm
        .nodes
        .iter()
        .find(|node| node.file == file && node.name == name && node.kind == kind)
        .unwrap_or_else(|| panic!("missing {kind:?} {name} in {file}"))
}

fn has_node(files: &ProjectFiles, file: &str, name: &str, kind: UcmNodeKind) -> bool {
    files
        .ucm
        .nodes
        .iter()
        .any(|node| node.file == file && node.name == name && node.kind == kind)
}

#[test]
fn polyglot_fixture_is_understood_without_runtime_adapters() {
    let files = scan();

    assert_eq!(files.files.len(), 8);
    for (path, language, state) in [
        ("README.md", Some("markdown"), FileState::Parsed),
        ("web/src/api.ts", Some("typescript"), FileState::Parsed),
        ("web/src/app.ts", Some("typescript"), FileState::Parsed),
        (
            "server/src/OrderController.java",
            Some("java"),
            FileState::Parsed,
        ),
        (
            "server/src/order_service.py",
            Some("python"),
            FileState::Parsed,
        ),
        ("config/app.yaml", Some("yaml"), FileState::Parsed),
        ("infra/main.tf", Some("hcl"), FileState::Parsed),
        ("notes/unknown.notes", None, FileState::IndexedText),
    ] {
        let info = files
            .find_any(path)
            .unwrap_or_else(|| panic!("missing {path}"));
        assert_eq!(info.language.as_deref(), language, "{path}");
        assert_eq!(info.state, state, "{path}");
    }
    assert!(
        files
            .files
            .iter()
            .all(|file| file.state != FileState::Error)
    );
    assert!(
        files
            .providers
            .iter()
            .all(|provider| provider.id == "text" || provider.id == "tree-sitter")
    );

    assert!(has_node(
        &files,
        "web/src/api.ts",
        "Client",
        UcmNodeKind::Type
    ));
    assert!(has_node(
        &files,
        "web/src/api.ts",
        "helper",
        UcmNodeKind::Function
    ));
    assert!(has_node(
        &files,
        "web/src/api.ts",
        "fetchOrder",
        UcmNodeKind::Function
    ));
    assert!(has_node(
        &files,
        "web/src/app.ts",
        "loadOrder",
        UcmNodeKind::Function
    ));
    assert!(has_node(
        &files,
        "server/src/OrderController.java",
        "OrderController",
        UcmNodeKind::Type
    ));
    assert!(has_node(
        &files,
        "server/src/OrderController.java",
        "fetch",
        UcmNodeKind::Method
    ));
    assert!(has_node(
        &files,
        "server/src/order_service.py",
        "parse_order",
        UcmNodeKind::Function
    ));
    assert!(has_node(
        &files,
        "server/src/order_service.py",
        "OrderRepository",
        UcmNodeKind::Type
    ));
    assert!(
        files
            .ucm
            .nodes
            .iter()
            .any(|node| node.file == "config/app.yaml" && node.kind == UcmNodeKind::ConfigEntity)
    );
    assert!(
        files
            .ucm
            .nodes
            .iter()
            .any(|node| node.file == "infra/main.tf" && node.kind == UcmNodeKind::ConfigEntity)
    );
    assert!(
        files
            .ucm
            .nodes
            .iter()
            .any(|node| node.file == "README.md" && node.kind == UcmNodeKind::DocSection)
    );

    let unknown_nodes: Vec<_> = files
        .ucm
        .nodes
        .iter()
        .filter(|node| node.file == "notes/unknown.notes")
        .collect();
    assert_eq!(unknown_nodes.len(), 1);
    assert_eq!(unknown_nodes[0].kind, UcmNodeKind::File);

    let api_file = files
        .ucm
        .nodes
        .iter()
        .find(|node| node.kind == UcmNodeKind::File && node.file == "web/src/app.ts")
        .unwrap();
    let app_module = files
        .ucm
        .nodes
        .iter()
        .find(|node| {
            node.kind == UcmNodeKind::Module
                && node.file == "web/src/app.ts"
                && node.name == "./api"
        })
        .unwrap();
    assert_eq!(app_module.attributes["ucm.unresolved"], true);
    assert!(
        dependencies(&files.ucm, &api_file.id)
            .iter()
            .any(|related| {
                related.node.id == app_module.id
                    && related
                        .edge
                        .as_ref()
                        .is_some_and(|edge| edge.kind == engine_ucm::UcmEdgeKind::Imports)
            })
    );

    let storage = node(
        &files,
        "infra/main.tf",
        "storage",
        UcmNodeKind::ConfigEntity,
    );
    let hcl_module = files
        .ucm
        .nodes
        .iter()
        .find(|node| {
            node.kind == UcmNodeKind::Module
                && node.file == "infra/main.tf"
                && node.name == "./modules/storage"
        })
        .unwrap();
    assert_eq!(hcl_module.attributes["ucm.unresolved"], true);
    assert!(
        dependencies(&files.ucm, &storage.id)
            .iter()
            .any(|related| related.node.id == hcl_module.id)
    );
    assert!(files.ucm.nodes.iter().any(|node| {
        node.file == "infra/main.tf"
            && node.attributes.get("ucm.unresolved") == Some(&serde_json::json!(true))
    }));

    let load_order = node(&files, "web/src/app.ts", "loadOrder", UcmNodeKind::Function);
    let helper = node(&files, "web/src/api.ts", "helper", UcmNodeKind::Function);
    let fetch_order = node(
        &files,
        "web/src/api.ts",
        "fetchOrder",
        UcmNodeKind::Function,
    );
    let load_callees = callees(&files.ucm, &load_order.id);
    for expected in [
        ("web/src/api.ts", "fetchOrder"),
        ("web/src/api.ts", "helper"),
        ("web/src/api.ts", "sendOrder"),
    ] {
        assert!(
            load_callees
                .iter()
                .any(|related| related.node.file == expected.0 && related.node.name == expected.1),
            "loadOrder should call {expected:?}"
        );
    }
    let missing = load_callees
        .iter()
        .find(|related| related.node.name == "missingHelper")
        .expect("missingHelper call should remain visible");
    assert_eq!(missing.node.kind, UcmNodeKind::Other);
    assert_eq!(missing.node.attributes["ucm.unresolved"], true);
    assert!(
        missing
            .edge
            .as_ref()
            .is_some_and(|edge| edge.kind == engine_ucm::UcmEdgeKind::Calls)
    );
    assert!(
        load_callees
            .iter()
            .filter_map(|related| related.edge.as_ref())
            .any(|edge| edge.confidence == engine_ucm::UcmConfidence::Heuristic)
    );

    let load_neighborhood = neighborhood(&files.ucm, &load_order.id).unwrap();
    assert!(load_neighborhood.imports.iter().any(|related| {
        related.node.kind == UcmNodeKind::Module && related.node.name == "./api"
    }));

    let helper_callers = callers(&files.ucm, &helper.id);
    assert!(
        helper_callers
            .iter()
            .any(|related| related.node.file == "web/src/api.ts"
                && related.node.name == "fetchOrder")
    );
    assert!(
        helper_callers.iter().any(
            |related| related.node.file == "web/src/app.ts" && related.node.name == "loadOrder"
        )
    );
    assert!(
        callers(&files.ucm, &fetch_order.id)
            .iter()
            .any(
                |related| related.node.file == "web/src/app.ts" && related.node.name == "loadOrder"
            )
    );

    let client = node(&files, "web/src/api.ts", "Client", UcmNodeKind::Type);
    let client_references = references(&files.ucm, &client.id);
    let client_reference = client_references
        .iter()
        .find(|related| {
            related.node.file == "web/src/app.ts"
                && related.node.name == "loadOrder"
                && related
                    .edge
                    .as_ref()
                    .is_some_and(|edge| edge.kind == engine_ucm::UcmEdgeKind::References)
        })
        .expect("loadOrder should reference Client");
    let client_edge = client_reference.edge.as_ref().unwrap();
    assert_eq!(
        client_edge
            .attributes
            .get("source.sites")
            .and_then(serde_json::Value::as_array)
            .map(Vec::len),
        Some(2)
    );
    assert!(!client_edge.attributes.contains_key("ucm.conflicts"));

    let filename_outline = outline(&files.ucm, "web/src/api.ts");
    let outline_names: Vec<_> = filename_outline
        .iter()
        .map(|node| node.name.as_str())
        .collect();
    assert!(outline_names.contains(&"Client"));
    assert!(outline_names.contains(&"sendOrder"));
    assert!(outline_names.contains(&"helper"));
    assert!(outline_names.contains(&"fetchOrder"));
    assert!(
        filename_outline
            .iter()
            .all(|node| node.kind != UcmNodeKind::File)
    );
    assert!(
        filename_outline
            .windows(2)
            .all(|pair| pair[0].start_line <= pair[1].start_line)
    );

    let impacted = impact(&files.ucm, &helper.id);
    assert!(
        impacted
            .iter()
            .any(|node| node.file == "web/src/api.ts" && node.name == "fetchOrder")
    );
    assert!(
        impacted
            .iter()
            .any(|node| node.file == "web/src/app.ts" && node.name == "loadOrder")
    );

    let load_definitions = find_definition(&files.ucm, "loadOrder", None);
    assert!(
        load_definitions
            .iter()
            .any(|node| node.file == "web/src/app.ts")
    );
    assert!(load_definitions.iter().any(|node| {
        node.file == "server/src/OrderController.java" && node.kind == UcmNodeKind::Method
    }));
    assert!(
        search_symbols(&files.ucm, "helper")
            .iter()
            .any(|node| node.name == "helper")
    );

    let groups = architecture(&files.ucm);
    assert!(groups.iter().any(|group| {
        group.key == "web" && group.language.as_deref() == Some("typescript") && group.files == 2
    }));
    assert!(groups.iter().any(|group| {
        group.key == "notes" && group.language.is_none() && group.files == 1 && group.nodes == 0
    }));

    let second = scan();
    assert_eq!(files.files, second.files);
    assert_eq!(files.ucm, second.ucm);
    assert_eq!(files.providers, second.providers);
}
