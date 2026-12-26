use super::sync::{TextChange, apply_text_changes};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentSyncKind {
    Full,
    Incremental,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentSyncOptions {
    pub kind: DocumentSyncKind,
    pub did_save: bool,
    pub save_include_text: bool,
}

impl DocumentSyncOptions {
    pub fn from_capabilities(capabilities: &Value) -> Result<Self, String> {
        let sync = capabilities.get("textDocumentSync");
        let (kind, options) = match sync {
            Some(Value::Number(kind)) => (
                match kind.as_u64() {
                    Some(1) => DocumentSyncKind::Full,
                    Some(2) => DocumentSyncKind::Incremental,
                    Some(0) => return Err("server advertises TextDocumentSyncKind.None".to_owned()),
                    _ => return Err("unsupported LSP text document sync kind".to_owned()),
                },
                None,
            ),
            Some(Value::Object(options)) => (
                match options.get("change").and_then(Value::as_u64) {
                    Some(1) => DocumentSyncKind::Full,
                    Some(2) => DocumentSyncKind::Incremental,
                    Some(0) => return Err("server advertises TextDocumentSyncKind.None".to_owned()),
                    _ => return Err("server does not advertise an editable sync kind".to_owned()),
                },
                Some(options),
            ),
            _ => return Err("server does not advertise text document synchronization".to_owned()),
        };
        let save = options.and_then(|options| options.get("save"));
        let did_save = match save {
            Some(Value::Bool(value)) => *value,
            Some(Value::Object(_)) => true,
            _ => false,
        };
        let save_include_text = save
            .and_then(Value::as_object)
            .and_then(|options| options.get("includeText"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(Self {
            kind,
            did_save: did_save || save_include_text,
            save_include_text,
        })
    }
}

#[derive(Debug, Clone)]
struct Document {
    language_id: String,
    version: i64,
    text: String,
    opened: bool,
}

#[derive(Debug, Default)]
pub struct DocumentRegistry {
    documents: BTreeMap<String, Document>,
}

impl DocumentRegistry {
    pub fn open(
        &mut self,
        uri: String,
        language_id: String,
        version: i64,
        text: String,
        ready: bool,
        options: DocumentSyncOptions,
    ) -> Result<Option<Value>, String> {
        if version < 1 {
            return Err("didOpen version must start at 1".to_owned());
        }
        if self.documents.contains_key(&uri) {
            return Err(format!("document {uri} is already open"));
        }
        self.documents.insert(
            uri.clone(),
            Document {
                language_id,
                version,
                text,
                opened: false,
            },
        );
        if ready {
            self.flush_one(&uri, options)
        } else {
            Ok(None)
        }
    }

    pub fn change(
        &mut self,
        uri: &str,
        version: i64,
        changes: &[TextChange],
        ready: bool,
        options: DocumentSyncOptions,
    ) -> Result<Option<Value>, String> {
        let document = self
            .documents
            .get_mut(uri)
            .ok_or_else(|| format!("document {uri} is not open"))?;
        if version != document.version + 1 {
            return Err(format!(
                "stale document version {version}; expected {}",
                document.version + 1
            ));
        }
        let updated = apply_text_changes(&document.text, changes)
            .map_err(|error| format!("invalid document change: {error}"))?;
        document.text = updated;
        document.version = version;
        if !ready || !document.opened {
            return Ok(None);
        }
        let content_changes = match options.kind {
            DocumentSyncKind::Incremental => changes
                .iter()
                .map(|change| {
                    let mut value = json!({"text": change.text});
                    if let Some(range) = change.range {
                        value["range"] = json!(range);
                    }
                    value
                })
                .collect::<Vec<_>>(),
            DocumentSyncKind::Full => vec![json!({"text": document.text})],
        };
        Ok(Some(json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": {"uri": uri, "version": version},
                "contentChanges": content_changes
            }
        })))
    }

    pub fn close(&mut self, uri: &str) -> Option<Value> {
        let document = self.documents.remove(uri)?;
        if !document.opened {
            return None;
        }
        Some(json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didClose",
            "params": {"textDocument": {"uri": uri}}
        }))
    }

    pub fn save(&self, uri: &str, options: DocumentSyncOptions) -> Option<Value> {
        let document = self.documents.get(uri)?;
        if !document.opened || !options.did_save {
            return None;
        }
        let mut params = json!({"textDocument": {"uri": uri}});
        if options.save_include_text {
            params["text"] = json!(document.text);
        }
        Some(json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didSave",
            "params": params
        }))
    }

    pub fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }

    pub fn flush_open(&mut self, options: DocumentSyncOptions) -> Vec<Value> {
        let uris = self
            .documents
            .iter()
            .filter(|(_, document)| !document.opened)
            .map(|(uri, _)| uri.clone())
            .collect::<Vec<_>>();
        uris.into_iter()
            .filter_map(|uri| self.flush_one(&uri, options).ok().flatten())
            .collect()
    }

    fn flush_one(
        &mut self,
        uri: &str,
        _options: DocumentSyncOptions,
    ) -> Result<Option<Value>, String> {
        let document = self
            .documents
            .get_mut(uri)
            .ok_or_else(|| format!("document {uri} is not open"))?;
        if document.opened {
            return Ok(None);
        }
        let message = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri,
                "languageId": document.language_id,
                "version": document.version,
                "text": document.text
            }}
        });
        document.opened = true;
        Ok(Some(message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{Position, Range};

    fn options(kind: DocumentSyncKind) -> DocumentSyncOptions {
        DocumentSyncOptions {
            kind,
            did_save: true,
            save_include_text: true,
        }
    }

    #[test]
    fn registry_adapts_full_and_incremental_changes() {
        let uri = "file:///tmp/a.ts".to_owned();
        let mut registry = DocumentRegistry::default();
        assert!(
            registry
                .open(
                    uri.clone(),
                    "typescript".to_owned(),
                    1,
                    "ab".to_owned(),
                    true,
                    options(DocumentSyncKind::Incremental)
                )
                .unwrap()
                .is_some()
        );
        let change = TextChange {
            range: Some(Range {
                start: Position::new(0, 1),
                end: Position::new(0, 1),
            }),
            text: "X".to_owned(),
        };
        let message = registry
            .change(
                &uri,
                2,
                &[change],
                true,
                options(DocumentSyncKind::Incremental),
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            message["params"]["contentChanges"][0]["range"]["start"]["character"],
            1
        );
        assert!(
            registry
                .change(&uri, 2, &[], true, options(DocumentSyncKind::Full))
                .is_err()
        );
        let message = registry
            .change(&uri, 3, &[], true, options(DocumentSyncKind::Full))
            .unwrap()
            .unwrap();
        assert_eq!(message["params"]["contentChanges"][0]["text"], "aXb");
    }

    #[test]
    fn close_and_save_follow_opened_and_capability_state() {
        let uri = "file:///tmp/a.ts".to_owned();
        let mut registry = DocumentRegistry::default();
        assert!(
            registry
                .open(
                    uri.clone(),
                    "typescript".to_owned(),
                    1,
                    "a".to_owned(),
                    false,
                    options(DocumentSyncKind::Full)
                )
                .unwrap()
                .is_none()
        );
        assert!(
            registry
                .save(&uri, options(DocumentSyncKind::Full))
                .is_none()
        );
        assert_eq!(
            registry.flush_open(options(DocumentSyncKind::Full)).len(),
            1
        );
        assert!(
            registry
                .save(&uri, options(DocumentSyncKind::Full))
                .is_some()
        );
        assert!(registry.close(&uri).is_some());
        assert!(registry.close(&uri).is_none());
    }
}
