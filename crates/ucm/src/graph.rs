use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub type UcmAttributes = BTreeMap<String, Value>;
const CONFLICTS_KEY: &str = "ucm.conflicts";

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UcmNodeId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UcmNodeKind {
    File,
    Module,
    Namespace,
    Type,
    Function,
    Method,
    Field,
    DocSection,
    ConfigEntity,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UcmEdgeKind {
    Contains,
    Defines,
    Imports,
    References,
    Calls,
    Extends,
    Implements,
    Documents,
    ConfigReference,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UcmOrigin {
    Grammar,
    Lsp,
    Text,
    Enrichment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UcmConfidence {
    Resolved,
    Syntactic,
    Heuristic,
}

impl UcmConfidence {
    pub fn rank(self) -> u8 {
        match self {
            Self::Resolved => 2,
            Self::Syntactic => 1,
            Self::Heuristic => 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UcmNode {
    pub id: UcmNodeId,
    pub kind: UcmNodeKind,
    pub name: String,
    pub qualified_name: Option<String>,
    pub file: String,
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
    pub language: String,
    pub origin: UcmOrigin,
    pub confidence: UcmConfidence,
    #[serde(default)]
    pub attributes: UcmAttributes,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UcmEdge {
    pub from: UcmNodeId,
    pub to: UcmNodeId,
    pub kind: UcmEdgeKind,
    pub origin: UcmOrigin,
    pub confidence: UcmConfidence,
    #[serde(default)]
    pub attributes: UcmAttributes,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UcmGraph {
    pub nodes: Vec<UcmNode>,
    pub edges: Vec<UcmEdge>,
}

impl UcmGraph {
    pub fn insert_node(&mut self, mut node: UcmNode) {
        let Some(position) = self
            .nodes
            .iter()
            .position(|existing| existing.id == node.id)
        else {
            self.nodes.push(node);
            return;
        };

        if node.confidence.rank() > self.nodes[position].confidence.rank() {
            let mut old = std::mem::replace(&mut self.nodes[position], node);
            let old_conflicts = take_conflicts(&mut old.attributes);
            let old_fact = fact_entry(old.origin, old.confidence, old.attributes);
            let mut conflicts = take_conflicts(&mut self.nodes[position].attributes);
            conflicts.extend(old_conflicts);
            conflicts.push(old_fact);
            set_conflicts(&mut self.nodes[position].attributes, conflicts);
        } else {
            let mut conflict = take_conflicts(&mut node.attributes);
            conflict.push(fact_entry(node.origin, node.confidence, node.attributes));
            append_conflicts(&mut self.nodes[position].attributes, conflict);
        }
    }

    pub fn insert_edge(&mut self, mut edge: UcmEdge) {
        let Some(position) = self.edges.iter().position(|existing| {
            existing.from == edge.from && existing.to == edge.to && existing.kind == edge.kind
        }) else {
            self.edges.push(edge);
            return;
        };

        if edge.confidence.rank() > self.edges[position].confidence.rank() {
            let mut old = std::mem::replace(&mut self.edges[position], edge);
            let old_conflicts = take_conflicts(&mut old.attributes);
            let old_fact = fact_entry(old.origin, old.confidence, old.attributes);
            let mut conflicts = take_conflicts(&mut self.edges[position].attributes);
            conflicts.extend(old_conflicts);
            conflicts.push(old_fact);
            set_conflicts(&mut self.edges[position].attributes, conflicts);
        } else {
            let mut conflict = take_conflicts(&mut edge.attributes);
            conflict.push(fact_entry(edge.origin, edge.confidence, edge.attributes));
            append_conflicts(&mut self.edges[position].attributes, conflict);
        }
    }

    pub fn merge(&mut self, other: UcmGraph) {
        for node in other.nodes {
            self.insert_node(node);
        }
        for edge in other.edges {
            self.insert_edge(edge);
        }
    }

    pub fn normalize(&mut self) {
        self.nodes.sort_by(|left, right| left.id.cmp(&right.id));
        self.edges.sort_by(|left, right| {
            (&left.from, &left.to, left.kind).cmp(&(&right.from, &right.to, right.kind))
        });
    }

    pub fn node(&self, id: &UcmNodeId) -> Option<&UcmNode> {
        self.nodes.iter().find(|node| &node.id == id)
    }
}

fn fact_entry(
    origin: UcmOrigin,
    confidence: UcmConfidence,
    mut attributes: UcmAttributes,
) -> Value {
    attributes.remove(CONFLICTS_KEY);
    serde_json::json!({
        "origin": origin,
        "confidence": confidence,
        "attributes": attributes,
    })
}

fn take_conflicts(attributes: &mut UcmAttributes) -> Vec<Value> {
    attributes
        .remove(CONFLICTS_KEY)
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
}

fn append_conflicts(attributes: &mut UcmAttributes, conflicts: Vec<Value>) {
    let mut all = take_conflicts(attributes);
    all.extend(conflicts);
    set_conflicts(attributes, all);
}

fn set_conflicts(attributes: &mut UcmAttributes, conflicts: Vec<Value>) {
    if !conflicts.is_empty() {
        attributes.insert(CONFLICTS_KEY.to_owned(), Value::Array(conflicts));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn node(
        id: &str,
        name: &str,
        confidence: UcmConfidence,
        origin: UcmOrigin,
        attributes: UcmAttributes,
    ) -> UcmNode {
        UcmNode {
            id: UcmNodeId(id.to_owned()),
            kind: UcmNodeKind::Function,
            name: name.to_owned(),
            qualified_name: None,
            file: "src/lib.rs".to_owned(),
            start_line: 1,
            start_column: 1,
            end_line: 1,
            end_column: 2,
            language: "rust".to_owned(),
            origin,
            confidence,
            attributes,
        }
    }

    fn edge(
        from: &str,
        to: &str,
        kind: UcmEdgeKind,
        confidence: UcmConfidence,
        origin: UcmOrigin,
        attributes: UcmAttributes,
    ) -> UcmEdge {
        UcmEdge {
            from: UcmNodeId(from.to_owned()),
            to: UcmNodeId(to.to_owned()),
            kind,
            origin,
            confidence,
            attributes,
        }
    }

    fn conflicts(node: &UcmNode) -> &[Value] {
        node.attributes
            .get("ucm.conflicts")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn edge_conflicts(edge: &UcmEdge) -> &[Value] {
        edge.attributes
            .get("ucm.conflicts")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn attrs(provider: &str) -> UcmAttributes {
        [("provider.id".to_owned(), json!(provider))].into()
    }

    #[test]
    fn expanded_kinds_serialize_as_snake_case() {
        assert_eq!(
            serde_json::to_string(&UcmNodeKind::Namespace).unwrap(),
            "\"namespace\""
        );
        assert_eq!(
            serde_json::to_string(&UcmEdgeKind::ConfigReference).unwrap(),
            "\"config_reference\""
        );
        assert_eq!(
            serde_json::to_string(&UcmEdgeKind::Implements).unwrap(),
            "\"implements\""
        );
    }

    #[test]
    fn higher_confidence_node_replaces_fields_and_retains_loser() {
        let mut graph = UcmGraph::default();
        graph.insert_node(node(
            "symbol:x",
            "low",
            UcmConfidence::Heuristic,
            UcmOrigin::Grammar,
            attrs("grammar"),
        ));
        graph.insert_node(node(
            "symbol:x",
            "high",
            UcmConfidence::Resolved,
            UcmOrigin::Lsp,
            attrs("lsp"),
        ));

        assert_eq!(graph.nodes.len(), 1);
        let winner = &graph.nodes[0];
        assert_eq!(winner.name, "high");
        assert_eq!(winner.origin, UcmOrigin::Lsp);
        assert_eq!(winner.confidence, UcmConfidence::Resolved);
        assert_eq!(winner.attributes["provider.id"], "lsp");
        let conflicts = conflicts(winner);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0]["origin"], "grammar");
        assert_eq!(conflicts[0]["confidence"], "heuristic");
        assert_eq!(conflicts[0]["attributes"]["provider.id"], "grammar");
        assert!(conflicts[0]["attributes"].get("ucm.conflicts").is_none());
    }

    #[test]
    fn lower_and_equal_confidence_duplicates_keep_the_first_fact() {
        let mut graph = UcmGraph::default();
        graph.insert_node(node(
            "symbol:x",
            "winner",
            UcmConfidence::Resolved,
            UcmOrigin::Lsp,
            attrs("lsp"),
        ));
        graph.insert_node(node(
            "symbol:x",
            "equal",
            UcmConfidence::Resolved,
            UcmOrigin::Grammar,
            attrs("grammar"),
        ));
        graph.insert_node(node(
            "symbol:x",
            "lower",
            UcmConfidence::Heuristic,
            UcmOrigin::Text,
            attrs("text"),
        ));

        assert_eq!(graph.nodes.len(), 1);
        let winner = &graph.nodes[0];
        assert_eq!(winner.name, "winner");
        assert_eq!(winner.origin, UcmOrigin::Lsp);
        let conflicts = conflicts(winner);
        assert_eq!(conflicts.len(), 2);
        assert_eq!(conflicts[0]["origin"], "grammar");
        assert_eq!(conflicts[0]["confidence"], "resolved");
        assert_eq!(conflicts[1]["origin"], "text");
        assert_eq!(conflicts[1]["confidence"], "heuristic");
    }

    #[test]
    fn confidence_upgrades_flatten_prior_conflicts() {
        let mut graph = UcmGraph::default();
        graph.insert_node(node(
            "symbol:x",
            "low",
            UcmConfidence::Heuristic,
            UcmOrigin::Text,
            attrs("text"),
        ));
        graph.insert_node(node(
            "symbol:x",
            "middle",
            UcmConfidence::Syntactic,
            UcmOrigin::Grammar,
            attrs("grammar"),
        ));
        graph.insert_node(node(
            "symbol:x",
            "high",
            UcmConfidence::Resolved,
            UcmOrigin::Lsp,
            attrs("lsp"),
        ));

        assert_eq!(graph.nodes.len(), 1);
        let conflicts = conflicts(&graph.nodes[0]);
        assert_eq!(conflicts.len(), 2);
        assert_eq!(conflicts[0]["origin"], "text");
        assert_eq!(conflicts[1]["origin"], "grammar");
        assert!(
            conflicts
                .iter()
                .all(|entry| entry["attributes"].get("ucm.conflicts").is_none())
        );
    }

    #[test]
    fn duplicate_edges_dedupe_and_retain_the_losing_fact() {
        let mut graph = UcmGraph::default();
        graph.insert_edge(edge(
            "a",
            "b",
            UcmEdgeKind::Calls,
            UcmConfidence::Heuristic,
            UcmOrigin::Grammar,
            attrs("grammar"),
        ));
        graph.insert_edge(edge(
            "a",
            "b",
            UcmEdgeKind::Calls,
            UcmConfidence::Resolved,
            UcmOrigin::Lsp,
            attrs("lsp"),
        ));
        graph.insert_edge(edge(
            "a",
            "b",
            UcmEdgeKind::References,
            UcmConfidence::Heuristic,
            UcmOrigin::Grammar,
            attrs("grammar"),
        ));

        assert_eq!(graph.edges.len(), 2);
        let calls = &graph.edges[0];
        assert_eq!(calls.origin, UcmOrigin::Lsp);
        assert_eq!(calls.confidence, UcmConfidence::Resolved);
        assert_eq!(edge_conflicts(calls).len(), 1);
        assert_eq!(edge_conflicts(calls)[0]["origin"], "grammar");
        assert_eq!(edge_conflicts(calls)[0]["confidence"], "heuristic");
    }

    #[test]
    fn normalize_sorts_deterministically_and_is_idempotent() {
        let mut graph = UcmGraph::default();
        for id in ["z", "a", "m"] {
            graph.insert_node(node(
                id,
                id,
                UcmConfidence::Syntactic,
                UcmOrigin::Grammar,
                UcmAttributes::new(),
            ));
        }
        graph.insert_edge(edge(
            "b",
            "c",
            UcmEdgeKind::Defines,
            UcmConfidence::Syntactic,
            UcmOrigin::Grammar,
            UcmAttributes::new(),
        ));
        graph.insert_edge(edge(
            "a",
            "z",
            UcmEdgeKind::Calls,
            UcmConfidence::Syntactic,
            UcmOrigin::Grammar,
            UcmAttributes::new(),
        ));
        graph.insert_edge(edge(
            "a",
            "z",
            UcmEdgeKind::References,
            UcmConfidence::Syntactic,
            UcmOrigin::Grammar,
            UcmAttributes::new(),
        ));

        graph.normalize();
        assert_eq!(
            graph
                .nodes
                .iter()
                .map(|node| node.id.0.as_str())
                .collect::<Vec<_>>(),
            ["a", "m", "z"]
        );
        assert!(
            graph
                .edges
                .windows(2)
                .all(|pair| (&pair[0].from, &pair[0].to, pair[0].kind)
                    <= (&pair[1].from, &pair[1].to, pair[1].kind))
        );

        let snapshot = graph.clone();
        graph.normalize();
        assert_eq!(graph, snapshot);
    }

    #[test]
    fn merge_inserts_facts_and_node_finds_by_id() {
        let mut graph = UcmGraph::default();
        graph.insert_node(node(
            "symbol:a",
            "a",
            UcmConfidence::Syntactic,
            UcmOrigin::Grammar,
            UcmAttributes::new(),
        ));
        let mut other = UcmGraph::default();
        other.insert_node(node(
            "symbol:b",
            "b",
            UcmConfidence::Resolved,
            UcmOrigin::Lsp,
            UcmAttributes::new(),
        ));
        other.insert_edge(edge(
            "symbol:a",
            "symbol:b",
            UcmEdgeKind::Calls,
            UcmConfidence::Resolved,
            UcmOrigin::Lsp,
            UcmAttributes::new(),
        ));

        graph.merge(other);
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.node(&UcmNodeId("symbol:b".into())).unwrap().name, "b");
        assert!(graph.node(&UcmNodeId("missing".into())).is_none());
    }
}
