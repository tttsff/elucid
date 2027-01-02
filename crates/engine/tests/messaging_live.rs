use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use engine::{AiProviderInput, Engine, MessagingPlatformInput};
use engine_ai::ProviderKind;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::tempdir;

#[derive(Default)]
struct FakeTelegram {
    updates: VecDeque<Value>,
    sent: Vec<Value>,
    callback_answers: Vec<Value>,
    next_id: i64,
}

async fn fake_telegram_handler(
    State(state): State<Arc<Mutex<FakeTelegram>>>,
    uri: Uri,
    body: Bytes,
) -> Response {
    let path = uri.path();
    if path.ends_with("/getUpdates") {
        let deadline = Instant::now() + Duration::from_millis(150);
        loop {
            let updates = {
                let mut state = state.lock().unwrap();
                state.updates.drain(..).collect::<Vec<_>>()
            };
            if !updates.is_empty() {
                return Json(json!({ "ok": true, "result": updates })).into_response();
            }
            if Instant::now() >= deadline {
                return Json(json!({ "ok": true, "result": [] })).into_response();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    if path.ends_with("/sendMessage") {
        let payload: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let mut state = state.lock().unwrap();
        state.sent.push(payload);
        state.next_id += 1;
        let id = state.next_id;
        return Json(json!({ "ok": true, "result": { "message_id": id } })).into_response();
    }
    if path.ends_with("/sendChatAction") {
        return Json(json!({ "ok": true, "result": true })).into_response();
    }
    if path.ends_with("/answerCallbackQuery") {
        let payload: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        state.lock().unwrap().callback_answers.push(payload);
        return Json(json!({ "ok": true, "result": true })).into_response();
    }
    (axum::http::StatusCode::NOT_FOUND, "not found").into_response()
}

struct FakeServer {
    base: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn spawn_telegram() -> (FakeServer, Arc<Mutex<FakeTelegram>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(FakeTelegram::default()));
    let app = Router::new()
        .fallback(any(fake_telegram_handler))
        .with_state(Arc::clone(&state));
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (
        FakeServer {
            base: format!("http://{address}"),
            task,
        },
        state,
    )
}

struct FakeProvider {
    base: String,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
struct ProviderState {
    requests: Vec<Value>,
    answers: VecDeque<String>,
}

impl Drop for FakeProvider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn fake_provider_handler(
    State(state): State<Arc<Mutex<ProviderState>>>,
    _method: Method,
    body: Bytes,
) -> Response {
    let answer = {
        let mut state = state.lock().unwrap();
        if let Ok(payload) = serde_json::from_slice::<Value>(&body) {
            state.requests.push(payload);
        }
        state
            .answers
            .pop_front()
            .unwrap_or_else(|| "Hello from mobile!".to_owned())
    };
    let sse = format!(
        "data: {}\n\ndata: [DONE]\n\n",
        json!({"choices": [{"delta": {"content": answer}}]})
    );
    ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
}

async fn spawn_provider_with(answers: Vec<String>) -> (FakeProvider, Arc<Mutex<ProviderState>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(ProviderState {
        requests: Vec::new(),
        answers: VecDeque::from(answers),
    }));
    let app = Router::new()
        .fallback(any(fake_provider_handler))
        .with_state(Arc::clone(&state));
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (
        FakeProvider {
            base: format!("http://{address}/v1"),
            task,
        },
        state,
    )
}

async fn spawn_provider() -> (FakeProvider, Arc<Mutex<ProviderState>>) {
    spawn_provider_with(Vec::new()).await
}

fn incoming_update(
    update_id: i64,
    message_id: i64,
    user_id: i64,
    chat_id: i64,
    text: &str,
) -> Value {
    json!({
        "update_id": update_id,
        "message": {
            "message_id": message_id,
            "from": {
                "id": user_id,
                "is_bot": false,
                "first_name": format!("User {user_id}"),
                "username": format!("user{user_id}")
            },
            "chat": {
                "id": chat_id,
                "type": "private",
                "first_name": format!("User {user_id}")
            },
            "text": text
        }
    })
}

fn sent_texts(state: &Arc<Mutex<FakeTelegram>>) -> Vec<String> {
    state
        .lock()
        .unwrap()
        .sent
        .iter()
        .filter_map(|payload| payload.get("text").and_then(Value::as_str))
        .map(str::to_owned)
        .collect()
}

async fn wait_until<F: Fn() -> bool>(label: &str, timeout: Duration, condition: F) {
    let deadline = Instant::now() + timeout;
    loop {
        if condition() {
            return;
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for {label}");
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn telegram_round_trip_session_commands_and_pairing() {
    let (telegram, telegram_state) = spawn_telegram().await;
    let (provider, provider_state) = spawn_provider().await;

    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    std::fs::create_dir_all(project.path().join("src")).unwrap();
    std::fs::write(
        project.path().join("src/main.rs"),
        "fn main() { println!(\"hi\"); }\n",
    )
    .unwrap();
    let engine = Engine::new(&data.path().join("data")).unwrap();
    engine.open_project(project.path()).await.unwrap();
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("local-test".to_owned()),
            name: "Local test".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: provider.base.clone(),
            model: "local-test-model".to_owned(),
            timeout_ms: 5_000,
            context_tokens: 16_000,
            is_default: true,
        })
        .unwrap();

    let mut settings = std::collections::BTreeMap::new();
    settings.insert("bot_token".to_owned(), "123:test-token".to_owned());
    settings.insert("allowed_users".to_owned(), "42".to_owned());
    settings.insert("api_base".to_owned(), telegram.base.clone());
    engine
        .messaging_save_platform(
            "telegram",
            MessagingPlatformInput {
                enabled: true,
                settings,
            },
        )
        .await
        .unwrap();
    let status = engine.messaging_set_enabled(true).await.unwrap();
    assert!(status.running);
    let telegram_status = status
        .platforms
        .iter()
        .find(|platform| platform.id == "telegram")
        .unwrap();
    assert!(telegram_status.configured);
    wait_until("telegram adapter connected", Duration::from_secs(5), || {
        engine
            .messaging_status()
            .platforms
            .iter()
            .find(|platform| platform.id == "telegram")
            .is_some_and(|platform| platform.state == "connected")
    })
    .await;

    // A paired user's message runs a real agent turn and returns its reply.
    {
        let mut state = telegram_state.lock().unwrap();
        state
            .updates
            .push_back(incoming_update(1, 10, 42, 77, "Check the project"));
    }
    wait_until("assistant reply", Duration::from_secs(15), || {
        sent_texts(&telegram_state)
            .iter()
            .any(|text| text.contains("Hello from mobile!"))
    })
    .await;
    {
        let state = provider_state.lock().unwrap();
        assert!(!state.requests.is_empty());
        let serialized = serde_json::to_string(&state.requests[0]).unwrap();
        assert!(serialized.contains("Check the project"), "{serialized}");
    }
    let sessions = engine.agent_sessions().await.unwrap();
    assert_eq!(sessions.len(), 1, "one chat-created session");
    assert_eq!(sessions[0].title, "Check the project");
    assert_eq!(sessions[0].mode, engine::AgentMode::Build);

    // Slash commands work from the phone.
    {
        let mut state = telegram_state.lock().unwrap();
        state
            .updates
            .push_back(incoming_update(2, 11, 42, 77, "/status"));
    }
    wait_until("status command reply", Duration::from_secs(10), || {
        sent_texts(&telegram_state)
            .iter()
            .any(|text| text.contains("Session:") && text.contains("Mode:"))
    })
    .await;
    {
        let mut state = telegram_state.lock().unwrap();
        state
            .updates
            .push_back(incoming_update(3, 12, 42, 77, "/new"));
    }
    wait_until("new session command", Duration::from_secs(10), || {
        sent_texts(&telegram_state)
            .iter()
            .any(|text| text.contains("New session started"))
    })
    .await;
    assert_eq!(engine.agent_sessions().await.unwrap().len(), 2);
    {
        let mut state = telegram_state.lock().unwrap();
        state
            .updates
            .push_back(incoming_update(4, 15, 42, 77, "/permissions edits"));
    }
    wait_until("permissions command", Duration::from_secs(10), || {
        sent_texts(&telegram_state)
            .iter()
            .any(|text| text.contains("Permissions set to auto-accept edits"))
    })
    .await;

    // An unknown sender gets a pairing code; approving it grants access.
    {
        let mut state = telegram_state.lock().unwrap();
        state
            .updates
            .push_back(incoming_update(5, 13, 99, 88, "hello from another phone"));
    }
    wait_until("pairing code reply", Duration::from_secs(10), || {
        sent_texts(&telegram_state)
            .iter()
            .any(|text| text.contains("Pairing code:"))
    })
    .await;
    let pairing_text = sent_texts(&telegram_state)
        .into_iter()
        .find(|text| text.contains("Pairing code:"))
        .unwrap();
    let code = pairing_text
        .split("Pairing code: `")
        .nth(1)
        .and_then(|rest| rest.split('`').next())
        .expect("pairing code in reply")
        .to_owned();
    assert_eq!(code.len(), 8);
    let status = engine.messaging_status();
    assert_eq!(status.pairing.pending.len(), 1);
    assert_eq!(status.pairing.pending[0].platform, "telegram");
    assert_eq!(status.pairing.pending[0].user_id, "99");
    engine.messaging_decide_pairing(&code, true).unwrap();
    let status = engine.messaging_status();
    assert!(status.pairing.pending.is_empty());
    assert_eq!(status.pairing.allowed.len(), 1);
    assert_eq!(status.pairing.allowed[0].user_id, "99");

    let replies_before = sent_texts(&telegram_state)
        .iter()
        .filter(|text| text.contains("Hello from mobile!"))
        .count();
    {
        let mut state = telegram_state.lock().unwrap();
        state
            .updates
            .push_back(incoming_update(6, 14, 99, 88, "now I can work too"));
    }
    wait_until("paired second user reply", Duration::from_secs(15), || {
        sent_texts(&telegram_state)
            .iter()
            .filter(|text| text.contains("Hello from mobile!"))
            .count()
            > replies_before
    })
    .await;

    engine.messaging_set_enabled(false).await.unwrap();
    assert!(!engine.messaging_status().running);
}

#[tokio::test(flavor = "multi_thread")]
async fn telegram_approval_button_completes_a_write_turn() {
    let (telegram, telegram_state) = spawn_telegram().await;
    let tool_block = json!({
        "tool": "write_file",
        "arguments": {
            "path": "src/main.rs",
            "content": "fn main() { println!(\"updated from phone\"); }\n"
        }
    });
    let first = format!("I will update the file.\n```engine-tool\n{tool_block}\n```");
    let (provider, _provider_state) =
        spawn_provider_with(vec![first, "The file is updated.".to_owned()]).await;

    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    std::fs::create_dir_all(project.path().join("src")).unwrap();
    std::fs::write(
        project.path().join("src/main.rs"),
        "fn main() { println!(\"old\"); }\n",
    )
    .unwrap();
    let engine = Engine::new(&data.path().join("data")).unwrap();
    engine.open_project(project.path()).await.unwrap();
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("local-test".to_owned()),
            name: "Local test".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: provider.base.clone(),
            model: "local-test-model".to_owned(),
            timeout_ms: 5_000,
            context_tokens: 16_000,
            is_default: true,
        })
        .unwrap();
    let mut settings = std::collections::BTreeMap::new();
    settings.insert("bot_token".to_owned(), "123:test-token".to_owned());
    settings.insert("allowed_users".to_owned(), "42".to_owned());
    settings.insert("api_base".to_owned(), telegram.base.clone());
    engine
        .messaging_save_platform(
            "telegram",
            MessagingPlatformInput {
                enabled: true,
                settings,
            },
        )
        .await
        .unwrap();
    engine.messaging_set_enabled(true).await.unwrap();
    wait_until("telegram connected", Duration::from_secs(5), || {
        engine
            .messaging_status()
            .platforms
            .iter()
            .find(|platform| platform.id == "telegram")
            .is_some_and(|platform| platform.state == "connected")
    })
    .await;

    telegram_state
        .lock()
        .unwrap()
        .updates
        .push_back(incoming_update(1, 10, 42, 77, "Update main.rs"));
    wait_until("approval prompt", Duration::from_secs(15), || {
        sent_texts(&telegram_state)
            .iter()
            .any(|text| text.contains("Approval needed for write_file"))
    })
    .await;
    let callback_data = {
        let state = telegram_state.lock().unwrap();
        state
            .sent
            .iter()
            .find(|payload| {
                payload
                    .get("text")
                    .and_then(Value::as_str)
                    .is_some_and(|text| text.contains("Approval needed for write_file"))
            })
            .and_then(|payload| payload.pointer("/reply_markup/inline_keyboard/0/0/callback_data"))
            .and_then(Value::as_str)
            .expect("approval button callback data")
            .to_owned()
    };
    assert!(callback_data.starts_with("ap:"), "{callback_data}");
    telegram_state.lock().unwrap().updates.push_back(json!({
        "update_id": 2,
        "callback_query": {
            "id": "callback-1",
            "from": {"id": 42, "is_bot": false, "username": "user42"},
            "message": {"message_id": 10, "chat": {"id": 77, "type": "private"}},
            "data": callback_data
        }
    }));
    wait_until("approved final answer", Duration::from_secs(15), || {
        sent_texts(&telegram_state)
            .iter()
            .any(|text| text.contains("The file is updated."))
    })
    .await;
    wait_until("callback acknowledged", Duration::from_secs(5), || {
        !telegram_state.lock().unwrap().callback_answers.is_empty()
    })
    .await;
    let content = std::fs::read_to_string(project.path().join("src/main.rs")).unwrap();
    assert!(content.contains("updated from phone"), "{content}");
    engine.messaging_set_enabled(false).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn bridge_http_inbound_and_outbox_round_trip() {
    let (provider, _provider_state) = spawn_provider().await;
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    std::fs::write(project.path().join("README.md"), "# Bridge test\n").unwrap();
    let engine = Engine::new(&data.path().join("data")).unwrap();
    engine.open_project(project.path()).await.unwrap();
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("local-test".to_owned()),
            name: "Local test".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: provider.base.clone(),
            model: "local-test-model".to_owned(),
            timeout_ms: 5_000,
            context_tokens: 16_000,
            is_default: true,
        })
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let mut settings = std::collections::BTreeMap::new();
    settings.insert("listen_port".to_owned(), port.to_string());
    settings.insert("token".to_owned(), "bridge-secret".to_owned());
    engine
        .messaging_save_platform(
            "bridge",
            MessagingPlatformInput {
                enabled: true,
                settings,
            },
        )
        .await
        .unwrap();
    engine.messaging_set_enabled(true).await.unwrap();
    wait_until("bridge listener", Duration::from_secs(5), || {
        engine
            .messaging_status()
            .platforms
            .iter()
            .find(|platform| platform.id == "bridge")
            .is_some_and(|platform| platform.state == "connected")
    })
    .await;
    let client = reqwest::Client::new();
    let base = format!("http://127.0.0.1:{port}");
    let unauthorized = client
        .post(format!("{base}/v1/message"))
        .json(&json!({"text": "no token"}))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), reqwest::StatusCode::UNAUTHORIZED);
    let inbound = client
        .post(format!("{base}/v1/message"))
        .bearer_auth("bridge-secret")
        .json(&json!({
            "conversation_id": "phone",
            "sender_id": "me",
            "sender_name": "Phone",
            "text": "Hello through the bridge"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(inbound.status(), reqwest::StatusCode::OK);
    let deadline = Instant::now() + Duration::from_secs(15);
    let answer = loop {
        let response = client
            .get(format!("{base}/v1/outbox"))
            .bearer_auth("bridge-secret")
            .send()
            .await
            .unwrap();
        let body: Value = response.json().await.unwrap();
        if let Some(messages) = body.get("messages").and_then(Value::as_array)
            && let Some(text) = messages
                .iter()
                .filter_map(|message| message.get("text").and_then(Value::as_str))
                .find(|text| text.contains("Hello from mobile!"))
        {
            break text.to_owned();
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for bridge outbox reply");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert!(answer.contains("Hello from mobile!"));
    engine.messaging_set_enabled(false).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn telegram_schedule_command_runs_task_and_replies_to_chat() {
    let (telegram, telegram_state) = spawn_telegram().await;
    let (provider, provider_state) =
        spawn_provider_with(vec!["Scheduled phone digest: all clear.".to_owned()]).await;

    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    std::fs::write(project.path().join("TODO.md"), "- ship 0.11\n").unwrap();
    let engine = Engine::new(&data.path().join("data")).unwrap();
    engine.open_project(project.path()).await.unwrap();
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("local-test".to_owned()),
            name: "Local test".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: provider.base.clone(),
            model: "local-test-model".to_owned(),
            timeout_ms: 5_000,
            context_tokens: 16_000,
            is_default: true,
        })
        .unwrap();
    let mut settings = std::collections::BTreeMap::new();
    settings.insert("bot_token".to_owned(), "123:test-token".to_owned());
    settings.insert("allowed_users".to_owned(), "42".to_owned());
    settings.insert("api_base".to_owned(), telegram.base.clone());
    engine
        .messaging_save_platform(
            "telegram",
            MessagingPlatformInput {
                enabled: true,
                settings,
            },
        )
        .await
        .unwrap();
    engine.messaging_set_enabled(true).await.unwrap();
    wait_until("telegram adapter connected", Duration::from_secs(5), || {
        engine
            .messaging_status()
            .platforms
            .iter()
            .find(|platform| platform.id == "telegram")
            .is_some_and(|platform| platform.state == "connected")
    })
    .await;

    {
        let mut state = telegram_state.lock().unwrap();
        state.updates.push_back(incoming_update(
            1,
            20,
            42,
            77,
            "/schedule every weekday at 9 | Review open TODOs and summarize them",
        ));
    }
    wait_until("schedule confirmation", Duration::from_secs(10), || {
        sent_texts(&telegram_state)
            .iter()
            .any(|text| text.contains("Scheduled") && text.contains("every weekday at 9"))
    })
    .await;
    let tasks = engine.list_agent_tasks().unwrap();
    assert_eq!(tasks.len(), 1);
    let task = &tasks[0];
    assert_eq!(task.when, "every weekday at 9");
    assert_eq!(task.prompt, "Review open TODOs and summarize them");
    assert_eq!(task.repeat, "weekdays");
    let delivery = task.deliver_to.clone().expect("delivery target saved");
    assert_eq!(delivery.platform, "telegram");
    assert_eq!(delivery.conversation_id, "77");

    let fired = engine.run_due_agent_tasks_at(task.next_at_ms + 1_000).await;
    assert_eq!(fired.len(), 1, "{fired:?}");
    assert_eq!(fired[0].status, "ok", "{fired:?}");
    assert_eq!(fired[0].output, "Scheduled phone digest: all clear.");
    wait_until(
        "scheduled result delivered to chat",
        Duration::from_secs(10),
        || {
            sent_texts(&telegram_state)
                .iter()
                .any(|text| text.contains("Scheduled phone digest: all clear."))
        },
    )
    .await;
    assert!(
        sent_texts(&telegram_state)
            .iter()
            .any(|text| text.contains("Review open TODOs and summarize them")),
        "delivery includes the task title"
    );
    {
        let state = provider_state.lock().unwrap();
        let serialized = serde_json::to_string(&state.requests).unwrap();
        assert!(
            serialized.contains("Review open TODOs and summarize them"),
            "{serialized}"
        );
    }
    // Recurring tasks stay scheduled and advance their next run.
    let remaining = engine.list_agent_tasks().unwrap();
    assert_eq!(remaining.len(), 1);
    assert!(remaining[0].next_at_ms > task.next_at_ms + 1_000);
    assert_eq!(remaining[0].last_status.as_deref(), Some("ok"));

    {
        let mut state = telegram_state.lock().unwrap();
        state
            .updates
            .push_back(incoming_update(2, 21, 42, 77, "/tasks"));
    }
    wait_until("tasks list", Duration::from_secs(10), || {
        sent_texts(&telegram_state).iter().any(|text| {
            text.contains("Scheduled agent tasks (1)") && text.contains("every weekday at 9")
        })
    })
    .await;
    {
        let mut state = telegram_state.lock().unwrap();
        state.updates.push_back(incoming_update(
            3,
            22,
            42,
            77,
            &format!("/tasks cancel {}", &remaining[0].id[..8]),
        ));
    }
    wait_until("task removal", Duration::from_secs(10), || {
        sent_texts(&telegram_state)
            .iter()
            .any(|text| text.contains("Removed scheduled task"))
    })
    .await;
    assert!(engine.list_agent_tasks().unwrap().is_empty());
    engine.messaging_set_enabled(false).await.unwrap();
}
