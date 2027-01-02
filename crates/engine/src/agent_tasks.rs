//! Scheduled agent tasks: persistent prompts that run on their own, save their
//! answer in a normal agent session, notify the desktop and can deliver the
//! result back to the phone chat that created them.

use crate::agent::{AgentMode, AgentSendRequest, AgentSessionCreateRequest, AgentStreamEvent};
use crate::engine::Engine;
use crate::error::EngineError;
use crate::schedule::{ParsedSchedule, local_now, local_now_from_epoch, next_run, parse_schedule};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc::unbounded_channel;
use uuid::Uuid;

const TASKS_KEY: &str = "agent.tasks.v1";
const RUNS_KEY: &str = "agent.task.runs.v1";
const MAX_TASKS: usize = 50;
const MAX_RUNS: usize = 50;
const MAX_PROMPT_BYTES: usize = 8_000;
const MAX_TITLE_CHARS: usize = 80;
const TASK_TURN_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTaskDelivery {
    pub platform: String,
    pub conversation_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTask {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub project_root: String,
    /// The schedule text as the user wrote it, for example "every weekday at 9".
    pub when: String,
    /// `once`, `daily`, `weekdays` or `weekly`.
    pub repeat: String,
    #[serde(default)]
    pub weekday: Option<u8>,
    #[serde(default)]
    pub hour: Option<u8>,
    #[serde(default)]
    pub minute: Option<u8>,
    #[serde(default)]
    pub delay_minutes: Option<u32>,
    pub next_at_ms: i64,
    pub created_at_ms: i64,
    #[serde(default)]
    pub last_run_at_ms: Option<i64>,
    #[serde(default)]
    pub last_status: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub last_session_id: Option<String>,
    #[serde(default)]
    pub deliver_to: Option<AgentTaskDelivery>,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub consent_remote: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTaskInput {
    #[serde(default)]
    pub title: String,
    pub prompt: String,
    pub when: String,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub consent_remote: bool,
    #[serde(default)]
    pub deliver_to: Option<AgentTaskDelivery>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTaskRun {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub prompt: String,
    pub project_root: String,
    pub at_ms: i64,
    /// `ok`, `error` or `cancelled`.
    pub status: String,
    pub output: String,
    pub error: Option<String>,
    pub session_id: Option<String>,
    pub delivery_error: Option<String>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn load_tasks(engine: &Engine) -> Result<Vec<AgentTask>, EngineError> {
    let Some(raw) = engine.agent_store().app_setting(TASKS_KEY)? else {
        return Ok(Vec::new());
    };
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    Ok(serde_json::from_str(&raw).unwrap_or_default())
}

fn save_tasks(engine: &Engine, tasks: &[AgentTask]) -> Result<(), EngineError> {
    let encoded = serde_json::to_string(tasks)
        .map_err(|error| EngineError::Agent(format!("could not save scheduled tasks: {error}")))?;
    engine.agent_store().set_app_setting(TASKS_KEY, &encoded)?;
    Ok(())
}

fn load_runs(engine: &Engine) -> Result<Vec<AgentTaskRun>, EngineError> {
    let Some(raw) = engine.agent_store().app_setting(RUNS_KEY)? else {
        return Ok(Vec::new());
    };
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    Ok(serde_json::from_str(&raw).unwrap_or_default())
}

fn save_runs(engine: &Engine, runs: &[AgentTaskRun]) -> Result<(), EngineError> {
    let encoded = serde_json::to_string(runs)
        .map_err(|error| EngineError::Agent(format!("could not save task runs: {error}")))?;
    engine.agent_store().set_app_setting(RUNS_KEY, &encoded)?;
    Ok(())
}

fn parsed_for_task(task: &AgentTask) -> ParsedSchedule {
    ParsedSchedule {
        command: task.prompt.clone(),
        repeat: task.repeat.clone(),
        weekday: task.weekday,
        hour: task.hour,
        minute: task.minute,
        delay_minutes: task.delay_minutes,
    }
}

/// Parse only the schedule part. The task prompt is separate so it may be long
/// and contain commas, colons or reminder-like wording.
fn parse_when(when: &str) -> Result<ParsedSchedule, EngineError> {
    let when = when.trim();
    if when.is_empty() {
        return Err(EngineError::Agent(
            "Add a schedule, for example \"in 30 minutes\", \"every day at 09:00\" or \"every weekday at 9\"."
                .to_owned(),
        ));
    }
    if when.len() > 200 || when.contains([',', '|', '\n', '\r']) {
        return Err(EngineError::Agent(
            "Enter only the schedule in the schedule field (for example \"every weekday at 9\"). Put the task prompt in its own field."
                .to_owned(),
        ));
    }
    let parsed = parse_schedule(&format!("{when}, task")).ok_or_else(|| {
        EngineError::Agent(
            "I could not understand that schedule. Try \"in 30 minutes\", \"at 15:30\", \"every day at 09:00\" or \"every weekday at 9\"."
                .to_owned(),
        )
    })?;
    if parsed.command.trim() != "task" {
        return Err(EngineError::Agent(
            "Enter only the schedule in the schedule field, for example \"every weekday at 9\"."
                .to_owned(),
        ));
    }
    Ok(parsed)
}

fn derive_title(title: &str, prompt: &str) -> String {
    let title = title.trim();
    if !title.is_empty() {
        return crate::agent::truncate_chars(title, MAX_TITLE_CHARS);
    }
    let collapsed = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "Scheduled task".to_owned()
    } else {
        crate::agent::truncate_chars(&collapsed, 60)
    }
}

fn task_announcement(task: &AgentTask, run: &AgentTaskRun) -> String {
    match run.status.as_str() {
        "ok" => format!(
            "{}: {}",
            task.title,
            crate::agent::truncate_chars(run.output.trim(), 220)
        ),
        "cancelled" => format!("{} was cancelled.", task.title),
        _ => format!(
            "{} failed: {}",
            task.title,
            crate::agent::truncate_chars(run.error.as_deref().unwrap_or("unknown error"), 220)
        ),
    }
}

impl Engine {
    /// Schedule a new agent task in the project the user is working in.
    /// The task runs read-only (Ask mode) so it never blocks on an approval.
    pub fn add_agent_task(
        &self,
        input: AgentTaskInput,
        project_root: &Path,
    ) -> Result<AgentTask, EngineError> {
        let prompt = input.prompt.trim().to_owned();
        if prompt.is_empty() {
            return Err(EngineError::Agent(
                "Write what the scheduled task should do.".to_owned(),
            ));
        }
        if prompt.len() > MAX_PROMPT_BYTES {
            return Err(EngineError::Agent(format!(
                "The scheduled task prompt is longer than {MAX_PROMPT_BYTES} bytes."
            )));
        }
        let parsed = parse_when(&input.when)?;
        let title = derive_title(&input.title, &prompt);
        let now = local_now();
        let next_at_ms = next_run(&parsed, now);
        let task = AgentTask {
            id: Uuid::new_v4().to_string(),
            title,
            prompt,
            project_root: project_root.to_string_lossy().into_owned(),
            when: input.when.trim().to_owned(),
            repeat: parsed.repeat,
            weekday: parsed.weekday,
            hour: parsed.hour,
            minute: parsed.minute,
            delay_minutes: parsed.delay_minutes,
            next_at_ms,
            created_at_ms: now.epoch_ms,
            last_run_at_ms: None,
            last_status: None,
            last_error: None,
            last_session_id: None,
            deliver_to: input.deliver_to,
            profile_id: input.profile_id,
            consent_remote: input.consent_remote,
        };
        let _lock = self
            .inner
            .agent_tasks_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut tasks = load_tasks(self)?;
        while tasks.len() >= MAX_TASKS {
            tasks.sort_by_key(|task| task.created_at_ms);
            tasks.remove(0);
        }
        tasks.push(task.clone());
        tasks.sort_by_key(|task| task.next_at_ms);
        save_tasks(self, &tasks)?;
        Ok(task)
    }

    pub fn list_agent_tasks(&self) -> Result<Vec<AgentTask>, EngineError> {
        let mut tasks = load_tasks(self)?;
        tasks.sort_by_key(|task| task.next_at_ms);
        Ok(tasks)
    }

    pub fn remove_agent_task(&self, id: &str) -> Result<bool, EngineError> {
        let _lock = self
            .inner
            .agent_tasks_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut tasks = load_tasks(self)?;
        let before = tasks.len();
        tasks.retain(|task| task.id != id);
        if tasks.len() == before {
            return Ok(false);
        }
        save_tasks(self, &tasks)?;
        Ok(true)
    }

    pub fn agent_task_runs(&self) -> Result<Vec<AgentTaskRun>, EngineError> {
        load_runs(self)
    }

    /// Execute one task immediately, without changing its schedule.
    pub async fn agent_task_run_now(&self, id: &str) -> Result<AgentTaskRun, EngineError> {
        let task = load_tasks(self)?
            .into_iter()
            .find(|task| task.id == id)
            .ok_or_else(|| EngineError::Agent("that scheduled task no longer exists".to_owned()))?;
        let run = self.execute_agent_task(&task, false).await;
        self.record_agent_task_run(&task, &run)?;
        Ok(run)
    }

    /// Run every task whose time has come, advance recurring tasks and record
    /// each result. Used by the desktop scheduler loop.
    pub async fn run_due_agent_tasks(&self) -> Vec<AgentTaskRun> {
        let now = local_now();
        self.run_due_agent_tasks_inner(now.epoch_ms, true).await
    }

    #[doc(hidden)]
    pub async fn run_due_agent_tasks_at(&self, now_ms: i64) -> Vec<AgentTaskRun> {
        self.run_due_agent_tasks_inner(now_ms, true).await
    }

    async fn run_due_agent_tasks_inner(&self, now_ms: i64, announce: bool) -> Vec<AgentTaskRun> {
        let claimed = {
            let _lock = self
                .inner
                .agent_tasks_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let Ok(mut tasks) = load_tasks(self) else {
                return Vec::new();
            };
            let mut keep = Vec::with_capacity(tasks.len());
            let mut claimed = Vec::new();
            let mut changed = false;
            for mut task in tasks.drain(..) {
                if task.next_at_ms > now_ms {
                    keep.push(task);
                    continue;
                }
                changed = true;
                claimed.push(task.clone());
                if task.repeat != "once" {
                    let parsed = parsed_for_task(&task);
                    let local = local_now_from_epoch(now_ms).unwrap_or_else(local_now);
                    task.next_at_ms = next_run(&parsed, local).max(now_ms + 60_000);
                    keep.push(task);
                }
            }
            if changed {
                let _ = save_tasks(self, &keep);
            }
            claimed
        };
        let mut runs = Vec::with_capacity(claimed.len());
        for task in claimed {
            let run = self.execute_agent_task(&task, announce).await;
            if let Err(error) = self.record_agent_task_run(&task, &run) {
                eprintln!("elucid: could not record scheduled task run: {error}");
            }
            runs.push(run);
        }
        runs
    }

    fn record_agent_task_run(
        &self,
        task: &AgentTask,
        run: &AgentTaskRun,
    ) -> Result<(), EngineError> {
        let _lock = self
            .inner
            .agent_tasks_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut tasks = load_tasks(self)?;
        if let Some(existing) = tasks.iter_mut().find(|item| item.id == task.id) {
            existing.last_run_at_ms = Some(run.at_ms);
            existing.last_status = Some(run.status.clone());
            existing.last_error = run.error.clone().or_else(|| run.delivery_error.clone());
            existing.last_session_id = run.session_id.clone();
            save_tasks(self, &tasks)?;
        }
        drop(_lock);
        let mut runs = load_runs(self)?;
        runs.insert(0, run.clone());
        runs.truncate(MAX_RUNS);
        save_runs(self, &runs)
    }

    async fn execute_agent_task(&self, task: &AgentTask, announce: bool) -> AgentTaskRun {
        let mut run = AgentTaskRun {
            id: Uuid::new_v4().to_string(),
            task_id: task.id.clone(),
            title: task.title.clone(),
            prompt: task.prompt.clone(),
            project_root: task.project_root.clone(),
            at_ms: now_ms(),
            status: "error".to_owned(),
            output: String::new(),
            error: None,
            session_id: None,
            delivery_error: None,
        };
        let project_root = Path::new(&task.project_root);
        if !project_root.is_dir() {
            run.error = Some(format!(
                "the project folder no longer exists: {}",
                project_root.display()
            ));
            run.at_ms = now_ms();
            return run;
        }
        let needs_open = match self.active_project_root().await {
            Some(active) => {
                active.canonicalize().ok().as_deref() != project_root.canonicalize().ok().as_deref()
            }
            None => true,
        };
        if needs_open && let Err(error) = self.open_project(project_root).await {
            run.error = Some(format!("could not open the project for this task: {error}"));
            run.at_ms = now_ms();
            return run;
        }
        let session = match self
            .agent_create_session(AgentSessionCreateRequest {
                mode: AgentMode::Ask,
            })
            .await
        {
            Ok(session) => session,
            Err(error) => {
                run.error = Some(error.to_string());
                run.at_ms = now_ms();
                return run;
            }
        };
        run.session_id = Some(session.id.clone());
        let _ = self.agent_store().rename_agent_session(
            &session.id,
            &format!(
                "Scheduled: {}",
                crate::agent::truncate_chars(&task.title, 50)
            ),
            now_ms(),
        );
        let request = AgentSendRequest {
            session_id: session.id.clone(),
            prompt: task.prompt.clone(),
            profile_id: task.profile_id.clone(),
            consent_remote: task.consent_remote,
            skill_activations: Vec::new(),
            context_items: Vec::new(),
            images: Vec::new(),
        };
        let (event_tx, mut event_rx) = unbounded_channel::<AgentStreamEvent>();
        let send_engine = self.clone();
        let send_task =
            tokio::spawn(async move { send_engine.agent_send(request, event_tx).await });
        let mut final_text = String::new();
        let mut error: Option<String> = None;
        let mut cancelled = false;
        let mut completed = false;
        let collect = async {
            while let Some(event) = event_rx.recv().await {
                match event {
                    AgentStreamEvent::Message { message }
                        if message.role == "assistant"
                            && message.metadata.get("toolCall").is_none()
                            && !message.content.trim().is_empty() =>
                    {
                        final_text = message.content.trim().to_owned();
                    }
                    AgentStreamEvent::Error { message, .. } => error = Some(message),
                    AgentStreamEvent::Cancelled { .. } => cancelled = true,
                    AgentStreamEvent::Done { .. } => completed = true,
                    _ => {}
                }
            }
        };
        if tokio::time::timeout(TASK_TURN_TIMEOUT, collect)
            .await
            .is_err()
        {
            self.agent_cancel_session(&session.id);
            send_task.abort();
            cancelled = true;
            error = Some("the task timed out after 15 minutes".to_owned());
        } else {
            match send_task.await {
                Ok(Ok(())) => {}
                Ok(Err(send_error)) => {
                    if error.is_none() {
                        error = Some(send_error.to_string());
                    }
                }
                Err(join_error) => {
                    if error.is_none() && !cancelled {
                        error = Some(join_error.to_string());
                    }
                }
            }
        }
        if cancelled {
            run.status = "cancelled".to_owned();
            if error.is_some() {
                run.error = error;
            }
        } else if let Some(error) = error {
            run.status = "error".to_owned();
            run.error = Some(error);
        } else if final_text.is_empty() {
            run.status = "error".to_owned();
            run.error = Some(if completed {
                "the task finished without a final answer".to_owned()
            } else {
                "the task ended before answering".to_owned()
            });
        } else {
            run.status = "ok".to_owned();
            run.output = crate::agent::truncate_chars(&final_text, 12_000);
        }
        run.at_ms = now_ms();
        if let Some(delivery) = &task.deliver_to {
            let message = match run.status.as_str() {
                "ok" => format!(
                    "⏰ {}\n\n{}",
                    task.title,
                    crate::agent::truncate_chars(run.output.trim(), 3500)
                ),
                "cancelled" => format!("⏰ {} was cancelled.", task.title),
                _ => format!(
                    "⚠️ Scheduled task failed: {}\n{}",
                    task.title,
                    run.error.as_deref().unwrap_or("unknown error")
                ),
            };
            if let Err(delivery_error) = self
                .messaging_send_text(&delivery.platform, &delivery.conversation_id, &message)
                .await
            {
                run.delivery_error = Some(delivery_error.to_string());
            }
        }
        if announce {
            crate::desktop::notify("Elucid scheduled task", &task_announcement(task, &run));
        }
        run
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_accepts_common_phrases_and_keeps_long_prompts_separate() {
        let daily = parse_when("every weekday at 9").unwrap();
        assert_eq!(daily.repeat, "weekdays");
        assert_eq!((daily.hour, daily.minute), (Some(9), Some(0)));
        let delay = parse_when("in 30 minutes").unwrap();
        assert_eq!(delay.repeat, "once");
        assert_eq!(delay.delay_minutes, Some(30));
        let clock = parse_when("at 15:30").unwrap();
        assert_eq!(clock.repeat, "once");
        assert_eq!((clock.hour, clock.minute), (Some(15), Some(30)));
        assert!(parse_when("whenever I feel like it").is_err());
        assert!(parse_when("every day at 9, also do something").is_err());
        let title = derive_title("", "  Review open TODOs\n and recent changes  ");
        assert_eq!(title, "Review open TODOs and recent changes");
    }

    #[test]
    fn a_long_prompt_with_commas_is_valid() {
        let prompt = "Check every test, then compare src/a.rs and src/b.rs. ".repeat(20);
        let parsed = parse_when("every day at 08:15").unwrap();
        assert_eq!(parsed.repeat, "daily");
        assert_eq!((parsed.hour, parsed.minute), (Some(8), Some(15)));
        assert!(prompt.len() > 400);
    }
}
