//! First-party API workspace: project-backed collections, variable resolution,
//! destination approvals, native HTTP execution and redacted history.
//!
//! Network execution itself lives in `engine-http`. This module owns project
//! scope, the workspace file, keychain-backed secret variables, policy grants
//! and history metadata. Request/response bodies never enter history.

mod checks;
mod import;
mod openapi;

pub use checks::{ApiCheck, ApiCheckOperator, ApiCheckTarget, ApiRunInput, ApiRunResult};
pub use import::ApiRequestImport;
pub use openapi::{ApiImportReport, ApiOpenApiImport, ApiSpecView};

use crate::engine::{Engine, FileWriteRequest, SourceContent};
use crate::error::EngineError;
use base64::Engine as _;
use engine_evidence::redact_text;
use engine_http::{AddressClass, ApiHttpHeader, ApiHttpRequest, ApiHttpResponse, HttpError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;
use uuid::Uuid;

const API_WORKSPACE_PATH: &str = ".engine/api/workspace.json";
const API_WORKSPACE_VERSION: u32 = 1;
const API_KEYCHAIN_SERVICE: &str = "dev.engine.api";
const API_PREPARED_TTL: Duration = Duration::from_secs(300);
const API_PREPARED_LIMIT: usize = 64;
const API_HISTORY_LIMIT: usize = 200;
const API_GRANT_LIMIT: usize = 100;
const API_MAX_COLLECTIONS: usize = 100;
const API_MAX_TOTAL_REQUESTS: usize = 1_000;
const API_MAX_VARIABLES: usize = 200;
const API_ID_MAX_BYTES: usize = 128;
const API_NAME_MAX_BYTES: usize = 200;
const API_TITLE_MAX_BYTES: usize = 200;
const API_SPEC_PATH_MAX_BYTES: usize = 512;

fn default_api_workspace_version() -> u32 {
    API_WORKSPACE_VERSION
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

fn api_project_key(root: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(root.to_string_lossy().as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hasher.finalize())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiVariable {
    pub name: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub secret: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiSavedRequest {
    pub id: String,
    pub name: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<ApiHttpHeader>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub source_spec: Option<String>,
    /// Expectations on the response; requests saved before checks existed have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<checks::ApiCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiCollection {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub requests: Vec<ApiSavedRequest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiWorkspace {
    #[serde(default = "default_api_workspace_version")]
    pub version: u32,
    #[serde(default)]
    pub collections: Vec<ApiCollection>,
    #[serde(default)]
    pub variables: Vec<ApiVariable>,
}

impl Default for ApiWorkspace {
    fn default() -> Self {
        Self {
            version: API_WORKSPACE_VERSION,
            collections: Vec::new(),
            variables: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiWorkspaceSaveInput {
    pub workspace: ApiWorkspace,
    #[serde(default)]
    pub expected_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiSecretStatus {
    pub name: String,
    pub present: bool,
    pub persisted: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiWorkspaceView {
    pub workspace: ApiWorkspace,
    pub file_hash: Option<String>,
    pub exists: bool,
    pub path: String,
    pub secrets: Vec<ApiSecretStatus>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiRequestInput {
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<ApiHttpHeader>,
    #[serde(default)]
    pub body: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiPrepareInput {
    pub request: ApiRequestInput,
    #[serde(default)]
    pub variables: Vec<ApiVariable>,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiDestinationClass {
    pub class: AddressClass,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiPreparedView {
    pub prepared_id: String,
    pub origin: String,
    pub address_classes: Vec<ApiDestinationClass>,
    pub requires_approval: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiHistoryEntry {
    pub id: String,
    pub title: Option<String>,
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub status_text: Option<String>,
    pub success: bool,
    pub duration_ms: u64,
    pub response_bytes: u64,
    pub error: Option<String>,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiOriginGrant {
    pub origin: String,
    pub classes: Vec<AddressClass>,
    pub approved_at_ms: u64,
}

struct PreparedApiRequest {
    request: ApiHttpRequest,
    origin: String,
    classes: BTreeSet<AddressClass>,
    project_root: PathBuf,
    project_key: String,
    approved: bool,
    expires_at: Instant,
    title: Option<String>,
    secrets: Vec<String>,
    redacted_url: String,
    warnings: Vec<String>,
}

#[derive(Default)]
pub(crate) struct ApiRuntime {
    prepared: StdMutex<HashMap<String, PreparedApiRequest>>,
    secrets: StdMutex<HashMap<String, String>>,
}

impl ApiRuntime {
    fn secret_key(project_key: &str, name: &str) -> String {
        format!("{project_key}:{name}")
    }

    fn secret_value(&self, project_key: &str, name: &str) -> Option<String> {
        let key = Self::secret_key(project_key, name);
        let cached = self
            .secrets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&key)
            .cloned();
        if cached.is_some() {
            return cached;
        }
        keyring::Entry::new(API_KEYCHAIN_SERVICE, &key)
            .ok()
            .and_then(|entry| entry.get_password().ok())
    }

    fn secret_status(&self, project_key: &str, name: &str) -> ApiSecretStatus {
        let key = Self::secret_key(project_key, name);
        let cached = self
            .secrets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains_key(&key);
        let persisted = keyring::Entry::new(API_KEYCHAIN_SERVICE, &key)
            .ok()
            .and_then(|entry| entry.get_password().ok())
            .is_some();
        ApiSecretStatus {
            name: name.to_owned(),
            present: cached || persisted,
            persisted,
        }
    }

    fn set_secret(&self, project_key: &str, name: &str, value: &str) -> ApiSecretStatus {
        let key = Self::secret_key(project_key, name);
        let persisted = if let Ok(entry) = keyring::Entry::new(API_KEYCHAIN_SERVICE, &key)
            && entry.set_password(value).is_ok()
            && entry.get_password().is_ok()
        {
            true
        } else {
            false
        };
        self.secrets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(key, value.to_owned());
        ApiSecretStatus {
            name: name.to_owned(),
            present: true,
            persisted,
        }
    }

    fn clear_secret(&self, project_key: &str, name: &str) -> ApiSecretStatus {
        let key = Self::secret_key(project_key, name);
        self.secrets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&key);
        if let Ok(entry) = keyring::Entry::new(API_KEYCHAIN_SERVICE, &key) {
            let _ = entry.delete_credential();
        }
        self.secret_status(project_key, name)
    }
}

fn validate_variable_name(name: &str) -> Result<(), EngineError> {
    if name.is_empty() || name.len() > API_ID_MAX_BYTES {
        return Err(EngineError::Api(
            "variable names must be 1 to 128 characters".to_owned(),
        ));
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap_or_default();
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err(EngineError::Api(format!(
            "variable name must start with a letter or underscore: {name}"
        )));
    }
    if !chars
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-'))
    {
        return Err(EngineError::Api(format!(
            "variable names may contain letters, digits, underscores, dots and hyphens: {name}"
        )));
    }
    Ok(())
}

fn validate_variable_set(variables: &[ApiVariable]) -> Result<(), EngineError> {
    if variables.len() > API_MAX_VARIABLES {
        return Err(EngineError::Api(format!(
            "a workspace may contain at most {API_MAX_VARIABLES} variables"
        )));
    }
    let mut names = HashSet::new();
    for variable in variables {
        validate_variable_name(&variable.name)?;
        if !names.insert(variable.name.as_str()) {
            return Err(EngineError::Api(format!(
                "duplicate variable name: {}",
                variable.name
            )));
        }
        if variable
            .value
            .as_ref()
            .is_some_and(|value| value.len() > 64 * 1024)
        {
            return Err(EngineError::Api(format!(
                "variable value is too long: {}",
                variable.name
            )));
        }
    }
    Ok(())
}

fn validate_workspace(workspace: &ApiWorkspace) -> Result<(), EngineError> {
    if workspace.version != API_WORKSPACE_VERSION {
        return Err(EngineError::Api(format!(
            "unsupported API workspace version: {}",
            workspace.version
        )));
    }
    if workspace.collections.len() > API_MAX_COLLECTIONS {
        return Err(EngineError::Api(format!(
            "a workspace may contain at most {API_MAX_COLLECTIONS} collections"
        )));
    }
    validate_variable_set(&workspace.variables)?;
    for variable in &workspace.variables {
        if variable.secret
            && variable
                .value
                .as_deref()
                .is_some_and(|value| !value.is_empty())
        {
            return Err(EngineError::Api(format!(
                "secret variable {} must be stored in the keychain, not in the workspace file",
                variable.name
            )));
        }
    }
    let mut collection_ids = HashSet::new();
    let mut request_ids = HashSet::new();
    let mut total_requests = 0_usize;
    for collection in &workspace.collections {
        if collection.id.is_empty() || collection.id.len() > API_ID_MAX_BYTES {
            return Err(EngineError::Api(
                "collection ids must be 1 to 128 characters".to_owned(),
            ));
        }
        if !collection_ids.insert(collection.id.as_str()) {
            return Err(EngineError::Api(format!(
                "duplicate collection id: {}",
                collection.id
            )));
        }
        validate_name("collection", &collection.name)?;
        total_requests += collection.requests.len();
        if total_requests > API_MAX_TOTAL_REQUESTS {
            return Err(EngineError::Api(format!(
                "a workspace may contain at most {API_MAX_TOTAL_REQUESTS} requests"
            )));
        }
        for request in &collection.requests {
            if request.id.is_empty() || request.id.len() > API_ID_MAX_BYTES {
                return Err(EngineError::Api(
                    "request ids must be 1 to 128 characters".to_owned(),
                ));
            }
            if !request_ids.insert(request.id.as_str()) {
                return Err(EngineError::Api(format!(
                    "duplicate request id: {}",
                    request.id
                )));
            }
            validate_name("request", &request.name)?;
            validate_saved_request(request)?;
        }
    }
    Ok(())
}

fn validate_name(kind: &str, name: &str) -> Result<(), EngineError> {
    if name.trim().is_empty() || name.len() > API_NAME_MAX_BYTES {
        return Err(EngineError::Api(format!(
            "{kind} names must be 1 to {API_NAME_MAX_BYTES} characters"
        )));
    }
    Ok(())
}

fn validate_saved_request(request: &ApiSavedRequest) -> Result<(), EngineError> {
    if request.url.len() > engine_http::MAX_URL_BYTES {
        return Err(EngineError::Api(format!(
            "request URL is too long: {}",
            request.name
        )));
    }
    if request
        .body
        .as_ref()
        .is_some_and(|body| body.len() > engine_http::MAX_REQUEST_BODY_BYTES)
    {
        return Err(EngineError::Api(format!(
            "request body is too large: {}",
            request.name
        )));
    }
    if request
        .source_spec
        .as_ref()
        .is_some_and(|path| path.len() > API_SPEC_PATH_MAX_BYTES)
    {
        return Err(EngineError::Api(format!(
            "source spec path is too long: {}",
            request.name
        )));
    }
    if request.headers.len() > engine_http::MAX_HEADERS {
        return Err(EngineError::Api(format!(
            "request has too many headers: {}",
            request.name
        )));
    }
    if !matches!(
        request.method.as_str(),
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
    ) {
        return Err(EngineError::Api(format!(
            "unsupported method {} in {}",
            request.method, request.name
        )));
    }
    checks::validate_checks(&request.checks)
        .map_err(|error| EngineError::Api(format!("{}: {error}", request.name)))?;
    for header in &request.headers {
        engine_http::validate_header(&header.name, &header.value)
            .map_err(|error| EngineError::Api(format!("{}: {error}", request.name)))?;
        if is_sensitive_header(&header.name)
            && !header.value.trim().is_empty()
            && !header.value.contains("{{")
        {
            return Err(EngineError::Api(format!(
                "{}: sensitive header {} must use a {{{{variable}}}} placeholder or be kept out of the workspace file",
                request.name, header.name
            )));
        }
    }
    Ok(())
}

fn is_sensitive_header(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-api-key"
            | "x-auth-token"
            | "api-key"
    )
}

fn substitute_template(
    template: &str,
    variables: &HashMap<String, String>,
    missing_variables: &HashSet<String>,
) -> Result<String, EngineError> {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        output.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(EngineError::Api(
                "unclosed {{variable}} placeholder".to_owned(),
            ));
        };
        let name = after[..end].trim();
        if name.is_empty() {
            return Err(EngineError::Api("empty variable placeholder".to_owned()));
        }
        let Some(value) = variables.get(name) else {
            if missing_variables.contains(name) {
                return Err(EngineError::Api(format!(
                    "variable {name} is not set; set it in the API workspace"
                )));
            }
            return Err(EngineError::Api(format!("unknown variable: {name}")));
        };
        output.push_str(value);
        rest = &after[end + 2..];
    }
    output.push_str(rest);
    Ok(output)
}

type BuiltApiVariables = (HashMap<String, String>, HashSet<String>, Vec<String>);

fn build_variables(
    runtime: &ApiRuntime,
    project_key: &str,
    definitions: &[ApiVariable],
) -> Result<BuiltApiVariables, EngineError> {
    validate_variable_set(definitions)?;
    let mut values = HashMap::new();
    let mut missing_variables = HashSet::new();
    let mut secrets = Vec::new();
    for definition in definitions {
        if definition.secret {
            if let Some(value) = runtime.secret_value(project_key, &definition.name) {
                secrets.push(value.clone());
                values.insert(definition.name.clone(), value);
            } else {
                missing_variables.insert(definition.name.clone());
            }
        } else if let Some(value) = &definition.value {
            values.insert(definition.name.clone(), value.clone());
        } else {
            missing_variables.insert(definition.name.clone());
        }
    }
    Ok((values, missing_variables, secrets))
}

fn redact_known(text: &str, secrets: &[String]) -> String {
    let (mut output, _) = redact_text(text);
    for secret in secrets {
        if secret.len() >= 4 {
            output = output.replace(secret, "[secret]");
        }
    }
    output
}

fn redact_url(url: &str, secrets: &[String]) -> String {
    let mut parsed = match Url::parse(url) {
        Ok(value) => value,
        Err(_) => return redact_known(url, secrets),
    };
    let sensitive_key = |key: &str| {
        let key = key.to_ascii_lowercase();
        [
            "token",
            "secret",
            "password",
            "passwd",
            "key",
            "signature",
            "sig",
            "auth",
            "code",
        ]
        .iter()
        .any(|needle| key.contains(needle))
    };
    let pairs = parsed
        .query_pairs()
        .map(|(key, value)| {
            if sensitive_key(&key) {
                (key.into_owned(), "[redacted]".to_owned())
            } else {
                (key.into_owned(), value.into_owned())
            }
        })
        .collect::<Vec<_>>();
    if !pairs.is_empty() {
        parsed.query_pairs_mut().clear().extend_pairs(pairs);
    }
    redact_known(parsed.as_str(), secrets)
}

fn api_http_error(error: HttpError, secrets: &[String]) -> EngineError {
    EngineError::Api(redact_known(&error.to_string(), secrets))
}

fn purge_prepared(prepared: &mut HashMap<String, PreparedApiRequest>) {
    let now = Instant::now();
    prepared.retain(|_, request| request.expires_at > now);
}

fn prepared_view(request: &PreparedApiRequest) -> ApiPreparedView {
    ApiPreparedView {
        prepared_id: String::new(),
        origin: request.origin.clone(),
        address_classes: request
            .classes
            .iter()
            .map(|class| ApiDestinationClass {
                class: *class,
                label: class.label().to_owned(),
            })
            .collect(),
        requires_approval: !request.approved,
        warnings: request.warnings.clone(),
    }
}

fn grant_covers(grant: &ApiOriginGrant, classes: &BTreeSet<AddressClass>) -> bool {
    let granted = grant.classes.iter().copied().collect::<BTreeSet<_>>();
    classes.is_subset(&granted)
}

fn truncate_history_text(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        text.to_owned()
    } else {
        text.chars().take(limit).collect::<String>()
    }
}

impl Engine {
    async fn api_context(&self) -> Result<(PathBuf, String), EngineError> {
        let root = self
            .active_project_root()
            .await
            .ok_or(EngineError::ProjectNotOpen)?
            .canonicalize()?;
        let key = api_project_key(&root);
        Ok((root, key))
    }

    async fn api_workspace_file(&self) -> Result<Option<SourceContent>, EngineError> {
        match self.read_file(API_WORKSPACE_PATH).await {
            Ok(content) => Ok(Some(content)),
            Err(EngineError::FileNotFound(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn api_secret_statuses(
        &self,
        project_key: &str,
        workspace: &ApiWorkspace,
    ) -> Vec<ApiSecretStatus> {
        let runtime = self.inner_api_runtime();
        workspace
            .variables
            .iter()
            .filter(|variable| variable.secret)
            .map(|variable| runtime.secret_status(project_key, &variable.name))
            .collect()
    }

    async fn ensure_api_workspace_folder(&self) -> Result<(), EngineError> {
        for folder in [".engine", ".engine/api"] {
            match self.create_folder(folder).await {
                Ok(_) => {}
                Err(EngineError::PathAlreadyExists(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn api_history_key(project_key: &str) -> String {
        format!("api.history.{project_key}")
    }

    fn api_grants_key(project_key: &str) -> String {
        format!("api.grants.{project_key}")
    }

    fn api_history_records(&self, project_key: &str) -> Result<Vec<ApiHistoryEntry>, EngineError> {
        let Some(raw) = self
            .retention_store()
            .app_setting(&Self::api_history_key(project_key))?
        else {
            return Ok(Vec::new());
        };
        Ok(serde_json::from_str(&raw).unwrap_or_default())
    }

    fn api_record_history(
        &self,
        project_key: &str,
        entry: ApiHistoryEntry,
    ) -> Result<(), EngineError> {
        let mut entries = self.api_history_records(project_key)?;
        entries.insert(0, entry);
        entries.truncate(API_HISTORY_LIMIT);
        let encoded =
            serde_json::to_string(&entries).map_err(|error| EngineError::Api(error.to_string()))?;
        self.retention_store()
            .set_app_setting(&Self::api_history_key(project_key), &encoded)?;
        Ok(())
    }

    fn api_origin_grants(&self, project_key: &str) -> Result<Vec<ApiOriginGrant>, EngineError> {
        let Some(raw) = self
            .retention_store()
            .app_setting(&Self::api_grants_key(project_key))?
        else {
            return Ok(Vec::new());
        };
        Ok(serde_json::from_str(&raw).unwrap_or_default())
    }

    fn api_write_origin_grants(
        &self,
        project_key: &str,
        grants: &[ApiOriginGrant],
    ) -> Result<(), EngineError> {
        let encoded =
            serde_json::to_string(grants).map_err(|error| EngineError::Api(error.to_string()))?;
        self.retention_store()
            .set_app_setting(&Self::api_grants_key(project_key), &encoded)?;
        Ok(())
    }

    pub async fn api_workspace(&self) -> Result<ApiWorkspaceView, EngineError> {
        let (_root, project_key) = self.api_context().await?;
        if let Some(content) = self.api_workspace_file().await? {
            let workspace = serde_json::from_str::<ApiWorkspace>(&content.content)
                .map_err(|error| EngineError::Api(format!("invalid workspace file: {error}")))?;
            validate_workspace(&workspace)?;
            let secrets = self.api_secret_statuses(&project_key, &workspace);
            return Ok(ApiWorkspaceView {
                workspace,
                file_hash: Some(content.file_hash),
                exists: true,
                path: API_WORKSPACE_PATH.to_owned(),
                secrets,
            });
        }
        let workspace = ApiWorkspace::default();
        let secrets = self.api_secret_statuses(&project_key, &workspace);
        Ok(ApiWorkspaceView {
            workspace,
            file_hash: None,
            exists: false,
            path: API_WORKSPACE_PATH.to_owned(),
            secrets,
        })
    }

    pub async fn api_save_workspace(
        &self,
        input: ApiWorkspaceSaveInput,
    ) -> Result<ApiWorkspaceView, EngineError> {
        let (_root, project_key) = self.api_context().await?;
        let mut workspace = input.workspace;
        validate_variable_set(&workspace.variables)?;
        let runtime = self.inner_api_runtime();
        for variable in &mut workspace.variables {
            if variable.secret
                && let Some(value) = variable.value.take()
                && !value.is_empty()
            {
                runtime.set_secret(&project_key, &variable.name, &value);
            }
        }
        validate_workspace(&workspace)?;
        let content = serde_json::to_string_pretty(&workspace)
            .map_err(|error| EngineError::Api(error.to_string()))?;
        let existing = self.api_workspace_file().await?;
        let saved = if let Some(existing) = existing {
            if input.expected_hash.as_deref() != Some(existing.file_hash.as_str()) {
                return Err(EngineError::FileChanged(API_WORKSPACE_PATH.to_owned()));
            }
            self.write_file(FileWriteRequest {
                path: API_WORKSPACE_PATH.to_owned(),
                content,
                expected_hash: Some(existing.file_hash),
                create: false,
            })
            .await?
        } else {
            if input.expected_hash.is_some() {
                return Err(EngineError::FileChanged(API_WORKSPACE_PATH.to_owned()));
            }
            self.ensure_api_workspace_folder().await?;
            self.write_file(FileWriteRequest {
                path: API_WORKSPACE_PATH.to_owned(),
                content,
                expected_hash: None,
                create: true,
            })
            .await?
        };
        let secrets = self.api_secret_statuses(&project_key, &workspace);
        Ok(ApiWorkspaceView {
            workspace,
            file_hash: Some(saved.file_hash),
            exists: true,
            path: API_WORKSPACE_PATH.to_owned(),
            secrets,
        })
    }

    pub async fn api_set_secret(
        &self,
        name: &str,
        value: &str,
    ) -> Result<ApiSecretStatus, EngineError> {
        let (_root, project_key) = self.api_context().await?;
        validate_variable_name(name)?;
        if value.is_empty() {
            return Err(EngineError::Api(
                "a secret value cannot be empty; use clear instead".to_owned(),
            ));
        }
        Ok(self
            .inner_api_runtime()
            .set_secret(&project_key, name, value))
    }

    pub async fn api_clear_secret(&self, name: &str) -> Result<ApiSecretStatus, EngineError> {
        let (_root, project_key) = self.api_context().await?;
        validate_variable_name(name)?;
        Ok(self.inner_api_runtime().clear_secret(&project_key, name))
    }

    pub async fn api_prepare_request(
        &self,
        input: ApiPrepareInput,
    ) -> Result<ApiPreparedView, EngineError> {
        let (root, project_key) = self.api_context().await?;
        let runtime = self.inner_api_runtime();
        let (variables, missing_variables, secrets) =
            build_variables(&runtime, &project_key, &input.variables)?;
        let raw = input.request;
        let url = substitute_template(&raw.url, &variables, &missing_variables)?;
        let mut warnings = Vec::new();
        let mut headers = Vec::with_capacity(raw.headers.len());
        for header in &raw.headers {
            if is_sensitive_header(&header.name)
                && !header.value.trim().is_empty()
                && !header.value.contains("{{")
            {
                warnings.push(format!(
                    "Header {} contains a literal value; save the request with a {{{{variable}}}} placeholder instead.",
                    header.name
                ));
            }
            headers.push(ApiHttpHeader {
                name: header.name.clone(),
                value: substitute_template(&header.value, &variables, &missing_variables)?,
            });
        }
        let body = raw
            .body
            .as_deref()
            .map(|body| substitute_template(body, &variables, &missing_variables))
            .transpose()?;
        let title = input
            .title
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty())
            .map(|title| {
                truncate_history_text(&redact_known(&title, &secrets), API_TITLE_MAX_BYTES)
            });
        let request = ApiHttpRequest {
            method: raw.method.trim().to_ascii_uppercase(),
            url,
            headers,
            body,
            timeout_ms: None,
        };
        let target = engine_http::resolve_request(&request)
            .await
            .map_err(|error| api_http_error(error, &secrets))?;
        let grants = self.api_origin_grants(&project_key)?;
        let covered = grants
            .iter()
            .any(|grant| grant.origin == target.origin && grant_covers(grant, &target.classes));
        let redacted_url = redact_url(&request.url, &secrets);
        let prepared_id = Uuid::new_v4().to_string();
        let mut prepared = runtime
            .prepared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        purge_prepared(&mut prepared);
        if prepared.len() >= API_PREPARED_LIMIT {
            return Err(EngineError::Api(
                "too many pending API requests; complete or discard an earlier request".to_owned(),
            ));
        }
        let view = ApiPreparedView {
            prepared_id: prepared_id.clone(),
            origin: target.origin.clone(),
            address_classes: target
                .classes
                .iter()
                .map(|class| ApiDestinationClass {
                    class: *class,
                    label: class.label().to_owned(),
                })
                .collect(),
            requires_approval: !covered,
            warnings,
        };
        prepared.insert(
            prepared_id,
            PreparedApiRequest {
                request,
                origin: target.origin,
                classes: target.classes,
                project_root: root,
                project_key,
                approved: covered,
                expires_at: Instant::now() + API_PREPARED_TTL,
                title,
                secrets,
                redacted_url,
                warnings: view.warnings.clone(),
            },
        );
        Ok(view)
    }

    pub async fn api_approve_prepared(
        &self,
        prepared_id: &str,
    ) -> Result<ApiPreparedView, EngineError> {
        let (root, project_key) = self.api_context().await?;
        let runtime = self.inner_api_runtime();
        let mut prepared = runtime
            .prepared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        purge_prepared(&mut prepared);
        let request = prepared.get_mut(prepared_id).ok_or_else(|| {
            EngineError::Api("the prepared API request is missing or expired".to_owned())
        })?;
        if request.project_root != root || request.project_key != project_key {
            return Err(EngineError::Api(
                "the prepared API request belongs to another project".to_owned(),
            ));
        }
        let mut grants = self.api_origin_grants(&project_key)?;
        if let Some(existing) = grants
            .iter_mut()
            .find(|grant| grant.origin == request.origin)
        {
            let mut classes = existing.classes.iter().copied().collect::<BTreeSet<_>>();
            classes.extend(request.classes.iter().copied());
            existing.classes = classes.into_iter().collect();
            existing.approved_at_ms = now_ms();
        } else {
            if grants.len() >= API_GRANT_LIMIT {
                return Err(EngineError::Api(format!(
                    "at most {API_GRANT_LIMIT} trusted API origins can be stored"
                )));
            }
            grants.push(ApiOriginGrant {
                origin: request.origin.clone(),
                classes: request.classes.iter().copied().collect(),
                approved_at_ms: now_ms(),
            });
        }
        self.api_write_origin_grants(&project_key, &grants)?;
        request.approved = true;
        let mut view = prepared_view(request);
        view.prepared_id = prepared_id.to_owned();
        Ok(view)
    }

    pub async fn api_execute_prepared(
        &self,
        prepared_id: &str,
    ) -> Result<ApiHttpResponse, EngineError> {
        let (root, project_key) = self.api_context().await?;
        let runtime = self.inner_api_runtime();
        let prepared = {
            let mut map = runtime
                .prepared
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            purge_prepared(&mut map);
            let Some(request) = map.get(prepared_id) else {
                return Err(EngineError::Api(
                    "the prepared API request is missing or expired".to_owned(),
                ));
            };
            if request.project_root != root || request.project_key != project_key {
                return Err(EngineError::Api(
                    "the prepared API request belongs to another project".to_owned(),
                ));
            }
            if !request.approved {
                return Err(EngineError::Api(
                    "destination approval is required before this request can run".to_owned(),
                ));
            }
            let grants = self.api_origin_grants(&project_key)?;
            let still_covered = grants.iter().any(|grant| {
                grant.origin == request.origin && grant_covers(grant, &request.classes)
            });
            if !still_covered {
                if let Some(request) = map.get_mut(prepared_id) {
                    request.approved = false;
                }
                return Err(EngineError::Api(
                    "trust for this API origin changed; review and send again".to_owned(),
                ));
            }
            map.remove(prepared_id).expect("prepared request exists")
        };
        let method = prepared.request.method.clone();
        let title = prepared.title.clone();
        let secrets = prepared.secrets.clone();
        let redacted_url = prepared.redacted_url.clone();
        let started = Instant::now();
        match engine_http::execute(&prepared.request, &prepared.classes).await {
            Ok(mut response) => {
                response.final_url = redacted_url.clone();
                let entry = ApiHistoryEntry {
                    id: Uuid::new_v4().to_string(),
                    title,
                    method,
                    url: redacted_url,
                    status: Some(response.status),
                    status_text: Some(response.status_text.clone()),
                    success: response.status < 400,
                    duration_ms: response.duration_ms,
                    response_bytes: response.body_bytes as u64,
                    error: None,
                    timestamp_ms: now_ms(),
                };
                let _ = self.api_record_history(&project_key, entry);
                Ok(response)
            }
            Err(error) => {
                let message = redact_known(&error.to_string(), &secrets);
                let history_message = format!("{}: {}", error.code(), message);
                let duration_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
                if !matches!(
                    error,
                    HttpError::ApprovalRequired | HttpError::DestinationChanged
                ) {
                    let _ = self.api_record_history(
                        &project_key,
                        ApiHistoryEntry {
                            id: Uuid::new_v4().to_string(),
                            title,
                            method,
                            url: redacted_url,
                            status: None,
                            status_text: None,
                            success: false,
                            duration_ms,
                            response_bytes: 0,
                            error: Some(truncate_history_text(&history_message, 1_000)),
                            timestamp_ms: now_ms(),
                        },
                    );
                }
                Err(EngineError::Api(message))
            }
        }
    }

    pub async fn api_spec_view(&self, path: &str) -> Result<ApiSpecView, EngineError> {
        let content = self.read_file(path).await?;
        openapi::spec_view(path, &content.content)
    }

    pub async fn api_import_openapi(&self, path: &str) -> Result<ApiOpenApiImport, EngineError> {
        let content = self.read_file(path).await?;
        openapi::import_openapi(path, &content.content)
    }

    /// Import a cURL command. The command is only parsed; nothing is run and no
    /// shell is involved. Credentials move to the keychain straight away.
    pub async fn api_import_curl(&self, command: &str) -> Result<ApiRequestImport, EngineError> {
        let taken = self.api_variable_names().await?;
        let (import, secrets) = import::import_curl(command, &taken)?;
        self.api_store_imported_secrets(import, secrets).await
    }

    /// Import a Postman collection (v2.0 or v2.1) from a project file. Scripts
    /// in the collection are never run.
    pub async fn api_import_postman(&self, path: &str) -> Result<ApiRequestImport, EngineError> {
        let taken = self.api_variable_names().await?;
        let content = self.read_file(path).await?;
        let (import, secrets) = import::import_postman(&content.content, &taken)?;
        self.api_store_imported_secrets(import, secrets).await
    }

    async fn api_variable_names(&self) -> Result<Vec<String>, EngineError> {
        Ok(self
            .api_workspace()
            .await?
            .workspace
            .variables
            .into_iter()
            .map(|variable| variable.name)
            .collect())
    }

    async fn api_store_imported_secrets(
        &self,
        mut import: ApiRequestImport,
        secrets: Vec<import::ImportedSecret>,
    ) -> Result<ApiRequestImport, EngineError> {
        let (_root, project_key) = self.api_context().await?;
        let runtime = self.inner_api_runtime();
        let mut session_only = Vec::new();
        for secret in secrets {
            let status = runtime.set_secret(&project_key, &secret.name, &secret.value);
            if !status.persisted {
                session_only.push(secret.name);
            }
        }
        if !session_only.is_empty() {
            import.report.warnings.push(format!(
                "The OS keychain was unavailable, so these secrets are kept for this session only: {}",
                session_only.join(", ")
            ));
        }
        for variable in &mut import.variables {
            variable.value = variable.value.take().filter(|_| !variable.secret);
        }
        Ok(import)
    }

    pub async fn api_history(&self) -> Result<Vec<ApiHistoryEntry>, EngineError> {
        let (_root, project_key) = self.api_context().await?;
        let mut entries = self.api_history_records(&project_key)?;
        entries.sort_by_key(|left| std::cmp::Reverse(left.timestamp_ms));
        entries.truncate(API_HISTORY_LIMIT);
        Ok(entries)
    }

    pub async fn api_clear_history(&self) -> Result<Vec<ApiHistoryEntry>, EngineError> {
        let (_root, project_key) = self.api_context().await?;
        self.retention_store()
            .set_app_setting(&Self::api_history_key(&project_key), "[]")?;
        Ok(Vec::new())
    }

    pub async fn api_trusted_origins(&self) -> Result<Vec<ApiOriginGrant>, EngineError> {
        let (_root, project_key) = self.api_context().await?;
        let mut grants = self.api_origin_grants(&project_key)?;
        grants.sort_by_key(|left| std::cmp::Reverse(left.approved_at_ms));
        Ok(grants)
    }

    pub async fn api_revoke_origin(
        &self,
        origin: &str,
    ) -> Result<Vec<ApiOriginGrant>, EngineError> {
        let (_root, project_key) = self.api_context().await?;
        let mut grants = self.api_origin_grants(&project_key)?;
        grants.retain(|grant| grant.origin != origin);
        self.api_write_origin_grants(&project_key, &grants)?;
        grants.sort_by_key(|left| std::cmp::Reverse(left.approved_at_ms));
        Ok(grants)
    }
}
