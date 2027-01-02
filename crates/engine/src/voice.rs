//! Optional voice dictation and read-aloud for the native agent.
//!
//! Audio is captured in-process, converted to a bounded 16 kHz mono WAV in
//! memory, and sent to a user-configured OpenAI-compatible endpoint. No raw
//! audio is written to disk. Remote endpoints require explicit per-use consent.

use crate::engine::Engine;
use crate::error::EngineError;
use base64::Engine as _;
use engine_ai::is_loopback_url;
use engine_speech::{CaptureSession, LanguageMode, SttRequest, TtsRequest, prepare_for_stt};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Mutex;

const VOICE_SETTINGS_KEY: &str = "voice.settings.v1";
const MAX_VOICE_SECONDS: u32 = 60;
const STT_TIMEOUT_MS: u64 = 180_000;
const TTS_TIMEOUT_MS: u64 = 120_000;
const MAX_SPEAK_CHARS: usize = 8_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceSettings {
    pub stt_engine: String,
    pub stt_base_url: String,
    pub stt_model: String,
    pub stt_language_mode: LanguageMode,
    pub stt_language: String,
    /// `endpoint`, or `fast` for the voice that runs on this computer.
    pub tts_engine: String,
    pub tts_base_url: String,
    pub tts_model: String,
    pub tts_voice: String,
    pub tts_format: String,
    pub input_backend: String,
    pub input_device: Option<String>,
    pub include_screen: bool,
    /// "" listens always; anything else must be said first to wake Elucid.
    pub wake_word: String,
    /// Minutes of talk after a wake word before it listens for it again.
    pub wake_minutes: u32,
    /// Provider that coding tasks are delegated to ("" disables delegation).
    #[serde(default)]
    pub coding_provider_id: String,
    /// Optional model override for delegated coding tasks ("" uses the provider model).
    #[serde(default)]
    pub coding_model: String,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            stt_engine: "endpoint".to_owned(),
            stt_base_url: String::new(),
            stt_model: String::new(),
            stt_language_mode: LanguageMode::None,
            stt_language: String::new(),
            tts_engine: "endpoint".to_owned(),
            tts_base_url: String::new(),
            tts_model: String::new(),
            tts_voice: String::new(),
            tts_format: "wav".to_owned(),
            input_backend: "auto".to_owned(),
            input_device: None,
            include_screen: false,
            wake_word: "elucid".to_owned(),
            wake_minutes: 5,
            coding_provider_id: String::new(),
            coding_model: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatus {
    pub settings: VoiceSettings,
    pub input_backends: Vec<VoiceInputBackend>,
    pub stt_configured: bool,
    pub stt_local: bool,
    pub stt_has_key: bool,
    pub tts_configured: bool,
    pub tts_local: bool,
    pub tts_has_key: bool,
    pub recording: bool,
    pub max_seconds: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceRecordingLevel {
    pub recording: bool,
    pub rms: f32,
    pub peak: f32,
    pub elapsed_ms: u64,
    pub device: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCaptureInfo {
    pub device: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub max_seconds: u32,
    pub endpoint_local: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceTranscript {
    pub text: String,
    pub duration_ms: u64,
    pub device: String,
    pub endpoint_local: bool,
    pub dropped_frames: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSpeakRequest {
    pub text: String,
    #[serde(default)]
    pub consent_remote: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceAudio {
    pub data_base64: String,
    pub mime: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceInputBackend {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceInputDevice {
    pub name: String,
    pub default: bool,
    pub sample_rate: u32,
    pub channels: u16,
}

struct ActiveVoiceCapture {
    session: CaptureSession,
    /// None: TinyASR, in this process.
    request: Option<SttRequest>,
    endpoint_local: bool,
}

pub(crate) struct VoiceRuntime {
    operation: Mutex<()>,
    active: Mutex<Option<ActiveVoiceCapture>>,
    recording: AtomicBool,
}

impl Default for VoiceRuntime {
    fn default() -> Self {
        Self {
            operation: Mutex::new(()),
            active: Mutex::new(None),
            recording: AtomicBool::new(false),
        }
    }
}

impl Engine {
    pub fn voice_settings(&self) -> Result<VoiceSettings, EngineError> {
        let store = self.retention_store();
        let Some(raw) = store.app_setting(VOICE_SETTINGS_KEY)? else {
            return Ok(VoiceSettings::default());
        };
        Ok(serde_json::from_str::<VoiceSettings>(&raw).unwrap_or_default())
    }

    pub fn voice_status(&self) -> Result<VoiceStatus, EngineError> {
        let settings = self.voice_settings()?;
        let tinyasr = self.uses_tinyasr(&settings);
        let stt_configured = tinyasr || !settings.stt_base_url.trim().is_empty();
        let fast_voice = settings.tts_engine == "fast" && self.fast_voice().is_ready();
        let tts_configured = fast_voice || !settings.tts_base_url.trim().is_empty();
        let input_backends = engine_speech::capture_backends()
            .into_iter()
            .map(|backend| VoiceInputBackend {
                id: backend.id,
                label: backend.label,
            })
            .collect();
        Ok(VoiceStatus {
            stt_configured,
            input_backends,
            stt_local: tinyasr || (stt_configured && is_loopback_url(&settings.stt_base_url)),
            stt_has_key: env_secret("ENGINE_SPEECH_API_KEY").is_some(),
            tts_configured,
            tts_local: fast_voice || (tts_configured && is_loopback_url(&settings.tts_base_url)),
            tts_has_key: env_secret("ENGINE_TTS_API_KEY").is_some(),
            recording: self.inner_voice_runtime().recording.load(Ordering::SeqCst),
            max_seconds: MAX_VOICE_SECONDS,
            settings,
        })
    }

    pub fn set_voice_settings(&self, settings: VoiceSettings) -> Result<VoiceStatus, EngineError> {
        let settings = validate_voice_settings(settings)?;
        let encoded = serde_json::to_string(&settings)
            .map_err(|error| EngineError::Voice(error.to_string()))?;
        self.retention_store()
            .set_app_setting(VOICE_SETTINGS_KEY, &encoded)?;
        self.voice_status()
    }

    pub async fn voice_devices(
        &self,
        backend: Option<String>,
    ) -> Result<Vec<VoiceInputDevice>, EngineError> {
        let selected = backend
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let settings_backend = self.voice_settings()?.input_backend;
        let backend = selected.unwrap_or(settings_backend);
        let devices = tokio::task::spawn_blocking(move || {
            engine_speech::list_input_devices(Some(backend.as_str()))
        })
        .await??;
        Ok(devices
            .into_iter()
            .map(|device| VoiceInputDevice {
                name: device.name,
                default: device.default,
                sample_rate: device.sample_rate,
                channels: device.channels,
            })
            .collect())
    }

    /// TinyASR when it was chosen, and when it is here and nothing else was.
    fn uses_tinyasr(&self, settings: &VoiceSettings) -> bool {
        settings.stt_engine == "tinyasr"
            || (settings.stt_base_url.trim().is_empty()
                && self.tinyasr_runtime().ensure_ready().is_ok())
    }

    /// The endpoint that turns speech into text and whether it is on this
    /// computer. None: TinyASR does it in this process.
    pub(crate) fn voice_stt_request(
        &self,
        settings: &VoiceSettings,
        consent_remote: bool,
    ) -> Result<(Option<SttRequest>, bool), EngineError> {
        if settings.stt_language_mode != LanguageMode::None
            && settings.stt_language.trim().is_empty()
        {
            return Err(EngineError::Voice(
                "a language hint is required for the selected language mode".to_owned(),
            ));
        }
        if self.uses_tinyasr(settings) {
            self.tinyasr_runtime().ensure_ready()?;
            return Ok((None, true));
        }
        let base_url = settings.stt_base_url.trim().to_owned();
        if base_url.is_empty() {
            return Err(EngineError::Voice(
                "speech-to-text is not configured".to_owned(),
            ));
        }
        validate_base_url(&base_url)?;
        let local = is_loopback_url(&base_url);
        if !local && !consent_remote {
            return Err(EngineError::Voice(
                "remote speech-to-text requires explicit consent".to_owned(),
            ));
        }
        let request = SttRequest {
            base_url,
            model: settings.stt_model.trim().to_owned(),
            language_mode: settings.stt_language_mode,
            language: settings.stt_language.trim().to_owned(),
            api_key: env_secret("ENGINE_SPEECH_API_KEY"),
            timeout_ms: STT_TIMEOUT_MS,
        };
        Ok((Some(request), local))
    }

    /// The endpoint that reads text aloud, as WAV. None: there is none.
    pub(crate) fn voice_tts_request(
        &self,
        settings: &VoiceSettings,
        consent_remote: bool,
    ) -> Result<Option<TtsRequest>, EngineError> {
        let base_url = settings.tts_base_url.trim().to_owned();
        if base_url.is_empty() {
            return Ok(None);
        }
        validate_base_url(&base_url)?;
        if !is_loopback_url(&base_url) && !consent_remote {
            return Err(EngineError::Voice(
                "remote text-to-speech requires explicit consent".to_owned(),
            ));
        }
        Ok(Some(TtsRequest {
            base_url,
            model: settings.tts_model.trim().to_owned(),
            voice: settings.tts_voice.trim().to_owned(),
            format: "wav".to_owned(),
            api_key: env_secret("ENGINE_TTS_API_KEY"),
            timeout_ms: TTS_TIMEOUT_MS,
        }))
    }

    pub async fn voice_start_recording(
        &self,
        consent_remote: bool,
    ) -> Result<VoiceCaptureInfo, EngineError> {
        let runtime = self.inner_voice_runtime();
        let _operation = runtime.operation.lock().await;
        if runtime.active.lock().await.is_some() {
            return Err(EngineError::Voice(
                "a recording is already active".to_owned(),
            ));
        }
        let settings = self.voice_settings()?;
        let (request, endpoint_local) = self.voice_stt_request(&settings, consent_remote)?;
        let device = settings.input_device.clone();
        let backend = settings.input_backend.clone();
        let session = tokio::task::spawn_blocking(move || {
            CaptureSession::start(device.as_deref(), MAX_VOICE_SECONDS, Some(backend.as_str()))
        })
        .await??;
        let info = VoiceCaptureInfo {
            device: session.info().device.clone(),
            sample_rate: session.info().sample_rate,
            channels: session.info().channels,
            max_seconds: MAX_VOICE_SECONDS,
            endpoint_local,
        };
        *runtime.active.lock().await = Some(ActiveVoiceCapture {
            session,
            request,
            endpoint_local,
        });
        runtime.recording.store(true, Ordering::SeqCst);
        Ok(info)
    }

    pub async fn voice_recording_level(&self) -> Result<VoiceRecordingLevel, EngineError> {
        let runtime = self.inner_voice_runtime();
        let active = runtime.active.lock().await;
        match active.as_ref() {
            Some(capture) => {
                let levels = capture.session.levels();
                Ok(VoiceRecordingLevel {
                    recording: true,
                    rms: levels.rms,
                    peak: levels.peak,
                    elapsed_ms: levels.elapsed_ms,
                    device: Some(capture.session.info().device.clone()),
                })
            }
            None => Ok(VoiceRecordingLevel {
                recording: false,
                rms: 0.0,
                peak: 0.0,
                elapsed_ms: 0,
                device: None,
            }),
        }
    }

    pub async fn voice_stop_recording(&self) -> Result<VoiceTranscript, EngineError> {
        let runtime = self.inner_voice_runtime();
        let _operation = runtime.operation.lock().await;
        let active = runtime
            .active
            .lock()
            .await
            .take()
            .ok_or_else(|| EngineError::Voice("no recording is active".to_owned()))?;
        runtime.recording.store(false, Ordering::SeqCst);
        let ActiveVoiceCapture {
            session,
            request,
            endpoint_local,
        } = active;
        let info = session.info().clone();
        let captured = tokio::task::spawn_blocking(move || session.stop()).await??;
        let dropped_frames = captured.dropped_frames;
        let sample_rate = captured.sample_rate;
        let samples = captured.samples;
        let (wav, duration_ms) = tokio::task::spawn_blocking(move || {
            prepare_for_stt(samples, sample_rate, MAX_VOICE_SECONDS)
        })
        .await??;
        let text = if let Some(request) = request {
            engine_speech::transcribe(&request, wav).await?
        } else {
            let runtime = self.tinyasr_runtime();
            let settings = self.voice_settings()?;
            tokio::task::spawn_blocking(move || {
                runtime.transcribe_wav(&wav, settings.stt_language_mode, &settings.stt_language)
            })
            .await??
            .text
        };
        Ok(VoiceTranscript {
            text,
            duration_ms,
            device: info.device,
            endpoint_local,
            dropped_frames,
        })
    }

    pub async fn voice_cancel_recording(&self) -> Result<(), EngineError> {
        let runtime = self.inner_voice_runtime();
        let _operation = runtime.operation.lock().await;
        runtime.recording.store(false, Ordering::SeqCst);
        let active = runtime.active.lock().await.take();
        if let Some(ActiveVoiceCapture { session, .. }) = active {
            let _ = tokio::task::spawn_blocking(move || session.stop()).await;
        }
        Ok(())
    }

    pub async fn voice_speak(&self, request: VoiceSpeakRequest) -> Result<VoiceAudio, EngineError> {
        let text = speakable_text(&request.text);
        if text.is_empty() {
            return Err(EngineError::Voice(
                "there is no speakable text in this reply".to_owned(),
            ));
        }
        if text.chars().count() > MAX_SPEAK_CHARS {
            return Err(EngineError::Voice(
                "the reply is too long to read aloud".to_owned(),
            ));
        }
        let settings = self.voice_settings()?;
        let fast = self.fast_voice();
        if settings.tts_engine == "fast" && fast.is_ready() {
            let (samples, rate) = tokio::task::spawn_blocking(move || {
                let language = crate::voice_live::spoken_language(&text, "en");
                fast.speak(&text, language)
            })
            .await??;
            let wav = engine_speech::encode_wav_pcm16(&samples, rate)?;
            return Ok(VoiceAudio {
                data_base64: base64::engine::general_purpose::STANDARD.encode(wav),
                mime: "audio/wav".to_owned(),
            });
        }
        let mut request = self
            .voice_tts_request(&settings, request.consent_remote)?
            .ok_or_else(|| EngineError::Voice("text-to-speech is not configured".to_owned()))?;
        if !settings.tts_format.trim().is_empty() {
            request.format = settings.tts_format.trim().to_owned();
        }
        let audio = engine_speech::synthesize(&request, &text).await?;
        Ok(VoiceAudio {
            data_base64: base64::engine::general_purpose::STANDARD.encode(audio.bytes),
            mime: audio.mime,
        })
    }
}

fn validate_voice_settings(mut settings: VoiceSettings) -> Result<VoiceSettings, EngineError> {
    settings.stt_engine = settings.stt_engine.trim().to_ascii_lowercase();
    if settings.stt_engine.is_empty() {
        settings.stt_engine = "endpoint".to_owned();
    }
    if !matches!(settings.stt_engine.as_str(), "endpoint" | "tinyasr") {
        return Err(EngineError::Voice(
            "speech-to-text engine must be endpoint or tinyasr".to_owned(),
        ));
    }
    settings.tts_engine = settings.tts_engine.trim().to_ascii_lowercase();
    if settings.tts_engine.is_empty() {
        settings.tts_engine = "endpoint".to_owned();
    }
    if !matches!(settings.tts_engine.as_str(), "endpoint" | "fast") {
        return Err(EngineError::Voice(
            "text-to-speech engine must be endpoint or fast".to_owned(),
        ));
    }
    settings.stt_base_url = settings.stt_base_url.trim().to_owned();
    settings.stt_model = settings.stt_model.trim().to_owned();
    settings.stt_language = settings.stt_language.trim().to_owned();
    settings.tts_base_url = settings.tts_base_url.trim().to_owned();
    settings.tts_model = settings.tts_model.trim().to_owned();
    settings.tts_voice = settings.tts_voice.trim().to_owned();
    settings.tts_format = settings.tts_format.trim().to_ascii_lowercase();
    settings.coding_provider_id = settings.coding_provider_id.trim().to_owned();
    settings.coding_model = settings.coding_model.trim().to_owned();
    settings.input_backend = settings.input_backend.trim().to_ascii_lowercase();
    if settings.input_backend.is_empty() {
        settings.input_backend = "auto".to_owned();
    }
    settings.wake_word = settings
        .wake_word
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if settings.wake_word.chars().count() > 40 {
        return Err(EngineError::Voice(
            "the wake word is longer than 40 characters".to_owned(),
        ));
    }
    if !settings
        .wake_word
        .chars()
        .all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '\'')
    {
        return Err(EngineError::Voice(
            "the wake word can only have letters, digits, spaces, - and '".to_owned(),
        ));
    }
    settings.wake_minutes = settings.wake_minutes.clamp(1, 60);
    settings.input_device = settings
        .input_device
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    if settings.tts_format.is_empty() {
        settings.tts_format = "wav".to_owned();
    }
    for (name, value, limit) in [
        ("STT base URL", settings.stt_base_url.as_str(), 2048),
        ("STT model", settings.stt_model.as_str(), 200),
        ("STT language", settings.stt_language.as_str(), 200),
        ("TTS base URL", settings.tts_base_url.as_str(), 2048),
        ("TTS model", settings.tts_model.as_str(), 200),
        ("TTS voice", settings.tts_voice.as_str(), 200),
        ("TTS format", settings.tts_format.as_str(), 32),
        ("input backend", settings.input_backend.as_str(), 32),
        (
            "input device",
            settings.input_device.as_deref().unwrap_or(""),
            512,
        ),
    ] {
        if value.chars().count() > limit {
            return Err(EngineError::Voice(format!(
                "{name} is longer than {limit} characters"
            )));
        }
    }
    if !settings.stt_base_url.is_empty() {
        validate_base_url(&settings.stt_base_url)?;
    }
    if !settings.tts_base_url.is_empty() {
        validate_base_url(&settings.tts_base_url)?;
    }
    match settings.stt_language_mode {
        LanguageMode::None => {}
        LanguageMode::Language => {
            if settings.stt_language.is_empty() {
                return Err(EngineError::Voice(
                    "language mode requires a language code".to_owned(),
                ));
            }
        }
        LanguageMode::Languages => {
            let languages: Vec<String> =
                serde_json::from_str(&settings.stt_language).map_err(|_| {
                    EngineError::Voice(
                        "languages mode expects a JSON array of language codes".to_owned(),
                    )
                })?;
            if languages.is_empty() {
                return Err(EngineError::Voice(
                    "languages mode requires at least one language code".to_owned(),
                ));
            }
        }
    }
    if !matches!(settings.tts_format.as_str(), "wav" | "mp3") {
        return Err(EngineError::Voice(
            "text-to-speech format must be wav or mp3".to_owned(),
        ));
    }
    if !engine_speech::capture_backends()
        .iter()
        .any(|backend| backend.id == settings.input_backend)
    {
        return Err(EngineError::Voice(format!(
            "unknown input backend: {}",
            settings.input_backend
        )));
    }
    Ok(settings)
}

fn validate_base_url(raw: &str) -> Result<(), EngineError> {
    engine_speech::validate_audio_base(raw).map_err(EngineError::from)
}

fn env_secret(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// Keep read-aloud focused on prose. Fenced code blocks are omitted and inline
/// code markers are removed instead of speaking punctuation verbatim.
pub(crate) fn speakable_text(raw: &str) -> String {
    let mut output = String::new();
    let mut in_fence = false;
    for line in raw.lines() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let cleaned = line.replace('`', "");
        if output.ends_with('\n') || output.is_empty() {
            output.push_str(&cleaned);
        } else {
            output.push(' ');
            output.push_str(&cleaned);
        }
        output.push('\n');
    }
    output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speakable_text_drops_fenced_code() {
        let text = speakable_text("First line.\n```rust\nfn main() {}\n```\nLast line.");
        assert_eq!(text, "First line.\nLast line.");
    }

    #[test]
    fn voice_settings_validation_accepts_tinyasr_stt_engine() {
        let base = VoiceSettings::default();
        let status = validate_voice_settings(VoiceSettings {
            stt_engine: " TinyASR ".to_owned(),
            ..base.clone()
        })
        .unwrap();
        assert_eq!(status.stt_engine, "tinyasr");
        let defaulted = validate_voice_settings(VoiceSettings {
            stt_engine: String::new(),
            ..base.clone()
        })
        .unwrap();
        assert_eq!(defaulted.stt_engine, "endpoint");
        assert!(
            validate_voice_settings(VoiceSettings {
                stt_engine: "cloud".to_owned(),
                ..base
            })
            .is_err()
        );
    }

    #[test]
    fn voice_settings_validation_rejects_bad_urls_and_language_modes() {
        let base = VoiceSettings::default();
        assert!(validate_voice_settings(base.clone()).is_ok());
        assert!(
            validate_voice_settings(VoiceSettings {
                stt_base_url: "ftp://example.com".to_owned(),
                ..base.clone()
            })
            .is_err()
        );
        assert!(
            validate_voice_settings(VoiceSettings {
                stt_language_mode: LanguageMode::Language,
                ..base.clone()
            })
            .is_err()
        );
        assert!(
            validate_voice_settings(VoiceSettings {
                stt_language_mode: LanguageMode::Languages,
                stt_language: "not-json".to_owned(),
                ..base
            })
            .is_err()
        );
    }
}
