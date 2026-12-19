use engine_search::{CHUNK_MAX_CHARS, SearchFile, build_chunks};
use engine_ucm::{
    UcmConfidence, UcmEdge, UcmEdgeKind, UcmGraph, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const CHECKOUT: &str = "import { sendOrder } from './order';\nimport { loadCart } from './cart';\n\nexport function checkoutCart() {\n  const cart = loadCart();\n  return sendOrder(cart);\n}\n\nexport class Checkout {\n  submit() {\n    return checkoutCart();\n  }\n}\n";

const ORDER: &str = "export function sendOrder(cart: Order) {\n  return orderClient.post(cart);\n}\n\nexport const orderClient = createClient();\n\nexport type Order = { id: string };\n";

fn sha256(value: &str) -> String {
    Sha256::digest(value.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn node(
    id: &str,
    kind: UcmNodeKind,
    name: &str,
    qualified: Option<&str>,
    file: &str,
    start: u32,
    end: u32,
    signature: &str,
    doc: &str,
) -> UcmNode {
    let mut attributes = BTreeMap::new();
    attributes.insert("signature".into(), json!(signature));
    attributes.insert("doc".into(), json!(doc));
    UcmNode {
        id: UcmNodeId(id.into()),
        kind,
        name: name.into(),
        qualified_name: qualified.map(str::to_owned),
        file: file.into(),
        start_line: start,
        start_column: 1,
        end_line: end,
        end_column: 1,
        language: "typescript".into(),
        origin: UcmOrigin::Grammar,
        confidence: UcmConfidence::Syntactic,
        attributes,
    }
}

fn edge(from: &str, to: &str, kind: UcmEdgeKind) -> UcmEdge {
    UcmEdge {
        from: UcmNodeId(from.into()),
        to: UcmNodeId(to.into()),
        kind,
        origin: UcmOrigin::Grammar,
        confidence: UcmConfidence::Syntactic,
        attributes: BTreeMap::new(),
    }
}

fn fixture() -> UcmGraph {
    let nodes = vec![
        node(
            "file:src/checkout.ts",
            UcmNodeKind::File,
            "src/checkout.ts",
            None,
            "src/checkout.ts",
            1,
            13,
            "",
            "",
        ),
        node(
            "file:src/order.ts",
            UcmNodeKind::File,
            "src/order.ts",
            None,
            "src/order.ts",
            1,
            7,
            "",
            "",
        ),
        node(
            "grammar:checkoutCart",
            UcmNodeKind::Function,
            "checkoutCart",
            Some("checkoutCart"),
            "src/checkout.ts",
            4,
            7,
            "export function checkoutCart()",
            "Sends the cart to the order service.",
        ),
        node(
            "grammar:Checkout",
            UcmNodeKind::Type,
            "Checkout",
            Some("Checkout"),
            "src/checkout.ts",
            9,
            13,
            "export class Checkout",
            "Cart checkout facade.",
        ),
        node(
            "grammar:submit",
            UcmNodeKind::Method,
            "submit",
            Some("Checkout.submit"),
            "src/checkout.ts",
            10,
            12,
            "submit()",
            "Submits the cart.",
        ),
        node(
            "grammar:sendOrder",
            UcmNodeKind::Function,
            "sendOrder",
            Some("sendOrder"),
            "src/order.ts",
            1,
            3,
            "export function sendOrder(cart: Order)",
            "Sends the order.",
        ),
        node(
            "grammar:orderClient",
            UcmNodeKind::Function,
            "orderClient",
            Some("orderClient"),
            "src/order.ts",
            5,
            5,
            "export const orderClient",
            "Order client.",
        ),
        node(
            "grammar:Order",
            UcmNodeKind::Type,
            "Order",
            Some("Order"),
            "src/order.ts",
            7,
            7,
            "export type Order",
            "Order shape.",
        ),
        node(
            "grammar:loadCart",
            UcmNodeKind::Function,
            "loadCart",
            Some("loadCart"),
            "src/cart.ts",
            1,
            1,
            "loadCart()",
            "Loads the cart.",
        ),
        node(
            "module:./order",
            UcmNodeKind::Module,
            "./order",
            None,
            "src/checkout.ts",
            1,
            1,
            "",
            "",
        ),
        node(
            "module:./cart",
            UcmNodeKind::Module,
            "./cart",
            None,
            "src/checkout.ts",
            1,
            1,
            "",
            "",
        ),
    ];
    let mut nodes = nodes;
    for node in &mut nodes {
        if node.kind == UcmNodeKind::Module {
            node.attributes.insert("ucm.unresolved".into(), json!(true));
        }
    }
    let edges = vec![
        edge(
            "file:src/checkout.ts",
            "module:./order",
            UcmEdgeKind::Imports,
        ),
        edge(
            "file:src/checkout.ts",
            "module:./cart",
            UcmEdgeKind::Imports,
        ),
        edge(
            "grammar:checkoutCart",
            "grammar:sendOrder",
            UcmEdgeKind::Calls,
        ),
        edge(
            "grammar:checkoutCart",
            "grammar:loadCart",
            UcmEdgeKind::Calls,
        ),
        edge(
            "grammar:checkoutCart",
            "grammar:Order",
            UcmEdgeKind::References,
        ),
        edge("grammar:submit", "grammar:checkoutCart", UcmEdgeKind::Calls),
        edge(
            "grammar:orderClient",
            "grammar:checkoutCart",
            UcmEdgeKind::References,
        ),
    ];
    UcmGraph { nodes, edges }
}

fn files<'a>(checkout: &'a str, order: &'a str) -> Vec<SearchFile<'a>> {
    vec![
        SearchFile {
            relative_path: "src/checkout.ts",
            language: Some("typescript"),
            text: checkout,
        },
        SearchFile {
            relative_path: "src/order.ts",
            language: Some("typescript"),
            text: order,
        },
    ]
}

fn chunk<'a>(
    chunks: &'a [engine_search::SearchChunk],
    symbol: &str,
) -> &'a engine_search::SearchChunk {
    chunks
        .iter()
        .find(|chunk| chunk.symbol_name.as_deref() == Some(symbol))
        .unwrap_or_else(|| panic!("missing chunk for {symbol}"))
}

#[test]
fn symbol_chunks_carry_source_ucm_context_and_provider_metadata() {
    let graph = fixture();
    let chunks = build_chunks(&graph, &files(CHECKOUT, ORDER));
    let checkout = chunk(&chunks, "checkoutCart");

    assert_eq!(checkout.path, "src/checkout.ts");
    assert_eq!(checkout.language.as_deref(), Some("typescript"));
    assert_eq!(checkout.kind, "function");
    assert_eq!(checkout.qualified_name.as_deref(), Some("checkoutCart"));
    assert_eq!(checkout.origin.as_deref(), Some("grammar"));
    assert_eq!(checkout.confidence.as_deref(), Some("syntactic"));
    assert_eq!((checkout.start_line, checkout.end_line), (4, 7));
    assert_eq!(
        checkout.body,
        "export function checkoutCart() {\n  const cart = loadCart();\n  return sendOrder(cart);\n}"
    );
    assert!(checkout.title.contains("src/checkout.ts"));
    assert!(checkout.title.contains("checkoutCart"));
    for expected in [
        "Path: src/checkout.ts",
        "Language: typescript",
        "Kind: function",
        "Symbol: checkoutCart",
        "Signature: export function checkoutCart()",
        "Documentation: Sends the cart to the order service.",
        "Imports:",
        "./order",
        "./cart",
        "Callers: Checkout.submit",
        "Callees:",
        "sendOrder",
        "loadCart",
        "References: orderClient",
        "Types: Order",
    ] {
        assert!(
            checkout.document.contains(expected),
            "missing {expected:?} in:\n{}",
            checkout.document
        );
    }
    assert!(
        checkout.tokens.contains("checkoutcart"),
        "{}",
        checkout.tokens
    );
    assert!(checkout.tokens.contains("checkout"), "{}", checkout.tokens);
    assert_eq!(checkout.content_hash, sha256(&checkout.document));
    assert_eq!(
        checkout.id,
        sha256(&format!(
            "1\0src/checkout.ts\0{}\0{}\0{}",
            checkout.start_line, checkout.end_line, checkout.content_hash
        ))
    );

    let class = chunk(&chunks, "Checkout");
    assert_eq!(class.kind, "type");
    assert!(class.body.contains("export class Checkout"));
    assert!(class.document.contains("Signature: export class Checkout"));
    let submit = chunk(&chunks, "submit");
    assert_eq!(submit.kind, "method");
    assert_eq!(submit.qualified_name.as_deref(), Some("Checkout.submit"));
    let send = chunk(&chunks, "sendOrder");
    assert!(send.document.contains("Callees:") || send.document.contains("Documentation:"));
    assert!(chunks.iter().any(|chunk| chunk.symbol_name.is_none()));
}

#[test]
fn gaps_and_unknown_files_cover_every_line_without_symbols() {
    let graph = fixture();
    let chunks = build_chunks(&graph, &files(CHECKOUT, ORDER));
    for (path, text) in [("src/checkout.ts", CHECKOUT), ("src/order.ts", ORDER)] {
        let line_count = text.lines().count() as u32;
        for line in 1..=line_count {
            assert!(
                chunks.iter().any(|chunk| chunk.path == path
                    && chunk.start_line <= line
                    && chunk.end_line >= line),
                "line {line} of {path} is uncovered"
            );
        }
    }
    let gaps = chunks
        .iter()
        .filter(|chunk| chunk.path == "src/checkout.ts" && chunk.symbol_name.is_none())
        .collect::<Vec<_>>();
    assert!(
        gaps.iter()
            .any(|chunk| chunk.start_line == 1 && chunk.end_line == 3)
    );
    assert!(
        gaps.iter()
            .any(|chunk| chunk.start_line == 8 && chunk.end_line == 8)
    );
    assert!(gaps.iter().all(|chunk| chunk.kind == "file"));
    assert!(gaps[0].document.contains("Imports:"));
    assert!(gaps[0].document.contains("./order"));

    let empty: Vec<SearchFile<'_>> = vec![SearchFile {
        relative_path: "notes/guide.unknown",
        language: None,
        text: "alpha\nbeta\ngamma",
    }];
    let graph = UcmGraph::default();
    let chunks = build_chunks(&graph, &empty);
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].title, "notes/guide.unknown");
    assert_eq!(chunks[0].kind, "file");
    assert_eq!(chunks[0].symbol_name, None);
    assert_eq!(chunks[0].language, None);
    assert!(chunks[0].document.contains("Language: text"));
    assert_eq!(chunks[0].body, "alpha\nbeta\ngamma");
    assert_eq!((chunks[0].start_line, chunks[0].end_line), (1, 3));
    assert_eq!(chunks[0].origin, None);
}

#[test]
fn large_units_split_with_overlap_and_minified_lines_split_by_chars() {
    let mut text = String::from("export function huge() {\n");
    for line in 0..400 {
        text.push_str(&format!("  const value{line} = \"{}\";\n", "x".repeat(20)));
    }
    text.push_str("}\n");
    let line_count = text.lines().count() as u32;
    let huge_node = node(
        "grammar:huge",
        UcmNodeKind::Function,
        "huge",
        Some("huge"),
        "src/huge.ts",
        1,
        line_count,
        "export function huge()",
        "Huge function.",
    );
    let graph = UcmGraph {
        nodes: vec![huge_node],
        edges: vec![],
    };
    let sources = [SearchFile {
        relative_path: "src/huge.ts",
        language: Some("typescript"),
        text: &text,
    }];
    let chunks = build_chunks(&graph, &sources);
    assert!(chunks.len() > 1, "expected split chunks");
    assert!(
        chunks
            .iter()
            .all(|chunk| chunk.symbol_name.as_deref() == Some("huge"))
    );
    assert_eq!(chunks[0].start_line, 1);
    assert_eq!(chunks[chunks.len() - 1].end_line, line_count);
    for pair in chunks.windows(2) {
        assert!(
            pair[1].start_line <= pair[0].end_line,
            "split ranges should overlap: {:?} then {:?}",
            (pair[0].start_line, pair[0].end_line),
            (pair[1].start_line, pair[1].end_line)
        );
    }
    let total: usize = chunks.iter().map(|chunk| chunk.body.chars().count()).sum();
    assert!(total > text.chars().count());
    assert!(text.chars().count() > CHUNK_MAX_CHARS);
    let minified = format!(
        "export function tiny() {{ {} }}",
        "x".repeat(CHUNK_MAX_CHARS * 4)
    );
    let minified_node = node(
        "grammar:tiny",
        UcmNodeKind::Function,
        "tiny",
        Some("tiny"),
        "src/tiny.ts",
        1,
        1,
        "export function tiny()",
        "Minified.",
    );
    let graph = UcmGraph {
        nodes: vec![minified_node],
        edges: vec![],
    };
    let sources = [SearchFile {
        relative_path: "src/tiny.ts",
        language: Some("typescript"),
        text: &minified,
    }];
    let chunks = build_chunks(&graph, &sources);
    assert!(chunks.len() > 1);
    assert!(
        chunks
            .iter()
            .all(|chunk| chunk.start_line == 1 && chunk.end_line == 1)
    );
    assert!(chunks.iter().all(|chunk| !chunk.body.is_empty()));
}

#[test]
fn chunk_ids_and_order_are_deterministic_and_change_only_for_affected_files() {
    let graph = fixture();
    let first = build_chunks(&graph, &files(CHECKOUT, ORDER));
    let second = build_chunks(&graph, &files(CHECKOUT, ORDER));
    assert_eq!(first, second);

    let changed_checkout =
        CHECKOUT.replace("return sendOrder(cart);", "return sendOrder({ ...cart });");
    let source_changed = build_chunks(&graph, &files(&changed_checkout, ORDER));
    let order_ids = |chunks: &[engine_search::SearchChunk]| {
        chunks
            .iter()
            .filter(|chunk| chunk.path == "src/order.ts")
            .map(|chunk| chunk.id.clone())
            .collect::<Vec<_>>()
    };
    assert_ne!(
        first
            .iter()
            .filter(|chunk| chunk.path == "src/checkout.ts")
            .map(|chunk| chunk.id.clone())
            .collect::<Vec<_>>(),
        source_changed
            .iter()
            .filter(|chunk| chunk.path == "src/checkout.ts")
            .map(|chunk| chunk.id.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(order_ids(&first), order_ids(&source_changed));

    let mut graph_changed = graph.clone();
    graph_changed.nodes.push(node(
        "grammar:secondCaller",
        UcmNodeKind::Function,
        "secondCaller",
        Some("secondCaller"),
        "src/cart.ts",
        1,
        1,
        "secondCaller()",
        "Another caller.",
    ));
    graph_changed.edges.push(edge(
        "grammar:secondCaller",
        "grammar:checkoutCart",
        UcmEdgeKind::Calls,
    ));
    let context_changed = build_chunks(&graph_changed, &files(CHECKOUT, ORDER));
    assert_ne!(
        chunk(&first, "checkoutCart").id,
        chunk(&context_changed, "checkoutCart").id
    );
    assert!(
        chunk(&context_changed, "checkoutCart")
            .document
            .contains("secondCaller")
    );
    assert_eq!(order_ids(&first), order_ids(&context_changed));
}

#[test]
fn context_lists_are_length_bounded_and_unresolved_nodes_are_not_symbol_units() {
    let mut graph = fixture();
    graph.nodes.push({
        let mut unresolved = node(
            "grammar:unresolved",
            UcmNodeKind::Function,
            "unresolved",
            Some("unresolved"),
            "src/checkout.ts",
            8,
            8,
            "",
            "",
        );
        unresolved
            .attributes
            .insert("ucm.unresolved".into(), json!(true));
        unresolved
    });
    for index in 0..20 {
        let id = format!("grammar:caller{index}");
        graph.nodes.push(node(
            &id,
            UcmNodeKind::Function,
            &format!("caller{index}"),
            Some(&format!("caller{index}")),
            "src/cart.ts",
            1,
            1,
            &format!("caller{index}()"),
            "",
        ));
        graph
            .edges
            .push(edge(&id, "grammar:checkoutCart", UcmEdgeKind::Calls));
    }
    let chunks = build_chunks(&graph, &files(CHECKOUT, ORDER));
    assert!(
        chunks
            .iter()
            .all(|chunk| chunk.symbol_name.as_deref() != Some("unresolved"))
    );
    let document = &chunk(&chunks, "checkoutCart").document;
    let callers = document
        .lines()
        .find(|line| line.starts_with("Callers:"))
        .expect("callers line");
    let count = callers
        .trim_start_matches("Callers: ")
        .split(", ")
        .filter(|value| !value.is_empty())
        .count();
    assert!(count <= 12, "caller context was not bounded: {callers}");
    assert!(document.len() < 100_000);
}
