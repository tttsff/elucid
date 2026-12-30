//! Native speech capture and OpenAI-compatible speech endpoints.
//!
//! Raw audio stays in this crate and Engine; only a transcript or synthesized
//! audio response crosses to the webview. No model is downloaded or bundled.

mod audio;
mod capture;
mod client;
mod echo;
mod playback;

pub use audio::{StreamResampler, decode_wav, encode_wav_pcm16, prepare_for_stt, resample_mono};
pub use capture::{
    CaptureBackendInfo, CaptureInfo, CaptureLevels, CaptureSession, CapturedAudio, InputDevice,
    MicStream, capture_backends, list_input_devices,
};
pub use client::{
    LanguageMode, SttRequest, SynthesizedAudio, TtsRequest, synthesize, transcribe,
    validate_audio_base,
};
pub use echo::{ECHO_FRAME, EchoCanceller};
pub use playback::Player;

/// Bounded response sizes. These limits are deliberately below the size of a
/// full audio model response while still allowing normal speech replies.
pub const MAX_STT_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_TTS_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum SpeechError {
    #[error("voice is not configured for this operation")]
    NotConfigured,
    #[error("invalid voice settings: {0}")]
    InvalidSettings(String),
    #[error("could not use the microphone: {0}")]
    Capture(String),
    #[error("no input device is available")]
    NoInputDevice,
    #[error("input device not found: {0}")]
    InputDeviceNotFound(String),
    #[error("the input sample format is not supported: {0}")]
    UnsupportedFormat(String),
    #[error("the recording is too short")]
    RecordingTooShort,
    #[error("the recording is silent")]
    RecordingSilent,
    #[error("the speech endpoint requires authentication")]
    Auth,
    #[error("the speech endpoint rate limit was reached")]
    RateLimit,
    #[error("the speech endpoint is unreachable: {0}")]
    Unreachable(String),
    #[error("the speech endpoint request timed out")]
    Timeout,
    #[error("the speech endpoint returned an error: {0}")]
    Http(String),
    #[error("the speech endpoint returned an invalid response: {0}")]
    Malformed(String),
    #[error("the speech endpoint response was too large")]
    ResponseTooLarge,
    #[error("the speech request was cancelled")]
    Cancelled,
}

impl SpeechError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::InvalidSettings(_) => "invalid_settings",
            Self::Capture(_) => "capture",
            Self::NoInputDevice => "no_input_device",
            Self::InputDeviceNotFound(_) => "input_device_not_found",
            Self::UnsupportedFormat(_) => "unsupported_format",
            Self::RecordingTooShort => "recording_too_short",
            Self::RecordingSilent => "recording_silent",
            Self::Auth => "auth",
            Self::RateLimit => "rate_limit",
            Self::Unreachable(_) => "unreachable",
            Self::Timeout => "timeout",
            Self::Http(_) => "http",
            Self::Malformed(_) => "malformed",
            Self::ResponseTooLarge => "response_too_large",
            Self::Cancelled => "cancelled",
        }
    }
}
