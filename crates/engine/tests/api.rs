use engine::{
    AddressClass, ApiCollection, ApiHttpHeader, ApiPrepareInput, ApiRequestInput, ApiSavedRequest,
    ApiVariable, ApiWorkspace, ApiWorkspaceSaveInput, Engine,
};
use std::sync::{Arc, Mutex};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn project_engine() -> (tempfile::TempDir, Engine) {
    let root = tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/app.js"), "export const value = 1\n").unwrap();
    let engine = Engine::new(&root.path().join("data")).unwrap();
    engine.open_project(&project).await.unwrap();
    (root, engine)
}

fn workspace_with_request() -> ApiWorkspace {
    ApiWorkspace {
        version: 1,
        collections: vec![ApiCollection {
            id: "collection-1".to_owned(),
            name: "Requests".to_owned(),
            requests: vec![ApiSavedRequest {
                id: "request-1".to_owned(),
                name: "List items".to_owned(),
                method: "GET".to_owned(),
                url: "{{baseUrl}}/v1/items".to_owned(),
                headers: vec![ApiHttpHeader {
                    name: "X-Test".to_owned(),
                    value: "yes".to_owned(),
                }],
                body: None,
                source_spec: None,
            }],
        }],
        variables: vec![ApiVariable {
            name: "baseUrl".to_owned(),
            value: Some("http://127.0.0.1:1".to_owned()),
            secret: false,
        }],
    }
}

async fn json_server(
    body: &'static str,
) -> (String, Arc<Mutex<Vec<u8>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_by_server = Arc::clone(&captured);
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let handle = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = Vec::new();
        let mut chunk = [0_u8; 4096];
        let header_end = loop {
            let read = socket.read(&mut chunk).await.unwrap();
            assert!(read > 0, "client closed before headers");
            buffer.extend_from_slice(&chunk[..read]);
            if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                break position + 4;
            }
        };
        let headers = String::from_utf8_lossy(&buffer[..header_end]).to_string();
        let length = headers
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .and_then(|value| value.trim().parse::<usize>().ok())
            })
            .unwrap_or(0);
        while buffer.len() < header_end + length {
            let read = socket.read(&mut chunk).await.unwrap();
            assert!(read > 0, "client closed before body");
            buffer.extend_from_slice(&chunk[..read]);
        }
        *captured_by_server.lock().unwrap() = buffer;
        socket.write_all(response.as_bytes()).await.unwrap();
        socket.flush().await.unwrap();
    });
    (format!("http://{address}"), captured, handle)
}

fn prepare_input(base_url: &str, variables: Vec<ApiVariable>, title: &str) -> ApiPrepareInput {
    ApiPrepareInput {
        request: ApiRequestInput {
            method: "GET".to_owned(),
            url: format!("{base_url}/v1/items?token={{{{apiToken}}}}"),
            headers: vec![ApiHttpHeader {
                name: "X-Test".to_owned(),
                value: "yes".to_owned(),
            }],
            body: None,
        },
        variables,
        title: Some(title.to_owned()),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn api_workspace_load_save_and_secret_absorption() {
    let (root, engine) = project_engine().await;
    let empty = engine.api_workspace().await.unwrap();
    assert!(!empty.exists);
    assert!(empty.file_hash.is_none());

    let mut workspace = workspace_with_request();
    workspace.variables.push(ApiVariable {
        name: "apiToken".to_owned(),
        value: Some("test-secret-value".to_owned()),
        secret: true,
    });
    let saved = engine
        .api_save_workspace(ApiWorkspaceSaveInput {
            workspace,
            expected_hash: None,
        })
        .await
        .unwrap();
    assert!(saved.exists);
    assert!(saved.file_hash.is_some());
    let file =
        std::fs::read_to_string(root.path().join("project/.engine/api/workspace.json")).unwrap();
    assert!(!file.contains("test-secret-value"));
    let token = saved
        .workspace
        .variables
        .iter()
        .find(|variable| variable.name == "apiToken")
        .unwrap();
    assert!(token.secret);
    assert!(token.value.is_none());
    assert!(
        saved
            .secrets
            .iter()
            .any(|status| status.name == "apiToken" && status.present)
    );

    let loaded = engine.api_workspace().await.unwrap();
    assert_eq!(loaded.workspace, saved.workspace);
    assert!(loaded.exists);

    let stale = engine
        .api_save_workspace(ApiWorkspaceSaveInput {
            workspace: loaded.workspace.clone(),
            expected_hash: Some("stale-hash".to_owned()),
        })
        .await;
    assert!(stale.is_err(), "stale workspace writes must be refused");

    engine.api_clear_secret("apiToken").await.unwrap();
    let cleared = engine.api_workspace().await.unwrap();
    let status = cleared
        .secrets
        .iter()
        .find(|status| status.name == "apiToken")
        .unwrap();
    assert!(!status.present);
}

#[tokio::test(flavor = "multi_thread")]
async fn api_prepare_requires_origin_approval_and_records_redacted_history() {
    let (server, captured, server_task) = json_server(r#"{"items":[1,2]}"#).await;
    let (_root, engine) = project_engine().await;
    let variables = vec![
        ApiVariable {
            name: "baseUrl".to_owned(),
            value: Some(server.clone()),
            secret: false,
        },
        ApiVariable {
            name: "apiToken".to_owned(),
            value: Some("test-secret-value".to_owned()),
            secret: true,
        },
    ];
    engine
        .api_save_workspace(ApiWorkspaceSaveInput {
            workspace: ApiWorkspace {
                version: 1,
                collections: Vec::new(),
                variables: variables.clone(),
            },
            expected_hash: None,
        })
        .await
        .unwrap();

    let prepared = engine
        .api_prepare_request(prepare_input(&server, variables.clone(), "List items"))
        .await
        .unwrap();
    assert!(prepared.requires_approval);
    assert!(
        prepared
            .address_classes
            .iter()
            .any(|class| class.class == AddressClass::Loopback)
    );
    assert!(prepared.warnings.is_empty());

    let error = engine
        .api_execute_prepared(&prepared.prepared_id)
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("approval is required"),
        "{error}"
    );

    let approved = engine
        .api_approve_prepared(&prepared.prepared_id)
        .await
        .unwrap();
    assert!(!approved.requires_approval);
    let grants = engine.api_trusted_origins().await.unwrap();
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].origin, prepared.origin);
    assert!(grants[0].classes.contains(&AddressClass::Loopback));

    let response = engine
        .api_execute_prepared(&prepared.prepared_id)
        .await
        .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body_text.as_deref(), Some(r#"{"items":[1,2]}"#));
    assert!(response.final_url.contains("token=[redacted]"));
    let raw = String::from_utf8_lossy(&captured.lock().unwrap()).to_ascii_lowercase();
    assert!(raw.starts_with("get /v1/items?token=test-secret-value http/1.1"));
    assert!(raw.contains("x-test: yes"));
    server_task.await.unwrap();

    let history = engine.api_history().await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].method, "GET");
    assert_eq!(history[0].status, Some(200));
    assert_eq!(history[0].title.as_deref(), Some("List items"));
    assert!(!history[0].url.contains("test-secret-value"));
    assert!(history[0].url.contains("token=[redacted]"));
    assert!(history[0].success);

    let second = engine.api_execute_prepared(&prepared.prepared_id).await;
    assert!(second.is_err(), "a prepared request is one-shot");

    let next = engine
        .api_prepare_request(prepare_input(&server, variables.clone(), "Repeat"))
        .await
        .unwrap();
    assert!(
        !next.requires_approval,
        "an existing origin grant should cover the same classes"
    );
    drop(next);

    let remaining = engine.api_revoke_origin(&prepared.origin).await.unwrap();
    assert!(remaining.is_empty());
    let after_revoke = engine
        .api_prepare_request(prepare_input(&server, variables.clone(), "Again"))
        .await
        .unwrap();
    assert!(
        after_revoke.requires_approval,
        "revoking an origin grant must require fresh approval"
    );
    engine.api_clear_secret("apiToken").await.unwrap();
    engine.api_clear_history().await.unwrap();
    assert!(engine.api_history().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn literal_sensitive_headers_are_not_written_to_the_workspace() {
    let (_root, engine) = project_engine().await;
    let mut workspace = workspace_with_request();
    workspace.collections[0].requests[0]
        .headers
        .push(ApiHttpHeader {
            name: "Authorization".to_owned(),
            value: "Bearer literal-secret".to_owned(),
        });
    let error = engine
        .api_save_workspace(ApiWorkspaceSaveInput {
            workspace,
            expected_hash: None,
        })
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("sensitive header Authorization"),
        "{error}"
    );
}

const OPENAPI_SPEC: &str = r#"
openapi: 3.1.0
info:
  title: Pet API
  version: 1.0.0
servers:
  - url: http://127.0.0.1:18099/v1
security:
  - bearerAuth: []
paths:
  /pets/{petId}:
    parameters:
      - $ref: '#/components/parameters/PetId'
    get:
      operationId: getPet
      parameters:
        - name: filter
          in: query
          required: true
          schema:
            type: string
        - name: X-Trace
          in: header
          required: false
          schema:
            type: string
            example: trace-1
      responses:
        '200':
          description: ok
    post:
      operationId: updatePet
      requestBody:
        required: true
        content:
          application/json:
            schema:
              type: object
              properties:
                name:
                  type: string
                  example: Fido
                age:
                  type: integer
      responses:
        '200':
          description: ok
components:
  parameters:
    PetId:
      name: petId
      in: path
      required: true
      schema:
        type: string
  securitySchemes:
    bearerAuth:
      type: http
      scheme: bearer
"#;

const SWAGGER_SPEC: &str = r#"
swagger: '2.0'
info:
  title: Legacy API
  version: '1.0'
paths:
  /legacy:
    get:
      responses:
        '200':
          description: ok
"#;

const EXTERNAL_REF_SPEC: &str = r#"
openapi: 3.1.0
info:
  title: External
  version: '1'
paths:
  /x:
    get:
      responses:
        '200':
          description: ok
          content:
            application/json:
              schema:
                $ref: 'https://example.com/schema.json'
"#;

#[tokio::test(flavor = "multi_thread")]
async fn openapi_docs_and_import_generate_saveable_requests() {
    let (root, engine) = project_engine().await;
    let project = root.path().join("project");
    std::fs::write(project.join("openapi.yaml"), OPENAPI_SPEC).unwrap();

    let view = engine.api_spec_view("openapi.yaml").await.unwrap();
    assert_eq!(view.title, "Pet API");
    assert_eq!(view.spec_version, "3.1.0");
    assert_eq!(view.kind, "openapi");
    assert_eq!(view.operation_count, 2);
    assert!(view.spec.get("paths").is_some());

    let import = engine.api_import_openapi("openapi.yaml").await.unwrap();
    assert_eq!(import.collection_name, "Pet API");
    assert_eq!(import.report.operation_count, 2);
    assert_eq!(import.report.request_count, 2);
    assert_eq!(import.requests.len(), 2);
    assert_eq!(import.report.skipped.len(), 0);
    assert_eq!(
        import.report.missing_variables,
        vec!["bearerAuth", "filter", "petId"]
    );
    let get = import
        .requests
        .iter()
        .find(|request| request.name == "getPet")
        .unwrap();
    assert_eq!(get.method, "GET");
    assert_eq!(
        get.url,
        "http://127.0.0.1:18099/v1/pets/{{petId}}?filter={{filter}}"
    );
    assert_eq!(get.source_spec.as_deref(), Some("openapi.yaml"));
    assert_eq!(
        get.headers
            .iter()
            .find(|header| header.name == "Authorization")
            .map(|header| header.value.as_str()),
        Some("Bearer {{bearerAuth}}")
    );
    assert_eq!(
        get.headers
            .iter()
            .find(|header| header.name == "X-Trace")
            .map(|header| header.value.as_str()),
        Some("trace-1")
    );
    let post = import
        .requests
        .iter()
        .find(|request| request.name == "updatePet")
        .unwrap();
    assert_eq!(post.method, "POST");
    let body = post.body.as_deref().unwrap_or("");
    assert!(body.contains("\"name\": \"Fido\""), "{body}");
    assert!(body.contains("\"age\": 0"), "{body}");
    assert_eq!(
        post.headers
            .iter()
            .find(|header| header.name == "Content-Type")
            .map(|header| header.value.as_str()),
        Some("application/json")
    );
    assert_eq!(
        import.suggested_variables,
        vec![
            ApiVariable {
                name: "bearerAuth".to_owned(),
                value: None,
                secret: true,
            },
            ApiVariable {
                name: "filter".to_owned(),
                value: None,
                secret: false,
            },
            ApiVariable {
                name: "petId".to_owned(),
                value: None,
                secret: false,
            },
        ]
    );

    let saved = engine
        .api_save_workspace(ApiWorkspaceSaveInput {
            workspace: ApiWorkspace {
                version: 1,
                collections: vec![ApiCollection {
                    id: "imported".to_owned(),
                    name: import.collection_name.clone(),
                    requests: import.requests,
                }],
                variables: import.suggested_variables,
            },
            expected_hash: None,
        })
        .await
        .unwrap();
    assert_eq!(saved.workspace.collections[0].requests.len(), 2);
    assert_eq!(saved.workspace.variables.len(), 3);
    assert!(
        saved
            .secrets
            .iter()
            .any(|status| status.name == "bearerAuth" && !status.present)
    );

    let get_request = saved.workspace.collections[0]
        .requests
        .iter()
        .find(|request| request.name == "getPet")
        .unwrap();
    let error = engine
        .api_prepare_request(ApiPrepareInput {
            request: ApiRequestInput {
                method: get_request.method.clone(),
                url: get_request.url.clone(),
                headers: get_request.headers.clone(),
                body: get_request.body.clone(),
            },
            variables: saved.workspace.variables,
            title: Some(get_request.name.clone()),
        })
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("variable petId is not set"),
        "{error}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn swagger_docs_render_but_import_is_rejected() {
    let (root, engine) = project_engine().await;
    let project = root.path().join("project");
    std::fs::write(project.join("swagger.yaml"), SWAGGER_SPEC).unwrap();
    let view = engine.api_spec_view("swagger.yaml").await.unwrap();
    assert_eq!(view.kind, "swagger");
    assert_eq!(view.title, "Legacy API");
    assert_eq!(view.operation_count, 1);
    let error = engine.api_import_openapi("swagger.yaml").await.unwrap_err();
    assert!(error.to_string().contains("OpenAPI 3.x"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn openapi_external_refs_are_rejected() {
    let (root, engine) = project_engine().await;
    let project = root.path().join("project");
    std::fs::write(project.join("external.yaml"), EXTERNAL_REF_SPEC).unwrap();
    let error = engine.api_spec_view("external.yaml").await.unwrap_err();
    assert!(error.to_string().contains("external $ref"), "{error}");
}
