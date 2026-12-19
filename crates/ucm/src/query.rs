//! Deterministic navigation and analysis queries over the Universal Code Model.
//!
//! The queries are language-agnostic: they only inspect UCM node/edge kinds,
//! positions, names and attributes. File nodes and unresolved placeholder nodes
//! are not symbols: they are omitted from outlines, definition lookup, symbol
//! search and architecture counts. `references` combines the two reference-like
//! edge kinds (`references` and `config_reference`); calls, imports and
//! containment have dedicated queries. Definition lookup ranks by confidence,
//! breaks ties for the same file, then orders by location. Architecture groups
//! files by their top-level path segment (module/package proxy) and language.
//! Impact is a cycle-safe reverse traversal over calls, references, imports and
//! containment; a file target also seeds the symbols in that file so file-level
//! impact is useful. A symbol neighborhood includes the imports of its
//! containing file, alongside any imports attached directly to the symbol.

use crate::{UcmEdge, UcmEdgeKind, UcmGraph, UcmNode, UcmNodeId, UcmNodeKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelatedNode {
    pub node: UcmNode,
    pub edge: Option<UcmEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchitectureGroup {
    pub key: String,
    pub language: Option<String>,
    pub nodes: usize,
    pub files: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Neighborhood {
    pub node: UcmNode,
    pub callers: Vec<RelatedNode>,
    pub callees: Vec<RelatedNode>,
    pub imports: Vec<RelatedNode>,
    pub references: Vec<RelatedNode>,
    pub types: Vec<RelatedNode>,
}

/// Composed navigation context for one UCM node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolContext {
    pub node: UcmNode,
    pub definitions: Vec<UcmNode>,
    pub references: Vec<RelatedNode>,
    pub callers: Vec<RelatedNode>,
    pub callees: Vec<RelatedNode>,
    pub imports: Vec<RelatedNode>,
    pub types: Vec<RelatedNode>,
    pub dependencies: Vec<RelatedNode>,
    pub dependents: Vec<RelatedNode>,
    pub impact: Vec<UcmNode>,
}

/// Symbols in a file, ordered by source position.
/// Find the most specific UCM node that encloses a source location. Used to
/// link observed runtime source references to code navigation without ever
/// creating runtime evidence from static facts.
pub fn enclosing_node<'a>(graph: &'a UcmGraph, file: &str, line: u32) -> Option<&'a UcmNode> {
    graph
        .nodes
        .iter()
        .filter(|node| {
            is_symbol(node)
                && node.file == file
                && node.start_line <= line
                && line <= node.end_line.max(node.start_line)
        })
        .min_by(|left, right| {
            let left_span = left.end_line.saturating_sub(left.start_line);
            let right_span = right.end_line.saturating_sub(right.start_line);
            left_span
                .cmp(&right_span)
                .then_with(|| right.confidence.rank().cmp(&left.confidence.rank()))
                .then_with(|| kind_rank(left.kind).cmp(&kind_rank(right.kind)))
                .then_with(|| left.start_line.cmp(&right.start_line))
                .then_with(|| left.id.0.cmp(&right.id.0))
        })
}

fn kind_rank(kind: crate::UcmNodeKind) -> u8 {
    use crate::UcmNodeKind;
    match kind {
        UcmNodeKind::Method | UcmNodeKind::Function => 0,
        UcmNodeKind::Type => 1,
        UcmNodeKind::Field => 2,
        UcmNodeKind::Module | UcmNodeKind::Namespace => 3,
        UcmNodeKind::ConfigEntity => 4,
        UcmNodeKind::DocSection => 5,
        UcmNodeKind::File => 6,
        UcmNodeKind::Other => 7,
    }
}

pub fn outline(graph: &UcmGraph, file: &str) -> Vec<UcmNode> {
    let mut nodes = graph
        .nodes
        .iter()
        .filter(|node| node.file == file && is_symbol(node))
        .cloned()
        .collect::<Vec<_>>();
    nodes.sort_by(node_order);
    nodes
}

/// All definitions matching `name`, ordered by confidence, same-file tie and location.
pub fn find_definition(graph: &UcmGraph, name: &str, from_file: Option<&str>) -> Vec<UcmNode> {
    let mut definitions = graph
        .nodes
        .iter()
        .filter(|node| is_symbol(node) && node.name == name)
        .cloned()
        .collect::<Vec<_>>();
    definitions.sort_by(|left, right| {
        let left_same_file = from_file.is_some_and(|file| left.file == file);
        let right_same_file = from_file.is_some_and(|file| right.file == file);
        right
            .confidence
            .rank()
            .cmp(&left.confidence.rank())
            .then_with(|| right_same_file.cmp(&left_same_file))
            .then_with(|| node_order(left, right))
    });
    definitions
}

/// Incoming reference-like edges (`references` and `config_reference`).
pub fn references(graph: &UcmGraph, target: &UcmNodeId) -> Vec<RelatedNode> {
    incoming(
        graph,
        target,
        &[UcmEdgeKind::References, UcmEdgeKind::ConfigReference],
    )
}

/// Incoming calls.
pub fn callers(graph: &UcmGraph, target: &UcmNodeId) -> Vec<RelatedNode> {
    incoming(graph, target, &[UcmEdgeKind::Calls])
}

/// Outgoing calls.
pub fn callees(graph: &UcmGraph, source: &UcmNodeId) -> Vec<RelatedNode> {
    outgoing(graph, source, &[UcmEdgeKind::Calls])
}

/// Outgoing import targets.
pub fn dependencies(graph: &UcmGraph, source: &UcmNodeId) -> Vec<RelatedNode> {
    outgoing(graph, source, &[UcmEdgeKind::Imports])
}

/// Incoming import sources.
pub fn dependents(graph: &UcmGraph, target: &UcmNodeId) -> Vec<RelatedNode> {
    incoming(graph, target, &[UcmEdgeKind::Imports])
}

/// Cycle-safe reverse reachability over calls, references, imports and containment.
///
/// For a file target, symbols in that file seed the same traversal, so callers of
/// the file's definitions are included. The target and file seeds themselves are
/// not returned.
pub fn impact(graph: &UcmGraph, target: &UcmNodeId) -> Vec<UcmNode> {
    let Some(target_node) = graph.node(target) else {
        return Vec::new();
    };

    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert(target.clone());
    queue.push_back(target.clone());

    if target_node.kind == UcmNodeKind::File {
        for node in &graph.nodes {
            if node.file == target_node.file && is_symbol(node) && visited.insert(node.id.clone()) {
                queue.push_back(node.id.clone());
            }
        }
    }

    let mut impacted = Vec::new();
    while let Some(current) = queue.pop_front() {
        for edge in graph
            .edges
            .iter()
            .filter(|edge| edge.to == current && is_impact_edge(edge.kind))
        {
            let Some(source) = graph.node(&edge.from) else {
                continue;
            };
            if visited.insert(source.id.clone()) {
                impacted.push(source.clone());
                queue.push_back(source.id.clone());
            }
        }
    }
    impacted.sort_by(node_order);
    impacted
}

/// Summarize modules/packages by top-level path segment and language.
pub fn architecture(graph: &UcmGraph) -> Vec<ArchitectureGroup> {
    let mut file_languages: BTreeMap<String, Option<String>> = BTreeMap::new();

    for node in &graph.nodes {
        if node.file.is_empty() {
            continue;
        }
        if node.kind == UcmNodeKind::File {
            file_languages.insert(node.file.clone(), graph_language(&node.language));
        }
    }
    for node in &graph.nodes {
        if node.file.is_empty() {
            continue;
        }
        let language = graph_language(&node.language);
        match file_languages.entry(node.file.clone()) {
            Entry::Vacant(entry) => {
                entry.insert(language);
            }
            Entry::Occupied(mut entry) => {
                if entry.get().is_none() && language.is_some() {
                    *entry.get_mut() = language;
                }
            }
        }
    }

    let mut files: BTreeMap<(String, Option<String>), GroupCounts> = BTreeMap::new();
    for (file, language) in &file_languages {
        files
            .entry((module_key(file), language.clone()))
            .or_default()
            .files += 1;
    }
    for node in graph.nodes.iter().filter(|node| is_symbol(node)) {
        if node.file.is_empty() {
            continue;
        }
        let Some(language) = file_languages.get(&node.file) else {
            continue;
        };
        files
            .entry((module_key(&node.file), language.clone()))
            .or_default()
            .nodes += 1;
    }

    files
        .into_iter()
        .map(|((key, language), counts)| ArchitectureGroup {
            key,
            language,
            nodes: counts.nodes,
            files: counts.files,
        })
        .collect()
}

/// Deterministic neighborhood used by search and AI context.
pub fn neighborhood(graph: &UcmGraph, target: &UcmNodeId) -> Option<Neighborhood> {
    let node = graph.node(target)?.clone();
    let mut imports = dependencies(graph, target);
    if node.kind != UcmNodeKind::File
        && let Some(file_node) = graph
            .nodes
            .iter()
            .find(|candidate| candidate.kind == UcmNodeKind::File && candidate.file == node.file)
    {
        merge_related(&mut imports, dependencies(graph, &file_node.id));
    }
    sort_related(&mut imports);
    Some(Neighborhood {
        node,
        callers: callers(graph, target),
        callees: callees(graph, target),
        imports,
        references: references(graph, target),
        types: type_references(graph, target),
    })
}

/// Compose the direct neighborhood, definition candidates and impact for one node.
pub fn symbol_context(graph: &UcmGraph, target: &UcmNodeId) -> Option<SymbolContext> {
    let Neighborhood {
        node,
        callers,
        callees,
        imports,
        references,
        types,
    } = neighborhood(graph, target)?;
    let definitions = find_definition(graph, &node.name, Some(&node.file));
    Some(SymbolContext {
        node,
        definitions,
        references,
        callers,
        callees,
        imports,
        types,
        dependencies: dependencies(graph, target),
        dependents: dependents(graph, target),
        impact: impact(graph, target),
    })
}

/// Case-insensitive substring search over symbol names and qualified names.
///
/// An empty query returns all symbols, providing a project-wide symbol outline.
pub fn search_symbols(graph: &UcmGraph, query: &str) -> Vec<UcmNode> {
    let needle = query.trim().to_lowercase();
    let mut nodes = graph
        .nodes
        .iter()
        .filter(|node| is_symbol(node))
        .filter(|node| {
            needle.is_empty()
                || node.name.to_lowercase().contains(&needle)
                || node
                    .qualified_name
                    .as_deref()
                    .is_some_and(|qualified| qualified.to_lowercase().contains(&needle))
        })
        .cloned()
        .collect::<Vec<_>>();
    nodes.sort_by(node_order);
    nodes
}

fn is_symbol(node: &UcmNode) -> bool {
    node.kind != UcmNodeKind::File
        && node.attributes.get("ucm.unresolved") != Some(&Value::Bool(true))
}

fn node_order(left: &UcmNode, right: &UcmNode) -> Ordering {
    left.file
        .cmp(&right.file)
        .then_with(|| left.start_line.cmp(&right.start_line))
        .then_with(|| left.start_column.cmp(&right.start_column))
        .then_with(|| left.end_line.cmp(&right.end_line))
        .then_with(|| left.end_column.cmp(&right.end_column))
        .then_with(|| left.name.cmp(&right.name))
        .then_with(|| left.id.cmp(&right.id))
}

fn sort_related(related: &mut [RelatedNode]) {
    related.sort_by(|left, right| {
        node_order(&left.node, &right.node)
            .then_with(|| edge_rank(right.edge.as_ref()).cmp(&edge_rank(left.edge.as_ref())))
            .then_with(|| edge_kind(left.edge.as_ref()).cmp(&edge_kind(right.edge.as_ref())))
    });
}

fn merge_related(existing: &mut Vec<RelatedNode>, incoming: Vec<RelatedNode>) {
    let mut by_node = existing
        .drain(..)
        .map(|related| (related.node.id.clone(), related))
        .collect::<BTreeMap<_, _>>();
    for related in incoming {
        match by_node.entry(related.node.id.clone()) {
            Entry::Vacant(entry) => {
                entry.insert(related);
            }
            Entry::Occupied(mut entry) => {
                if preferred_related(&related, entry.get()) {
                    entry.insert(related);
                }
            }
        }
    }
    existing.extend(by_node.into_values());
}

fn edge_rank(edge: Option<&UcmEdge>) -> u8 {
    edge.map_or(0, |edge| edge.confidence.rank())
}

fn edge_kind(edge: Option<&UcmEdge>) -> Option<UcmEdgeKind> {
    edge.map(|edge| edge.kind)
}

fn incoming(graph: &UcmGraph, target: &UcmNodeId, kinds: &[UcmEdgeKind]) -> Vec<RelatedNode> {
    if graph.node(target).is_none() {
        return Vec::new();
    }
    let mut related = graph
        .edges
        .iter()
        .filter(|edge| &edge.to == target && kinds.contains(&edge.kind))
        .filter_map(|edge| {
            graph.node(&edge.from).cloned().map(|node| RelatedNode {
                node,
                edge: Some(edge.clone()),
            })
        })
        .collect::<Vec<_>>();
    sort_related(&mut related);
    related
}

fn outgoing(graph: &UcmGraph, source: &UcmNodeId, kinds: &[UcmEdgeKind]) -> Vec<RelatedNode> {
    if graph.node(source).is_none() {
        return Vec::new();
    }
    let mut related = graph
        .edges
        .iter()
        .filter(|edge| &edge.from == source && kinds.contains(&edge.kind))
        .filter_map(|edge| {
            graph.node(&edge.to).cloned().map(|node| RelatedNode {
                node,
                edge: Some(edge.clone()),
            })
        })
        .collect::<Vec<_>>();
    sort_related(&mut related);
    related
}

fn type_references(graph: &UcmGraph, target: &UcmNodeId) -> Vec<RelatedNode> {
    if graph.node(target).is_none() {
        return Vec::new();
    }
    let mut by_target: BTreeMap<UcmNodeId, RelatedNode> = BTreeMap::new();
    for edge in graph.edges.iter().filter(|edge| {
        &edge.from == target
            && matches!(
                edge.kind,
                UcmEdgeKind::References | UcmEdgeKind::Extends | UcmEdgeKind::Implements
            )
    }) {
        let Some(node) = graph.node(&edge.to) else {
            continue;
        };
        if node.kind != UcmNodeKind::Type {
            continue;
        }
        let candidate = RelatedNode {
            node: node.clone(),
            edge: Some(edge.clone()),
        };
        match by_target.entry(edge.to.clone()) {
            Entry::Vacant(entry) => {
                entry.insert(candidate);
            }
            Entry::Occupied(mut entry) => {
                if preferred_related(&candidate, entry.get()) {
                    entry.insert(candidate);
                }
            }
        }
    }
    let mut related = by_target.into_values().collect::<Vec<_>>();
    sort_related(&mut related);
    related
}

fn preferred_related(candidate: &RelatedNode, existing: &RelatedNode) -> bool {
    edge_rank(candidate.edge.as_ref()) > edge_rank(existing.edge.as_ref())
        || (edge_rank(candidate.edge.as_ref()) == edge_rank(existing.edge.as_ref())
            && edge_kind(candidate.edge.as_ref()) < edge_kind(existing.edge.as_ref()))
}

fn is_impact_edge(kind: UcmEdgeKind) -> bool {
    matches!(
        kind,
        UcmEdgeKind::Calls
            | UcmEdgeKind::References
            | UcmEdgeKind::ConfigReference
            | UcmEdgeKind::Imports
            | UcmEdgeKind::Contains
    )
}

fn graph_language(language: &str) -> Option<String> {
    let language = language.trim();
    if language.is_empty() || language == "text" {
        None
    } else {
        Some(language.to_owned())
    }
}

fn module_key(file: &str) -> String {
    file.split_once('/')
        .map_or_else(|| ".".to_owned(), |(first, _)| first.to_owned())
}

#[derive(Default)]
struct GroupCounts {
    nodes: usize,
    files: usize,
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        UcmConfidence, UcmEdge, UcmEdgeKind, UcmGraph, UcmNode, UcmNodeId, UcmNodeKind, UcmOrigin,
    };
    use serde_json::Value;
    use std::collections::BTreeMap;

    #[allow(clippy::too_many_arguments)]
    fn node(
        id: &str,
        kind: UcmNodeKind,
        name: &str,
        file: &str,
        line: u32,
        language: &str,
        confidence: UcmConfidence,
        origin: UcmOrigin,
    ) -> UcmNode {
        UcmNode {
            id: UcmNodeId(id.to_owned()),
            kind,
            name: name.to_owned(),
            qualified_name: None,
            file: file.to_owned(),
            start_line: line,
            start_column: 1,
            end_line: line,
            end_column: 2,
            language: language.to_owned(),
            origin,
            confidence,
            attributes: BTreeMap::new(),
        }
    }

    fn symbol(id: &str, kind: UcmNodeKind, name: &str, file: &str, line: u32) -> UcmNode {
        node(
            id,
            kind,
            name,
            file,
            line,
            "typescript",
            UcmConfidence::Syntactic,
            UcmOrigin::Grammar,
        )
    }

    fn file_node(file: &str, language: &str) -> UcmNode {
        node(
            &format!("file:{file}"),
            UcmNodeKind::File,
            file,
            file,
            1,
            language,
            UcmConfidence::Syntactic,
            UcmOrigin::Text,
        )
    }

    fn unresolved(mut node: UcmNode) -> UcmNode {
        node.attributes
            .insert("ucm.unresolved".to_owned(), Value::Bool(true));
        node
    }

    fn edge(from: &str, to: &str, kind: UcmEdgeKind, confidence: UcmConfidence) -> UcmEdge {
        UcmEdge {
            from: UcmNodeId(from.to_owned()),
            to: UcmNodeId(to.to_owned()),
            kind,
            origin: UcmOrigin::Grammar,
            confidence,
            attributes: BTreeMap::new(),
        }
    }

    fn id(value: &str) -> UcmNodeId {
        UcmNodeId(value.to_owned())
    }

    fn names(nodes: &[UcmNode]) -> Vec<&str> {
        nodes.iter().map(|node| node.name.as_str()).collect()
    }

    fn related_names(nodes: &[RelatedNode]) -> Vec<&str> {
        nodes
            .iter()
            .map(|related| related.node.name.as_str())
            .collect()
    }

    #[test]
    fn outline_orders_symbols_and_omits_file_and_unresolved_nodes() {
        let graph = UcmGraph {
            nodes: vec![
                file_node("src/a.ts", "typescript"),
                symbol("fn:zeta", UcmNodeKind::Function, "zeta", "src/a.ts", 10),
                symbol("class:alpha", UcmNodeKind::Type, "Alpha", "src/a.ts", 1),
                symbol("fn:beta", UcmNodeKind::Function, "beta", "src/a.ts", 2),
                unresolved(symbol(
                    "other:missing",
                    UcmNodeKind::Other,
                    "missing",
                    "src/a.ts",
                    3,
                )),
                symbol(
                    "fn:elsewhere",
                    UcmNodeKind::Function,
                    "elsewhere",
                    "src/b.ts",
                    1,
                ),
            ],
            edges: Vec::new(),
        };

        assert_eq!(
            names(&outline(&graph, "src/a.ts")),
            ["Alpha", "beta", "zeta"]
        );
        assert!(outline(&graph, "src/missing.ts").is_empty());
    }

    #[test]
    fn find_definition_keeps_providers_and_orders_by_confidence_then_same_file() {
        let mut resolved = symbol(
            "fn:load-resolved",
            UcmNodeKind::Function,
            "load",
            "src/b.ts",
            1,
        );
        resolved.confidence = UcmConfidence::Resolved;
        resolved.origin = UcmOrigin::Lsp;
        let syntactic_a = symbol("fn:load-a", UcmNodeKind::Function, "load", "src/a.ts", 2);
        let syntactic_c = symbol("fn:load-c", UcmNodeKind::Function, "load", "src/c.ts", 1);
        let mut heuristic = symbol(
            "fn:load-heuristic",
            UcmNodeKind::Function,
            "load",
            "src/b.ts",
            5,
        );
        heuristic.confidence = UcmConfidence::Heuristic;
        let file_named_load = node(
            "file:load",
            UcmNodeKind::File,
            "load",
            "src/z.ts",
            1,
            "text",
            UcmConfidence::Syntactic,
            UcmOrigin::Text,
        );
        let unresolved_load = unresolved(symbol(
            "other:load-unresolved",
            UcmNodeKind::Function,
            "load",
            "src/a.ts",
            9,
        ));
        let graph = UcmGraph {
            nodes: vec![
                resolved,
                syntactic_a,
                syntactic_c,
                heuristic,
                file_named_load,
                unresolved_load,
            ],
            edges: Vec::new(),
        };

        assert_eq!(
            names(&find_definition(&graph, "load", None)),
            ["load", "load", "load", "load"]
        );
        let all = find_definition(&graph, "load", None);
        let all_ids: Vec<_> = all.iter().map(|node| node.id.0.as_str()).collect();
        assert_eq!(
            all_ids,
            [
                "fn:load-resolved",
                "fn:load-a",
                "fn:load-c",
                "fn:load-heuristic"
            ]
        );

        let from_c_nodes = find_definition(&graph, "load", Some("src/c.ts"));
        let from_c: Vec<_> = from_c_nodes.iter().map(|node| node.id.0.as_str()).collect();
        assert_eq!(
            from_c,
            [
                "fn:load-resolved",
                "fn:load-c",
                "fn:load-a",
                "fn:load-heuristic"
            ]
        );
        assert!(find_definition(&graph, "nope", None).is_empty());
    }

    #[test]
    fn references_and_callers_follow_their_edge_kinds_and_missing_targets_are_empty() {
        let graph = UcmGraph {
            nodes: vec![
                symbol("fn:target", UcmNodeKind::Function, "target", "src/b.ts", 5),
                symbol("fn:caller", UcmNodeKind::Function, "caller", "src/a.ts", 2),
                symbol(
                    "fn:referrer",
                    UcmNodeKind::Function,
                    "referrer",
                    "src/c.ts",
                    8,
                ),
                symbol(
                    "fn:config-referrer",
                    UcmNodeKind::Function,
                    "cfg",
                    "src/d.ts",
                    1,
                ),
                symbol("fn:importer", UcmNodeKind::Function, "imp", "src/e.ts", 1),
            ],
            edges: vec![
                edge(
                    "fn:caller",
                    "fn:target",
                    UcmEdgeKind::Calls,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:caller",
                    "fn:target",
                    UcmEdgeKind::References,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:referrer",
                    "fn:target",
                    UcmEdgeKind::References,
                    UcmConfidence::Heuristic,
                ),
                edge(
                    "fn:config-referrer",
                    "fn:target",
                    UcmEdgeKind::ConfigReference,
                    UcmConfidence::Heuristic,
                ),
                edge(
                    "fn:importer",
                    "fn:target",
                    UcmEdgeKind::Imports,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:caller",
                    "fn:missing-target",
                    UcmEdgeKind::References,
                    UcmConfidence::Syntactic,
                ),
            ],
        };

        let target = id("fn:target");
        let found_references = references(&graph, &target);
        assert_eq!(
            related_names(&found_references),
            ["caller", "referrer", "cfg"]
        );
        assert!(
            found_references
                .iter()
                .all(|related| related.edge.is_some())
        );
        assert_eq!(
            found_references[0].edge.as_ref().unwrap().kind,
            UcmEdgeKind::References
        );
        assert_eq!(
            found_references[2].edge.as_ref().unwrap().kind,
            UcmEdgeKind::ConfigReference
        );
        assert_eq!(related_names(&callers(&graph, &target)), ["caller"]);

        let missing = id("fn:missing-target");
        assert!(references(&graph, &missing).is_empty());
        assert!(callers(&graph, &missing).is_empty());
    }

    #[test]
    fn callees_and_imports_are_direct_and_ordered() {
        let graph = UcmGraph {
            nodes: vec![
                symbol("fn:source", UcmNodeKind::Function, "source", "src/a.ts", 1),
                symbol(
                    "fn:callee-b",
                    UcmNodeKind::Function,
                    "calleeB",
                    "src/c.ts",
                    1,
                ),
                symbol(
                    "fn:callee-a",
                    UcmNodeKind::Function,
                    "calleeA",
                    "src/b.ts",
                    1,
                ),
                node(
                    "module:api",
                    UcmNodeKind::Module,
                    "./api",
                    "src/a.ts",
                    1,
                    "typescript",
                    UcmConfidence::Syntactic,
                    UcmOrigin::Grammar,
                ),
                symbol("fn:other", UcmNodeKind::Function, "other", "src/d.ts", 1),
            ],
            edges: vec![
                edge(
                    "fn:source",
                    "fn:callee-b",
                    UcmEdgeKind::Calls,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:source",
                    "fn:callee-a",
                    UcmEdgeKind::Calls,
                    UcmConfidence::Heuristic,
                ),
                edge(
                    "fn:source",
                    "fn:callee-a",
                    UcmEdgeKind::References,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:source",
                    "module:api",
                    UcmEdgeKind::Imports,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:other",
                    "module:api",
                    UcmEdgeKind::Imports,
                    UcmConfidence::Syntactic,
                ),
            ],
        };

        let source = id("fn:source");
        assert_eq!(
            related_names(&callees(&graph, &source)),
            ["calleeA", "calleeB"]
        );
        assert_eq!(related_names(&dependencies(&graph, &source)), ["./api"]);
        let module = id("module:api");
        assert_eq!(
            related_names(&dependents(&graph, &module)),
            ["source", "other"]
        );
        assert!(callees(&graph, &id("fn:nope")).is_empty());
        assert!(dependencies(&graph, &id("fn:nope")).is_empty());
        assert!(dependents(&graph, &id("module:nope")).is_empty());
    }

    #[test]
    fn impact_is_cycle_safe_and_excludes_the_target() {
        let graph = UcmGraph {
            nodes: vec![
                symbol("fn:a", UcmNodeKind::Function, "a", "src/a.ts", 1),
                symbol("fn:b", UcmNodeKind::Function, "b", "src/b.ts", 1),
                symbol("fn:c", UcmNodeKind::Function, "c", "src/c.ts", 1),
                symbol("fn:d", UcmNodeKind::Function, "d", "src/d.ts", 1),
                symbol("class:t", UcmNodeKind::Type, "T", "src/e.ts", 1),
                symbol("fn:x", UcmNodeKind::Function, "x", "src/f.ts", 1),
                symbol(
                    "fn:unrelated",
                    UcmNodeKind::Function,
                    "unrelated",
                    "src/g.ts",
                    1,
                ),
                symbol("fn:config", UcmNodeKind::Function, "cfg", "src/h.ts", 1),
            ],
            edges: vec![
                edge("fn:a", "fn:b", UcmEdgeKind::Calls, UcmConfidence::Syntactic),
                edge("fn:b", "fn:c", UcmEdgeKind::Calls, UcmConfidence::Syntactic),
                edge("fn:c", "fn:a", UcmEdgeKind::Calls, UcmConfidence::Syntactic),
                edge(
                    "fn:d",
                    "fn:a",
                    UcmEdgeKind::References,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "class:t",
                    "fn:a",
                    UcmEdgeKind::Contains,
                    UcmConfidence::Syntactic,
                ),
                edge("fn:x", "fn:d", UcmEdgeKind::Calls, UcmConfidence::Syntactic),
                edge(
                    "fn:config",
                    "fn:a",
                    UcmEdgeKind::ConfigReference,
                    UcmConfidence::Syntactic,
                ),
            ],
        };

        assert_eq!(
            names(&impact(&graph, &id("fn:a"))),
            ["b", "c", "d", "T", "x", "cfg"]
        );
        assert!(impact(&graph, &id("fn:missing")).is_empty());
    }

    #[test]
    fn impact_of_a_file_seeds_its_symbols() {
        let file = file_node("src/a.ts", "typescript");
        let graph = UcmGraph {
            nodes: vec![
                file.clone(),
                symbol("fn:a", UcmNodeKind::Function, "a", "src/a.ts", 2),
                symbol("fn:b", UcmNodeKind::Function, "b", "src/a.ts", 3),
                symbol(
                    "fn:caller",
                    UcmNodeKind::Function,
                    "caller",
                    "src/caller.ts",
                    1,
                ),
            ],
            edges: vec![
                edge(
                    "fn:caller",
                    "fn:a",
                    UcmEdgeKind::Calls,
                    UcmConfidence::Syntactic,
                ),
                edge("fn:a", "fn:b", UcmEdgeKind::Calls, UcmConfidence::Syntactic),
            ],
        };

        assert_eq!(names(&impact(&graph, &id("file:src/a.ts"))), ["caller"]);
    }

    #[test]
    fn architecture_groups_by_top_level_module_and_language() {
        let graph = UcmGraph {
            nodes: vec![
                file_node("web/src/a.ts", "typescript"),
                file_node("web/src/b.ts", "typescript"),
                file_node("web/src/c.js", "javascript"),
                file_node("server/OrderController.java", "java"),
                file_node("server/order_service.py", "python"),
                file_node("config/app.yaml", "yaml"),
                file_node("docs/README.md", "markdown"),
                file_node("notes/unknown.notes", "text"),
                file_node("README.md", "markdown"),
                symbol("fn:web-a", UcmNodeKind::Function, "webA", "web/src/a.ts", 2),
                symbol("fn:web-b", UcmNodeKind::Type, "WebB", "web/src/b.ts", 2),
                symbol("fn:web-c", UcmNodeKind::Function, "webC", "web/src/c.js", 2),
                symbol(
                    "fn:java",
                    UcmNodeKind::Function,
                    "load",
                    "server/OrderController.java",
                    2,
                ),
                symbol(
                    "fn:python",
                    UcmNodeKind::Function,
                    "load",
                    "server/order_service.py",
                    2,
                ),
                node(
                    "config:app",
                    UcmNodeKind::ConfigEntity,
                    "app",
                    "config/app.yaml",
                    1,
                    "yaml",
                    UcmConfidence::Syntactic,
                    UcmOrigin::Grammar,
                ),
                node(
                    "doc:layout",
                    UcmNodeKind::DocSection,
                    "Layout",
                    "docs/README.md",
                    1,
                    "markdown",
                    UcmConfidence::Syntactic,
                    UcmOrigin::Grammar,
                ),
                node(
                    "doc:root",
                    UcmNodeKind::DocSection,
                    "Readme",
                    "README.md",
                    1,
                    "markdown",
                    UcmConfidence::Syntactic,
                    UcmOrigin::Grammar,
                ),
                node(
                    "fn:task",
                    UcmNodeKind::Function,
                    "task",
                    "tools/task.rs",
                    1,
                    "rust",
                    UcmConfidence::Syntactic,
                    UcmOrigin::Grammar,
                ),
                unresolved(symbol(
                    "other:missing",
                    UcmNodeKind::Other,
                    "missing",
                    "web/src/a.ts",
                    3,
                )),
            ],
            edges: Vec::new(),
        };

        assert_eq!(
            architecture(&graph),
            vec![
                ArchitectureGroup {
                    key: ".".to_owned(),
                    language: Some("markdown".to_owned()),
                    nodes: 1,
                    files: 1,
                },
                ArchitectureGroup {
                    key: "config".to_owned(),
                    language: Some("yaml".to_owned()),
                    nodes: 1,
                    files: 1,
                },
                ArchitectureGroup {
                    key: "docs".to_owned(),
                    language: Some("markdown".to_owned()),
                    nodes: 1,
                    files: 1,
                },
                ArchitectureGroup {
                    key: "notes".to_owned(),
                    language: None,
                    nodes: 0,
                    files: 1,
                },
                ArchitectureGroup {
                    key: "server".to_owned(),
                    language: Some("java".to_owned()),
                    nodes: 1,
                    files: 1,
                },
                ArchitectureGroup {
                    key: "server".to_owned(),
                    language: Some("python".to_owned()),
                    nodes: 1,
                    files: 1,
                },
                ArchitectureGroup {
                    key: "tools".to_owned(),
                    language: Some("rust".to_owned()),
                    nodes: 1,
                    files: 1,
                },
                ArchitectureGroup {
                    key: "web".to_owned(),
                    language: Some("javascript".to_owned()),
                    nodes: 1,
                    files: 1,
                },
                ArchitectureGroup {
                    key: "web".to_owned(),
                    language: Some("typescript".to_owned()),
                    nodes: 2,
                    files: 2,
                },
            ]
        );
    }

    #[test]
    fn search_symbols_is_case_insensitive_and_includes_qualified_names() {
        let mut send = node(
            "fn:send",
            UcmNodeKind::Function,
            "send",
            "src/c.ts",
            1,
            "typescript",
            UcmConfidence::Syntactic,
            UcmOrigin::Grammar,
        );
        send.qualified_name = Some("Client.send".to_owned());
        let graph = UcmGraph {
            nodes: vec![
                symbol(
                    "fn:load-order",
                    UcmNodeKind::Function,
                    "loadOrder",
                    "src/b.ts",
                    5,
                ),
                symbol(
                    "class:load-config",
                    UcmNodeKind::Type,
                    "LoadConfig",
                    "src/a.ts",
                    2,
                ),
                send,
                unresolved(symbol(
                    "other:load-hidden",
                    UcmNodeKind::Function,
                    "loadHidden",
                    "src/a.ts",
                    9,
                )),
                symbol(
                    "fn:unrelated",
                    UcmNodeKind::Function,
                    "unrelated",
                    "src/a.ts",
                    10,
                ),
                file_node("src/a.ts", "typescript"),
            ],
            edges: Vec::new(),
        };

        assert_eq!(
            names(&search_symbols(&graph, "LOAD")),
            ["LoadConfig", "loadOrder"]
        );
        assert_eq!(names(&search_symbols(&graph, "client")), ["send"]);
        assert_eq!(
            names(&search_symbols(&graph, "")),
            ["LoadConfig", "unrelated", "loadOrder", "send"]
        );
        assert!(search_symbols(&graph, "zzz").is_empty());
    }

    #[test]
    fn neighborhood_composes_direct_relationships() {
        let graph = UcmGraph {
            nodes: vec![
                symbol("fn:target", UcmNodeKind::Function, "target", "src/t.ts", 2),
                symbol(
                    "fn:caller-a",
                    UcmNodeKind::Function,
                    "callerA",
                    "src/a.ts",
                    2,
                ),
                symbol(
                    "fn:caller-b",
                    UcmNodeKind::Function,
                    "callerB",
                    "src/b.ts",
                    1,
                ),
                symbol("fn:callee", UcmNodeKind::Function, "callee", "src/c.ts", 1),
                symbol(
                    "fn:referrer",
                    UcmNodeKind::Function,
                    "referrer",
                    "src/r.ts",
                    1,
                ),
                symbol("fn:config", UcmNodeKind::Function, "cfg", "src/s.ts", 1),
                symbol(
                    "class:client",
                    UcmNodeKind::Type,
                    "Client",
                    "src/types.ts",
                    2,
                ),
                symbol("class:base", UcmNodeKind::Type, "Base", "src/types.ts", 1),
                symbol("class:iface", UcmNodeKind::Type, "Iface", "src/types.ts", 3),
                node(
                    "module:api",
                    UcmNodeKind::Module,
                    "./api",
                    "src/t.ts",
                    1,
                    "typescript",
                    UcmConfidence::Syntactic,
                    UcmOrigin::Grammar,
                ),
                file_node("src/t.ts", "typescript"),
            ],
            edges: vec![
                edge(
                    "fn:caller-a",
                    "fn:target",
                    UcmEdgeKind::Calls,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:caller-b",
                    "fn:target",
                    UcmEdgeKind::Calls,
                    UcmConfidence::Heuristic,
                ),
                edge(
                    "fn:target",
                    "fn:callee",
                    UcmEdgeKind::Calls,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:target",
                    "module:api",
                    UcmEdgeKind::Imports,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:referrer",
                    "fn:target",
                    UcmEdgeKind::References,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:config",
                    "fn:target",
                    UcmEdgeKind::ConfigReference,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:target",
                    "class:client",
                    UcmEdgeKind::References,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:target",
                    "class:base",
                    UcmEdgeKind::Extends,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:target",
                    "class:base",
                    UcmEdgeKind::References,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:target",
                    "class:iface",
                    UcmEdgeKind::Implements,
                    UcmConfidence::Syntactic,
                ),
            ],
        };

        let found = neighborhood(&graph, &id("fn:target")).unwrap();
        assert_eq!(found.node.id, id("fn:target"));
        assert_eq!(related_names(&found.callers), ["callerA", "callerB"]);
        assert_eq!(related_names(&found.callees), ["callee"]);
        assert_eq!(related_names(&found.imports), ["./api"]);
        assert_eq!(related_names(&found.references), ["referrer", "cfg"]);
        assert_eq!(related_names(&found.types), ["Base", "Client", "Iface"]);
        assert!(found.callers.iter().all(|related| related.edge.is_some()));
        assert!(found.types.iter().all(|related| related.edge.is_some()));
        assert!(neighborhood(&graph, &id("fn:missing")).is_none());
    }
    #[test]
    fn symbol_context_composes_definitions_relationships_and_impact() {
        let graph = UcmGraph {
            nodes: vec![
                file_node("src/t.ts", "typescript"),
                symbol("fn:target", UcmNodeKind::Function, "target", "src/t.ts", 2),
                node(
                    "fn:other-target",
                    UcmNodeKind::Function,
                    "target",
                    "src/other.ts",
                    1,
                    "typescript",
                    UcmConfidence::Resolved,
                    UcmOrigin::Lsp,
                ),
                symbol("fn:caller", UcmNodeKind::Function, "caller", "src/a.ts", 1),
                symbol("fn:callee", UcmNodeKind::Function, "callee", "src/c.ts", 1),
                symbol(
                    "fn:referrer",
                    UcmNodeKind::Function,
                    "referrer",
                    "src/r.ts",
                    1,
                ),
                symbol(
                    "fn:dependent",
                    UcmNodeKind::Function,
                    "dependent",
                    "src/d.ts",
                    1,
                ),
                symbol(
                    "class:client",
                    UcmNodeKind::Type,
                    "Client",
                    "src/types.ts",
                    1,
                ),
                node(
                    "module:api",
                    UcmNodeKind::Module,
                    "./api",
                    "src/t.ts",
                    1,
                    "typescript",
                    UcmConfidence::Syntactic,
                    UcmOrigin::Grammar,
                ),
            ],
            edges: vec![
                edge(
                    "fn:caller",
                    "fn:target",
                    UcmEdgeKind::Calls,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:target",
                    "fn:callee",
                    UcmEdgeKind::Calls,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:referrer",
                    "fn:target",
                    UcmEdgeKind::References,
                    UcmConfidence::Heuristic,
                ),
                edge(
                    "fn:dependent",
                    "fn:target",
                    UcmEdgeKind::Imports,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:target",
                    "module:api",
                    UcmEdgeKind::Imports,
                    UcmConfidence::Syntactic,
                ),
                edge(
                    "fn:target",
                    "class:client",
                    UcmEdgeKind::References,
                    UcmConfidence::Syntactic,
                ),
            ],
        };

        let context = symbol_context(&graph, &id("fn:target")).expect("target context");
        assert_eq!(context.node.id, id("fn:target"));
        assert_eq!(
            context
                .definitions
                .iter()
                .map(|node| node.id.0.as_str())
                .collect::<Vec<_>>(),
            vec!["fn:other-target", "fn:target"]
        );
        assert_eq!(context.definitions[0].confidence, UcmConfidence::Resolved);
        assert_eq!(related_names(&context.callers), ["caller"]);
        assert_eq!(related_names(&context.callees), ["callee"]);
        assert_eq!(related_names(&context.references), ["referrer"]);
        assert_eq!(related_names(&context.imports), ["./api"]);
        assert_eq!(related_names(&context.types), ["Client"]);
        assert_eq!(related_names(&context.dependencies), ["./api"]);
        assert_eq!(related_names(&context.dependents), ["dependent"]);
        assert_eq!(names(&context.impact), ["caller", "dependent", "referrer"]);
        assert!(context.callers.iter().all(|related| related.edge.is_some()));
        assert!(context.types.iter().all(|related| related.edge.is_some()));
        assert!(symbol_context(&graph, &id("fn:missing")).is_none());

        let encoded = serde_json::to_value(&context).unwrap();
        for key in [
            "node",
            "definitions",
            "references",
            "callers",
            "callees",
            "imports",
            "types",
            "dependencies",
            "dependents",
            "impact",
        ] {
            assert!(encoded.get(key).is_some(), "missing context field {key}");
        }
        for key in [
            "id",
            "kind",
            "name",
            "qualifiedName",
            "file",
            "startLine",
            "startColumn",
            "endLine",
            "endColumn",
            "language",
            "origin",
            "confidence",
            "attributes",
        ] {
            assert!(
                encoded["node"].get(key).is_some(),
                "missing node field {key}"
            );
        }
        let caller = &encoded["callers"][0];
        for key in ["node", "edge"] {
            assert!(caller.get(key).is_some(), "missing related field {key}");
        }
        for key in ["from", "to", "kind", "origin", "confidence", "attributes"] {
            assert!(
                caller["edge"].get(key).is_some(),
                "missing edge field {key}"
            );
        }
        assert_eq!(encoded["node"]["kind"], "function");
        assert_eq!(encoded["node"]["origin"], "grammar");
        assert_eq!(encoded["node"]["confidence"], "syntactic");
        assert_eq!(encoded["callers"][0]["edge"]["kind"], "calls");
    }

    #[test]
    fn enclosing_node_prefers_inner_span_and_resolved_fact() {
        let mut file = file_node("src/app.ts", "typescript");
        file.start_line = 1;
        file.end_line = 200;
        let mut outer = symbol("fn:outer", UcmNodeKind::Function, "outer", "src/app.ts", 10);
        outer.end_line = 120;
        let mut inner_grammar = symbol(
            "fn:inner-grammar",
            UcmNodeKind::Function,
            "inner",
            "src/app.ts",
            40,
        );
        inner_grammar.end_line = 60;
        inner_grammar.origin = UcmOrigin::Grammar;
        inner_grammar.confidence = UcmConfidence::Syntactic;
        let mut inner_lsp = inner_grammar.clone();
        inner_lsp.id = UcmNodeId("fn:inner-lsp".into());
        inner_lsp.origin = UcmOrigin::Lsp;
        inner_lsp.confidence = UcmConfidence::Resolved;
        let graph = UcmGraph {
            nodes: vec![file, outer, inner_grammar, inner_lsp],
            edges: vec![],
        };
        let found = enclosing_node(&graph, "src/app.ts", 50).unwrap();
        assert_eq!(found.id.0, "fn:inner-lsp");
        let outer_found = enclosing_node(&graph, "src/app.ts", 15).unwrap();
        assert_eq!(outer_found.id.0, "fn:outer");
        assert!(enclosing_node(&graph, "src/app.ts", 500).is_none());
        assert!(enclosing_node(&graph, "other.ts", 50).is_none());
    }
}
