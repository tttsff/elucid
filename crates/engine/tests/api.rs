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
                checks: Vec::new(),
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

fn check(
    id: &str,
    target: engine::ApiCheckTarget,
    property: &str,
    operator: engine::ApiCheckOperator,
    expected: &str,
) -> engine::ApiCheck {
    engine::ApiCheck {
        id: id.to_owned(),
        target,
        property: property.to_owned(),
        operator,
        expected: expected.to_owned(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn checks_are_saved_with_requests_and_evaluated_after_sending() {
    use engine::{ApiCheckOperator as Op, ApiCheckTarget as Target};
    let (server, _captured, server_task) =
        json_server(r#"{"items":[{"id":7,"name":"Ada"}],"token":"server-secret-77"}"#).await;
    let (root, engine) = project_engine().await;
    let mut workspace = workspace_with_request();
    workspace.variables[0].value = Some(server.clone());
    workspace.collections[0].requests[0].checks = vec![
        check("c1", Target::Status, "", Op::Equals, "2xx"),
        check("c2", Target::Header, "Content-Type", Op::Contains, "json"),
        check("c3", Target::Body, "items[0].name", Op::Equals, "Ada"),
        check("c4", Target::Body, "items[0].id", Op::Equals, "8"),
        check("c5", Target::ResponseTime, "", Op::LessThan, "10000"),
        check("c6", Target::Body, "token", Op::Equals, "{{apiToken}}"),
    ];
    workspace.variables.push(ApiVariable {
        name: "apiToken".to_owned(),
        value: Some("server-secret-77".to_owned()),
        secret: true,
    });
    let saved = engine
        .api_save_workspace(ApiWorkspaceSaveInput {
            workspace,
            expected_hash: None,
        })
        .await
        .unwrap();
    assert_eq!(saved.workspace.collections[0].requests[0].checks.len(), 6);
    let file =
        std::fs::read_to_string(root.path().join("project/.engine/api/workspace.json")).unwrap();
    assert!(file.contains("\"items[0].name\""), "{file}");

    let request = saved.workspace.collections[0].requests[0].clone();
    let input = || ApiPrepareInput {
        request: ApiRequestInput {
            method: request.method.clone(),
            url: request.url.clone(),
            headers: request.headers.clone(),
            body: request.body.clone(),
        },
        variables: saved.workspace.variables.clone(),
        title: Some(request.name.clone()),
    };
    let prepared = engine.api_prepare_request(input()).await.unwrap();
    engine
        .api_approve_prepared(&prepared.prepared_id)
        .await
        .unwrap();
    let result = engine
        .api_run_prepared(engine::ApiRunInput {
            prepared_id: prepared.prepared_id.clone(),
            checks: request.checks.clone(),
            variables: saved.workspace.variables.clone(),
        })
        .await
        .unwrap();
    server_task.await.unwrap();
    assert_eq!(result.response.status, 200);
    let outcomes = result
        .checks
        .iter()
        .map(|check| (check.id.as_str(), check.passed))
        .collect::<Vec<_>>();
    assert_eq!(
        outcomes,
        vec![
            ("c1", true),
            ("c2", true),
            ("c3", true),
            ("c4", false),
            ("c5", true),
            ("c6", true)
        ]
    );
    let failed = &result.checks[3];
    assert_eq!(failed.actual.as_deref(), Some("7"));
    assert_eq!(failed.label, "Body field items[0].id is 8");
    let shown = serde_json::to_string(&result.checks).unwrap();
    assert!(!shown.contains("server-secret-77"), "{shown}");

    // A check whose variable is missing fails before anything is sent.
    let prepared = engine.api_prepare_request(input()).await.unwrap();
    let error = engine
        .api_run_prepared(engine::ApiRunInput {
            prepared_id: prepared.prepared_id,
            checks: vec![check("c7", Target::Status, "", Op::Equals, "{{missing}}")],
            variables: saved.workspace.variables.clone(),
        })
        .await
        .unwrap_err();
    assert!(error.to_string().contains("missing"), "{error}");
    engine.api_clear_secret("apiToken").await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_requests_without_checks_still_load() {
    let (root, engine) = project_engine().await;
    let folder = root.path().join("project/.engine/api");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("workspace.json"),
        r#"{"version":1,"collections":[{"id":"c","name":"Old","requests":[{"id":"r","name":"Ping","method":"GET","url":"http://127.0.0.1:9/ping","headers":[],"body":null,"sourceSpec":null}]}],"variables":[]}"#,
    )
    .unwrap();
    let loaded = engine.api_workspace().await.unwrap();
    assert!(
        loaded.workspace.collections[0].requests[0]
            .checks
            .is_empty()
    );
    let saved = engine
        .api_save_workspace(ApiWorkspaceSaveInput {
            workspace: loaded.workspace,
            expected_hash: loaded.file_hash,
        })
        .await
        .unwrap();
    assert!(saved.exists);
    let file = std::fs::read_to_string(folder.join("workspace.json")).unwrap();
    assert!(!file.contains("checks"), "{file}");
}

#[tokio::test(flavor = "multi_thread")]
async fn curl_and_postman_imports_keep_secrets_out_of_the_project() {
    let (root, engine) = project_engine().await;
    let project = root.path().join("project");

    let curl = engine
        .api_import_curl(
            "curl 'http://127.0.0.1:18099/v1/orders?limit=5' -H 'Authorization: Bearer abc123def456ghi' -H 'Accept: application/json'",
        )
        .await
        .unwrap();
    assert_eq!(curl.requests.len(), 1);
    assert_eq!(curl.report.secrets, vec!["Authorization_secret"]);
    assert!(
        curl.variables
            .iter()
            .all(|variable| !variable.secret || variable.value.is_none())
    );
    let status = engine.api_workspace().await.unwrap();
    assert!(!status.exists, "an import does not write the workspace");

    std::fs::write(
        project.join("orders.postman_collection.json"),
        include_str!("fixtures/api/orders.postman_collection.json"),
    )
    .unwrap();
    let postman = engine
        .api_import_postman("orders.postman_collection.json")
        .await
        .unwrap();
    assert_eq!(postman.collection_name, "Orders API");
    assert_eq!(postman.requests.len(), 5);
    assert!(
        postman
            .report
            .warnings
            .iter()
            .any(|warning| warning.contains("scripts were skipped"))
    );
    let returned = serde_json::to_string(&postman).unwrap();
    for secret in [
        "correct horse",
        "ak_live",
        "abc123def456ghi",
        "monitor-pass",
    ] {
        assert!(!returned.contains(secret), "{secret} was returned");
    }

    // Saving the imported requests stores no secret value in the project.
    let saved = engine
        .api_save_workspace(ApiWorkspaceSaveInput {
            workspace: ApiWorkspace {
                version: 1,
                collections: vec![
                    ApiCollection {
                        id: "curl".to_owned(),
                        name: curl.collection_name,
                        requests: curl.requests,
                    },
                    ApiCollection {
                        id: "postman".to_owned(),
                        name: postman.collection_name,
                        requests: postman.requests,
                    },
                ],
                variables: curl
                    .variables
                    .into_iter()
                    .chain(postman.variables)
                    .collect(),
            },
            expected_hash: None,
        })
        .await
        .unwrap();
    for name in ["Authorization_secret", "password", "X-Api-Key"] {
        assert!(
            saved
                .secrets
                .iter()
                .any(|status| status.name == name && status.present),
            "{name} should be in the keychain: {:?}",
            saved.secrets
        );
        engine.api_clear_secret(name).await.unwrap();
    }
    let mut files = String::new();
    // The collection file itself is the user's; Elucid must not copy its secrets elsewhere.
    for entry in walk(&project) {
        if entry.ends_with("orders.postman_collection.json") {
            continue;
        }
        files.push_str(&std::fs::read_to_string(&entry).unwrap_or_default());
    }
    assert!(files.contains(".engine") || project.join(".engine/api/workspace.json").exists());
    for secret in ["correct horse", "ak_live", "abc123def456ghi"] {
        assert!(
            !files.contains(secret),
            "{secret} was written to the project"
        );
    }
    assert!(
        engine.api_import_postman("../outside.json").await.is_err(),
        "imports stay inside the project"
    );
}

fn walk(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}
