use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use engine::{AgentMode, AgentTaskInput, AiProviderInput, Engine};
use engine_ai::ProviderKind;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tempfile::tempdir;

#[derive(Default)]
struct ProviderState {
    answers: VecDeque<String>,
    requests: Vec<Value>,
}

async fn provider_handler(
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
            .unwrap_or_else(|| "Done.".to_owned())
    };
    let sse = format!(
        "data: {}\n\ndata: [DONE]\n\n",
        json!({"choices": [{"delta": {"content": answer}}]})
    );
    ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
}

struct Provider {
    base: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Provider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn spawn_provider(answers: Vec<String>) -> Provider {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(ProviderState {
        answers: VecDeque::from(answers),
        requests: Vec::new(),
    }));
    let app = Router::new()
        .fallback(any(provider_handler))
        .with_state(Arc::clone(&state));
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Provider {
        base: format!("http://{address}/v1"),
        task,
    }
}

async fn setup(answers: Vec<String>) -> (Engine, Provider, tempfile::TempDir, tempfile::TempDir) {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    std::fs::write(
        project.path().join("README.md"),
        "# Scheduled task live test\n",
    )
    .unwrap();
    let engine = Engine::new(&data.path().join("data")).unwrap();
    engine.open_project(project.path()).await.unwrap();
    let provider = spawn_provider(answers).await;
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
    (engine, provider, data, project)
}

fn task_input(when: &str, prompt: &str, title: &str) -> AgentTaskInput {
    AgentTaskInput {
        title: title.to_owned(),
        prompt: prompt.to_owned(),
        when: when.to_owned(),
        profile_id: None,
        consent_remote: true,
        deliver_to: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn scheduled_agent_tasks_run_advance_and_keep_their_sessions() {
    let (engine, _provider, _data, _project) = setup(vec![
        "First scheduled result.".to_owned(),
        "Daily digest result.".to_owned(),
        "Run now result.".to_owned(),
    ])
    .await;
    let root = engine.active_project_root().await.unwrap();

    let once = engine
        .add_agent_task(
            task_input("in 1 minutes", "Summarize the project", "Project summary"),
            &root,
        )
        .unwrap();
    assert_eq!(once.repeat, "once");
    assert_eq!(once.delay_minutes, Some(1));
    assert_eq!(once.title, "Project summary");
    assert!(once.next_at_ms > once.created_at_ms);
    assert_eq!(engine.list_agent_tasks().unwrap().len(), 1);

    assert!(
        engine
            .run_due_agent_tasks_at(once.next_at_ms - 1)
            .await
            .is_empty()
    );
    assert_eq!(engine.list_agent_tasks().unwrap().len(), 1);

    let fired = engine.run_due_agent_tasks_at(once.next_at_ms + 1).await;
    assert_eq!(fired.len(), 1);
    let run = &fired[0];
    assert_eq!(run.status, "ok", "{run:?}");
    assert_eq!(run.output, "First scheduled result.");
    assert_eq!(run.task_id, once.id);
    assert!(run.session_id.is_some());
    assert!(engine.list_agent_tasks().unwrap().is_empty());

    let session_id = run.session_id.clone().unwrap();
    let sessions = engine.agent_sessions().await.unwrap();
    let session = sessions
        .iter()
        .find(|session| session.id == session_id)
        .expect("scheduled run created a normal agent session");
    assert_eq!(session.title, "Scheduled: Project summary");
    assert_eq!(session.mode, AgentMode::Ask);
    let detail = engine.agent_session(&session_id).await.unwrap();
    assert!(
        detail
            .messages
            .iter()
            .any(|message| message.role == "assistant"
                && message.content.contains("First scheduled result.")),
        "{detail:?}"
    );

    let daily = engine
        .add_agent_task(
            task_input(
                "every day at 09:00",
                "Write the daily digest",
                "Daily digest",
            ),
            &root,
        )
        .unwrap();
    assert_eq!(daily.repeat, "daily");
    let fired = engine
        .run_due_agent_tasks_at(daily.next_at_ms + 1_000)
        .await;
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].status, "ok");
    assert_eq!(fired[0].output, "Daily digest result.");
    let remaining = engine.list_agent_tasks().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, daily.id);
    assert!(remaining[0].next_at_ms > daily.next_at_ms + 1_000);
    assert_eq!(remaining[0].last_status.as_deref(), Some("ok"));
    assert!(remaining[0].last_session_id.is_some());

    let runs = engine.agent_task_runs().unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].task_id, daily.id);

    let manual = engine
        .add_agent_task(
            task_input("in 30 minutes", "Check build status", "Build check"),
            &root,
        )
        .unwrap();
    let manual_run = engine.agent_task_run_now(&manual.id).await.unwrap();
    assert_eq!(manual_run.status, "ok");
    assert_eq!(manual_run.output, "Run now result.");
    let still_there = engine
        .list_agent_tasks()
        .unwrap()
        .into_iter()
        .find(|task| task.id == manual.id)
        .expect("run-now keeps the task scheduled");
    assert_eq!(still_there.last_status.as_deref(), Some("ok"));
    assert_eq!(engine.agent_task_runs().unwrap().len(), 3);

    assert!(engine.remove_agent_task(&manual.id).unwrap());
    assert!(!engine.remove_agent_task(&manual.id).unwrap());
    assert_eq!(engine.list_agent_tasks().unwrap().len(), 1);
    assert!(engine.remove_agent_task(&daily.id).unwrap());
    assert!(engine.list_agent_tasks().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_schedules_are_refused_without_saving_a_task() {
    let (engine, _provider, _data, _project) = setup(Vec::new()).await;
    let root = engine.active_project_root().await.unwrap();
    assert!(
        engine
            .add_agent_task(task_input("sometime soon", "Summarize", ""), &root)
            .is_err()
    );
    assert!(
        engine
            .add_agent_task(task_input("every day at 9", "", ""), &root)
            .is_err()
    );
    assert!(engine.list_agent_tasks().unwrap().is_empty());
}
