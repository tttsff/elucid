use serde::{Deserialize, Serialize};

/// One user-owned setting for a known language server.
///
/// A missing setting means the catalog default is used and the server is
/// disabled. `command` is an optional user override for the command line; it is
/// never supplied by the repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LspServerSetting {
    pub server_id: String,
    pub enabled: bool,
    pub command: Option<String>,
}
