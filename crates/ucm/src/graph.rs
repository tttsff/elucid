use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UcmNodeId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UcmNodeKind {
    File,
    Module,
    Type,
    Function,
    Method,
    Field,
    DocSection,
    ConfigEntity,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UcmEdgeKind {
    Contains,
    Defines,
    Imports,
    References,
    Calls,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UcmEdge {
    pub from: UcmNodeId,
    pub to: UcmNodeId,
    pub kind: UcmEdgeKind,
    pub origin: UcmOrigin,
    pub confidence: UcmConfidence,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UcmGraph {
    pub nodes: Vec<UcmNode>,
    pub edges: Vec<UcmEdge>,
}
