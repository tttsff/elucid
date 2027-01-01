//! How many tokens an agent session used and how full the latest request was.
//! Provider numbers are kept apart from Elucid's own estimates all the way to
//! the interface.

use crate::agent::{AgentStreamEvent, now_ms};
use crate::agent_context::AGENT_PROVIDER_MESSAGE_OVERHEAD;
use crate::{Engine, EngineError};
use engine_ai::{AiError, ChatMessage, ProviderProfile, TokenUsage};
use engine_store::AgentUsageRecord;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::mpsc::UnboundedSender;

/// The same rule the context budget uses when it decides what fits.
const CHARS_PER_TOKEN: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsageView {
    pub session_id: String,
    pub requests: u64,
    pub reported_input_tokens: u64,
    pub reported_output_tokens: u64,
    pub estimated_input_tokens: u64,
    pub estimated_output_tokens: u64,
    /// Requests where part of the usage is unknown and not in the sums.
    pub incomplete_requests: u64,
    /// Replies from before Elucid recorded usage. They are not in the sums.
    pub unrecorded_replies: u64,
    pub latest: Option<AgentContextFill>,
}

/// What the latest request put into the model's context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentContextFill {
    pub model: String,
    /// The limit set for the provider in Elucid, not one the provider reported.
    pub context_tokens: u32,
    pub input_tokens: Option<u64>,
    pub estimated: bool,
}

/// Follows one provider request so its usage can be stored afterwards.
pub(crate) struct RequestMeter {
    record: AgentUsageRecord,
    estimated_input: Option<u64>,
    received_chars: Arc<AtomicUsize>,
    pub(crate) reported: TokenUsage,
}

fn estimate(chars: usize) -> u64 {
    chars.div_ceil(CHARS_PER_TOKEN) as u64
}

impl RequestMeter {
    pub(crate) fn new(
        session_id: &str,
        profile: &ProviderProfile,
        messages: &[ChatMessage],
        images: &[String],
    ) -> Self {
        let chars = messages
            .iter()
            .map(|message| message.content.chars().count() + AGENT_PROVIDER_MESSAGE_OVERHEAD)
            .sum();
        Self {
            record: AgentUsageRecord {
                session_id: session_id.to_owned(),
                model: profile.model.clone(),
                context_tokens: profile.context_tokens,
                input_tokens: None,
                input_estimated: false,
                output_tokens: None,
                output_estimated: false,
                created_at_ms: now_ms(),
            },
            // The text rule says nothing about what an image costs.
            estimated_input: images.is_empty().then(|| estimate(chars)),
            received_chars: Arc::new(AtomicUsize::new(0)),
            reported: TokenUsage::default(),
        }
    }

    /// Counts the characters of every reply chunk, also those not shown.
    pub(crate) fn received_chars(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.received_chars)
    }

    /// The row to store, or `None` when the provider never handled the request.
    fn finish<T>(mut self, answer: &Result<T, AiError>) -> Option<AgentUsageRecord> {
        let received = self.received_chars.load(Ordering::Relaxed);
        let handled = received > 0
            || self.reported != TokenUsage::default()
            || matches!(answer, Ok(_) | Err(AiError::Cancelled));
        if !handled {
            return None;
        }
        let estimated_output = (received > 0).then(|| estimate(received));
        self.record.input_tokens = self.reported.input_tokens.or(self.estimated_input);
        self.record.input_estimated =
            self.reported.input_tokens.is_none() && self.estimated_input.is_some();
        self.record.output_tokens = self.reported.output_tokens.or(estimated_output);
        self.record.output_estimated =
            self.reported.output_tokens.is_none() && estimated_output.is_some();
        Some(self.record)
    }
}

impl Engine {
    pub(crate) fn agent_usage_view(&self, session_id: &str) -> Result<AgentUsageView, EngineError> {
        let summary = self.agent_store().agent_usage(session_id)?;
        Ok(AgentUsageView {
            session_id: session_id.to_owned(),
            requests: summary.requests,
            reported_input_tokens: summary.reported_input_tokens,
            reported_output_tokens: summary.reported_output_tokens,
            estimated_input_tokens: summary.estimated_input_tokens,
            estimated_output_tokens: summary.estimated_output_tokens,
            incomplete_requests: summary.incomplete_requests,
            unrecorded_replies: summary.unrecorded_replies,
            latest: summary.latest.map(|latest| AgentContextFill {
                model: latest.model,
                context_tokens: latest.context_tokens,
                input_tokens: latest.input_tokens,
                estimated: latest.input_estimated,
            }),
        })
    }

    /// Store and announce one request's usage. Bookkeeping must never end the
    /// turn it describes, so a failure here only leaves the numbers out.
    pub(crate) fn agent_record_usage<T>(
        &self,
        meter: RequestMeter,
        answer: &Result<T, AiError>,
        sink: &UnboundedSender<AgentStreamEvent>,
    ) {
        let Some(record) = meter.finish(answer) else {
            return;
        };
        if self.agent_store().insert_agent_usage(&record).is_err() {
            return;
        }
        if let Ok(usage) = self.agent_usage_view(&record.session_id) {
            let _ = sink.send(AgentStreamEvent::Usage { usage });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_ai::{ChatRole, ProviderKind};

    fn meter(images: &[String]) -> RequestMeter {
        let profile = ProviderProfile {
            id: "test".to_owned(),
            name: "test".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "http://127.0.0.1:1".to_owned(),
            model: "test-model".to_owned(),
            timeout_ms: 1_000,
            context_tokens: 8_000,
        };
        let messages = [ChatMessage {
            role: ChatRole::User,
            content: "å".repeat(68),
        }];
        RequestMeter::new("session", &profile, &messages, images)
    }

    #[test]
    fn provider_numbers_win_over_estimates() {
        let mut meter = meter(&[]);
        meter.received_chars().store(40, Ordering::Relaxed);
        meter.reported = TokenUsage {
            input_tokens: Some(70),
            output_tokens: Some(9),
        };
        let record = meter.finish(&Ok(())).unwrap();
        assert_eq!(
            (record.input_tokens, record.input_estimated),
            (Some(70), false)
        );
        assert_eq!(
            (record.output_tokens, record.output_estimated),
            (Some(9), false)
        );
        assert_eq!(
            (record.model.as_str(), record.context_tokens),
            ("test-model", 8_000)
        );
    }

    #[test]
    fn missing_numbers_become_marked_estimates_side_by_side_with_reported_ones() {
        let mut meter = meter(&[]);
        meter.received_chars().store(41, Ordering::Relaxed);
        meter.reported.input_tokens = Some(70);
        let record = meter.finish(&Err::<(), _>(AiError::Cancelled)).unwrap();
        assert_eq!(
            (record.input_tokens, record.input_estimated),
            (Some(70), false)
        );
        assert_eq!(
            (record.output_tokens, record.output_estimated),
            (Some(11), true)
        );
    }

    #[test]
    fn what_cannot_be_estimated_stays_unknown() {
        let record = meter(&["data:image/png;base64,AA==".to_owned()])
            .finish(&Err::<(), _>(AiError::Cancelled))
            .unwrap();
        assert_eq!((record.input_tokens, record.input_estimated), (None, false));
        assert_eq!(
            (record.output_tokens, record.output_estimated),
            (None, false)
        );
    }

    #[test]
    fn a_request_the_provider_never_handled_is_not_counted() {
        for error in [AiError::Auth, AiError::RateLimit, AiError::ContextTooLong] {
            assert!(meter(&[]).finish(&Err::<(), _>(error)).is_none());
        }
        // The same failure after the reply began did use tokens.
        let started = meter(&[]);
        started.received_chars().store(4, Ordering::Relaxed);
        let record = started.finish(&Err::<(), _>(AiError::Timeout)).unwrap();
        assert_eq!(
            (record.input_tokens, record.input_estimated),
            (Some(25), true)
        );
    }
}
