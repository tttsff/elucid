use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorLimits {
    pub max_message_bytes: usize,
    pub command_queue: usize,
    pub event_queue: usize,
    pub io_queue: usize,
    pub max_pending_requests: usize,
    pub max_queued_notifications: usize,
}

impl Default for EditorLimits {
    fn default() -> Self {
        Self {
            max_message_bytes: 16 * 1024 * 1024,
            command_queue: 64,
            event_queue: 256,
            io_queue: 64,
            max_pending_requests: 64,
            max_queued_notifications: 256,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorTimeouts {
    pub initialize: Duration,
    pub request: Duration,
    pub shutdown: Duration,
    pub idle: Duration,
}

impl Default for EditorTimeouts {
    fn default() -> Self {
        Self {
            initialize: Duration::from_secs(30),
            request: Duration::from_secs(10),
            shutdown: Duration::from_secs(3),
            idle: Duration::from_secs(600),
        }
    }
}
