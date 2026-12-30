//! Voice ID: who is speaking.
//!
//! An optional, local check that a spoken command comes from the person who set
//! voice mode up. Three sentences read aloud are turned into one small vector
//! (WeSpeaker ResNet34, 26 MB ONNX, CC-BY-4.0); every later command is compared
//! with it by cosine similarity. Only the vector is stored, never the audio.

use crate::engine::Engine;
use crate::error::EngineError;
use engine_speech::{CaptureSession, decode_wav, prepare_for_stt};
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

pub const VOICE_ID_MODEL_ID: &str = "onnx-community/wespeaker-voxceleb-resnet34-LM";
pub const VOICE_ID_LICENSE: &str = "CC-BY-4.0 (WeSpeaker ResNet34-LM)";
pub const VOICE_ID_PAGE_URL: &str =
    "https://huggingface.co/onnx-community/wespeaker-voxceleb-resnet34-LM";
const MODEL_URL: &str = "https://huggingface.co/onnx-community/wespeaker-voxceleb-resnet34-LM/resolve/main/onnx/model.onnx";
const MODEL_BYTES: u64 = 26_535_549;
const MODEL_SHA256: &str = "3955447b0499dc9e0a4541a895df08b03c69098eba4e56c02b5603e9f7f4fcbb";
/// Sentences to read aloud. Three are enough for a first version of the voice.
pub const REQUIRED_SAMPLES: usize = 3;
/// How alike a command must sound to count as the same person. The model puts
/// one voice at 0.65 and up and two different voices below 0.2.
pub const MATCH_THRESHOLD: f32 = 0.45;
const PROFILE_KEY: &str = "voice.id.profile.v1";
const PROGRESS_KEY: &str = "voice.id.progress.v1";
const ENABLED_KEY: &str = "voice.id.enabled.v1";
const PROGRESS_STEP: u64 = 512 * 1024;
const SAMPLE_RATE: u32 = 16_000;
const LONGEST_ENROLL_MS: u32 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceIdModelState {
    Missing,
    Downloading,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceIdStatus {
    pub model: VoiceIdModelState,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
    pub model_id: String,
    pub license: String,
    pub page_url: String,
    pub enrolled: bool,
    pub enabled: bool,
    /// Sentences recorded so far for the voice being set up.
    pub samples: u8,
    pub required: u8,
    pub threshold: f32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceIdEnrollment {
    pub status: VoiceIdStatus,
    /// The recording had no usable speech.
    pub too_short: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    model: String,
    dimension: usize,
    embedding: Vec<f32>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    samples: Vec<Vec<f32>>,
}

struct Slot {
    state: VoiceIdModelState,
    bytes: u64,
    error: Option<String>,
}

pub struct VoiceIdRuntime {
    dir: PathBuf,
    slot: Mutex<Slot>,
    operation: Mutex<()>,
    session: Mutex<Option<ort::session::Session>>,
    capture: Mutex<Option<CaptureSession>>,
}

fn failure(message: impl Into<String>) -> EngineError {
    EngineError::Voice(message.into())
}

impl VoiceIdRuntime {
    pub fn new(data_dir: &Path) -> Self {
        let dir = data_dir.join("models").join("voice-id");
        let state = if dir.join("wespeaker.onnx").is_file() {
            VoiceIdModelState::Ready
        } else {
            VoiceIdModelState::Missing
        };
        Self {
            dir,
            slot: Mutex::new(Slot {
                state,
                bytes: 0,
                error: None,
            }),
            operation: Mutex::new(()),
            session: Mutex::new(None),
            capture: Mutex::new(None),
        }
    }

    fn model_path(&self) -> PathBuf {
        self.dir.join("wespeaker.onnx")
    }

    pub fn status(&self, store: &engine_store::Store) -> VoiceIdStatus {
        let ready = self.model_path().is_file();
        let slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
        let (state, bytes) = if ready {
            (VoiceIdModelState::Ready, MODEL_BYTES)
        } else if matches!(slot.state, VoiceIdModelState::Downloading) {
            (VoiceIdModelState::Downloading, slot.bytes)
        } else if matches!(slot.state, VoiceIdModelState::Failed) {
            (VoiceIdModelState::Failed, slot.bytes)
        } else {
            (VoiceIdModelState::Missing, 0)
        };
        drop(slot);
        let profile = profile_of(store);
        let samples = progress_of(store).samples.len().min(REQUIRED_SAMPLES) as u8;
        VoiceIdStatus {
            model: state,
            bytes_downloaded: bytes,
            total_bytes: MODEL_BYTES,
            error: self.slot.lock().ok().and_then(|slot| slot.error.clone()),
            model_id: VOICE_ID_MODEL_ID.to_owned(),
            license: VOICE_ID_LICENSE.to_owned(),
            page_url: VOICE_ID_PAGE_URL.to_owned(),
            enrolled: profile.is_some(),
            enabled: bool_of(store, ENABLED_KEY),
            samples,
            required: REQUIRED_SAMPLES as u8,
            threshold: MATCH_THRESHOLD,
        }
    }

    /// Download and check the model, once.
    pub fn prepare(&self) -> Result<(), EngineError> {
        let _operation = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self.model_path().is_file() {
            return Ok(());
        }
        {
            let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
            slot.state = VoiceIdModelState::Downloading;
            slot.bytes = 0;
            slot.error = None;
        }
        let result = self.download();
        let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
        match &result {
            Ok(()) => {
                slot.state = VoiceIdModelState::Ready;
                slot.bytes = MODEL_BYTES;
                slot.error = None;
            }
            Err(error) => {
                slot.state = VoiceIdModelState::Failed;
                slot.error = Some(error.to_string());
            }
        }
        result
    }

    fn download(&self) -> Result<(), EngineError> {
        fs::create_dir_all(&self.dir)?;
        let client = Client::builder()
            .redirect(Policy::limited(8))
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(900))
            .build()
            .map_err(|error| failure(format!("http client: {error}")))?;
        let mut response = client
            .get(MODEL_URL)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|error| failure(format!("could not download the voice model: {error}")))?;
        let part = self.dir.join("wespeaker.onnx.part");
        let mut out = File::create(&part)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; 256 * 1024];
        let (mut written, mut reported) = (0_u64, 0_u64);
        loop {
            let read = response
                .read(&mut buffer)
                .map_err(|error| failure(format!("the voice model download broke off: {error}")))?;
            if read == 0 {
                break;
            }
            out.write_all(&buffer[..read])?;
            hasher.update(&buffer[..read]);
            written += read as u64;
            if written > MODEL_BYTES {
                break;
            }
            if written - reported >= PROGRESS_STEP {
                reported = written;
                self.slot
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .bytes = written;
            }
        }
        out.sync_all()?;
        drop(out);
        let sum = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        if written != MODEL_BYTES || sum != MODEL_SHA256 {
            let _ = fs::remove_file(&part);
            return Err(failure(
                "the voice model is not the file that was expected; nothing was installed",
            ));
        }
        fs::rename(&part, self.model_path())?;
        Ok(())
    }

    fn embedding(&self, samples: &[f32]) -> Result<Vec<f32>, EngineError> {
        let features = fbank(samples);
        let frames = features.len() / 80;
        if frames < 9 {
            return Err(failure("the recording is too short to recognize a voice"));
        }
        let mut slot = self
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if slot.is_none() {
            if !self.model_path().is_file() {
                return Err(failure("download the voice model first"));
            }
            let environment =
                engine_search::onnx_environment().map_err(|e| failure(e.to_string()))?;
            let mut builder = ort::session::Session::builder(environment)
                .map_err(|e| failure(format!("could not open the voice model: {e}")))?
                .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)
                .map_err(|e| failure(e.to_string()))?
                .with_intra_threads(2)
                .map_err(|e| failure(e.to_string()))?;
            let session = builder
                .commit_from_file(self.model_path())
                .map_err(|e| failure(format!("could not load the voice model: {e}")))?;
            *slot = Some(session);
        }
        let input = ndarray::Array3::from_shape_vec((1, frames, 80), features)
            .map_err(|e| failure(format!("could not shape the voice features: {e}")))?;
        let value = ort::value::Value::from_array(input)
            .map_err(|e| failure(format!("could not build the voice tensor: {e}")))?;
        let outputs = slot
            .as_mut()
            .expect("session was just loaded")
            .run(ort::inputs!["input_features" => value])
            .map_err(|e| failure(format!("voice embedding failed: {e}")))?;
        let (_, output) = outputs
            .iter()
            .next()
            .ok_or_else(|| failure("the voice model returned nothing"))?;
        let (_, data) = output
            .try_extract_tensor::<f32>()
            .map_err(|e| failure(format!("could not read the voice embedding: {e}")))?;
        let norm = data.iter().map(|value| value * value).sum::<f32>().sqrt();
        if !norm.is_finite() || norm <= 0.0 {
            return Err(failure("the voice model returned an empty embedding"));
        }
        Ok(data.iter().map(|value| value / norm).collect())
    }

    fn enroll_start(&self, device: Option<&str>, backend: &str) -> Result<(), EngineError> {
        if !self.model_path().is_file() {
            return Err(failure("download the voice model first"));
        }
        let mut capture = self
            .capture
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if capture.is_some() {
            return Err(failure("a voice recording is already running"));
        }
        *capture = Some(CaptureSession::start(
            device,
            LONGEST_ENROLL_MS / 1000,
            Some(backend),
        )?);
        Ok(())
    }

    fn enroll_cancel(&self) {
        let capture = self
            .capture
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(session) = capture {
            let _ = session.stop();
        }
    }

    fn enroll_finish(&self, store: &engine_store::Store) -> Result<bool, EngineError> {
        let capture = self
            .capture
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
            .ok_or_else(|| failure("no voice recording is running"))?;
        let captured = capture.stop()?;
        let (wav, _) = match prepare_for_stt(captured.samples, captured.sample_rate, 10) {
            Ok(wav) => wav,
            Err(
                engine_speech::SpeechError::RecordingSilent
                | engine_speech::SpeechError::RecordingTooShort,
            ) => {
                return Ok(false);
            }
            Err(error) => return Err(error.into()),
        };
        let (samples, _rate) = decode_wav(&wav)?;
        let embedding = self.embedding(&samples)?;
        let mut progress = progress_of(store);
        progress.samples.push(embedding);
        if progress.samples.len() >= REQUIRED_SAMPLES {
            let mut average = vec![0.0_f32; progress.samples[0].len()];
            for sample in &progress.samples {
                for (sum, value) in average.iter_mut().zip(sample) {
                    *sum += value;
                }
            }
            let norm = average
                .iter()
                .map(|value| value * value)
                .sum::<f32>()
                .sqrt();
            if norm <= 0.0 || !norm.is_finite() {
                return Err(failure("the voice recordings did not give a usable voice"));
            }
            for value in &mut average {
                *value /= norm;
            }
            let profile = Profile {
                model: VOICE_ID_MODEL_ID.to_owned(),
                dimension: average.len(),
                embedding: average,
            };
            store.set_app_setting(
                PROFILE_KEY,
                &serde_json::to_string(&profile).map_err(|e| failure(e.to_string()))?,
            )?;
            store.set_app_setting(PROGRESS_KEY, "")?;
            store.set_app_setting(ENABLED_KEY, "1")?;
        } else {
            store.set_app_setting(
                PROGRESS_KEY,
                &serde_json::to_string(&progress).map_err(|e| failure(e.to_string()))?,
            )?;
        }
        Ok(true)
    }

    /// Whether a recording sounds like the enrolled voice. False when nobody is
    /// enrolled or the recording is too short to tell.
    pub fn matches(
        &self,
        store: &engine_store::Store,
        samples: &[f32],
    ) -> Result<bool, EngineError> {
        let Some(profile) = profile_of(store) else {
            return Ok(true);
        };
        if samples.len() < (SAMPLE_RATE as usize * 35) / 100 {
            return Ok(false);
        }
        let embedding = self.embedding(samples)?;
        if embedding.len() != profile.dimension {
            return Ok(false);
        }
        let similarity: f32 = embedding
            .iter()
            .zip(&profile.embedding)
            .map(|(left, right)| left * right)
            .sum();
        Ok(similarity >= MATCH_THRESHOLD)
    }
}

fn profile_of(store: &engine_store::Store) -> Option<Profile> {
    store
        .app_setting(PROFILE_KEY)
        .ok()
        .flatten()
        .filter(|raw| !raw.trim().is_empty())
        .and_then(|raw| serde_json::from_str::<Profile>(&raw).ok())
        .filter(|profile| {
            profile.model == VOICE_ID_MODEL_ID
                && profile.dimension > 0
                && profile.embedding.len() == profile.dimension
        })
}

fn progress_of(store: &engine_store::Store) -> Progress {
    store
        .app_setting(PROGRESS_KEY)
        .ok()
        .flatten()
        .filter(|raw| !raw.trim().is_empty())
        .and_then(|raw| serde_json::from_str::<Progress>(&raw).ok())
        .unwrap_or_default()
}

fn bool_of(store: &engine_store::Store, key: &str) -> bool {
    store
        .app_setting(key)
        .ok()
        .flatten()
        .is_some_and(|value| matches!(value.trim(), "1" | "true" | "yes" | "on"))
}

// ---------------------------------------------------------------------------
// Features: what the model hears (Kaldi fbank, hamming window, 80 mel bins,
// 25 ms frames every 10 ms, per-utterance mean removed).
// ---------------------------------------------------------------------------

const BINS: usize = 80;
const LEN: usize = 400;
const SHIFT: usize = 160;
const FFT: usize = 512;

struct Bank {
    window: Vec<f32>,
    mel: Vec<(usize, Vec<f32>)>,
    tw: Vec<(f32, f32)>,
}

fn mel(f: f64) -> f64 {
    1127.0 * (1.0 + f / 700.0).ln()
}

impl Bank {
    fn new() -> Self {
        let window = (0..LEN)
            .map(|i| {
                let t = i as f64 / (LEN - 1) as f64;
                (0.54 - 0.46 * (2.0 * std::f64::consts::PI * t).cos()) as f32
            })
            .collect();
        let (lo, hi) = (mel(20.0), mel(f64::from(SAMPLE_RATE / 2)));
        let delta = (hi - lo) / (BINS + 1) as f64;
        let mel = (0..BINS)
            .map(|b| {
                let (l, m, r) = (
                    lo + b as f64 * delta,
                    lo + (b + 1) as f64 * delta,
                    lo + (b + 2) as f64 * delta,
                );
                let mut first = usize::MAX;
                let mut w = Vec::new();
                for k in 0..FFT / 2 {
                    let x = mel(k as f64 * f64::from(SAMPLE_RATE) / FFT as f64);
                    if x > l && x < r {
                        if first == usize::MAX {
                            first = k;
                        }
                        w.push(if x <= m {
                            ((x - l) / (m - l)) as f32
                        } else {
                            ((r - x) / (r - m)) as f32
                        });
                    }
                }
                (first, w)
            })
            .collect();
        let tw = (0..FFT / 2)
            .map(|k| {
                let a = -2.0 * std::f32::consts::PI * k as f32 / FFT as f32;
                (a.cos(), a.sin())
            })
            .collect();
        Self { window, mel, tw }
    }

    fn frame(&self, x: &[f32], start: usize, out: &mut [f32]) {
        let mut w = [0f32; LEN];
        for (j, value) in w.iter_mut().enumerate() {
            *value = x.get(start + j).copied().unwrap_or(0.0);
        }
        let mean = w.iter().sum::<f32>() / LEN as f32;
        for value in w.iter_mut() {
            *value -= mean;
        }
        for j in (1..LEN).rev() {
            w[j] -= 0.97 * w[j - 1];
        }
        w[0] -= 0.97 * w[0];
        // Real 512-point FFT through a 256-point complex one.
        const H: usize = FFT / 2;
        let (mut re, mut im) = ([0f32; H], [0f32; H]);
        for k in 0..LEN / 2 {
            re[k] = w[2 * k] * self.window[2 * k];
            im[k] = w[2 * k + 1] * self.window[2 * k + 1];
        }
        let mut j = 0;
        for i in 1..H {
            let mut bit = H >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= H {
            let step = FFT / len;
            for s in (0..H).step_by(len) {
                for k in 0..len / 2 {
                    let (c, d) = self.tw[k * step];
                    let (a, b) = (s + k, s + k + len / 2);
                    let (xr, xi) = (re[b] * c - im[b] * d, re[b] * d + im[b] * c);
                    re[b] = re[a] - xr;
                    im[b] = im[a] - xi;
                    re[a] += xr;
                    im[a] += xi;
                }
            }
            len <<= 1;
        }
        let mut power = [0f32; H];
        let first = re[0] + im[0];
        power[0] = first * first;
        for k in 1..H / 2 {
            let other = H - k;
            let (zr, zi) = (re[k], im[k]);
            let (or, oi) = (re[other], im[other]);
            let (er, ei) = (0.5 * (zr + or), 0.5 * (zi - oi));
            let (sr, si) = (0.5 * (zi + oi), 0.5 * (or - zr));
            let (c, s) = self.tw[k];
            let (tr, ti) = (sr * c - si * s, sr * s + si * c);
            power[k] = (er + tr) * (er + tr) + (ei + ti) * (ei + ti);
            power[other] = (er - tr) * (er - tr) + (ti - ei) * (ti - ei);
        }
        power[H / 2] = re[H / 2] * re[H / 2] + im[H / 2] * im[H / 2];
        for (out, m) in out.iter_mut().zip(&self.mel) {
            let energy: f32 = m.1.iter().zip(&power[m.0..]).map(|(a, b)| a * b).sum();
            *out = energy.max(1.0e-10).ln();
        }
    }
}

/// Log-mel features of 16 kHz audio, mean-removed so that the microphone and
/// the loudness of the room matter less than the voice.
fn fbank(samples: &[f32]) -> Vec<f32> {
    if samples.len() < LEN {
        return Vec::new();
    }
    let frames = (samples.len() - LEN) / SHIFT + 1;
    let bank = Bank::new();
    let mut out = vec![0f32; frames * BINS];
    for index in 0..frames {
        bank.frame(
            samples,
            index * SHIFT,
            &mut out[index * BINS..(index + 1) * BINS],
        );
    }
    let mut mean = vec![0f32; BINS];
    for frame in out.as_chunks::<BINS>().0 {
        for (sum, value) in mean.iter_mut().zip(frame) {
            *sum += value;
        }
    }
    for value in &mut mean {
        *value /= frames as f32;
    }
    for frame in out.as_chunks_mut::<BINS>().0 {
        for (value, mean) in frame.iter_mut().zip(&mean) {
            *value -= mean;
        }
    }
    out
}

#[cfg(test)]
fn cosine(left: &[f32], right: &[f32]) -> f32 {
    left.iter().zip(right).map(|(a, b)| a * b).sum()
}

impl Engine {
    fn voice_id_runtime(&self) -> std::sync::Arc<VoiceIdRuntime> {
        std::sync::Arc::clone(&self.inner.voice_id)
    }

    pub fn voice_id_status(&self) -> VoiceIdStatus {
        self.voice_id_runtime().status(&self.retention_store())
    }

    pub async fn prepare_voice_id_model(&self) -> Result<VoiceIdStatus, EngineError> {
        let runtime = self.voice_id_runtime();
        tokio::task::spawn_blocking(move || runtime.prepare()).await??;
        Ok(self.voice_id_status())
    }

    pub async fn voice_id_enroll_start(&self) -> Result<(), EngineError> {
        let runtime = self.voice_id_runtime();
        let settings = self.voice_settings()?;
        let device = settings.input_device.clone();
        let backend = settings.input_backend.clone();
        tokio::task::spawn_blocking(move || runtime.enroll_start(device.as_deref(), &backend))
            .await?
    }

    pub async fn voice_id_enroll_cancel(&self) -> Result<(), EngineError> {
        let runtime = self.voice_id_runtime();
        tokio::task::spawn_blocking(move || runtime.enroll_cancel()).await?;
        Ok(())
    }

    pub async fn voice_id_enroll_finish(&self) -> Result<VoiceIdEnrollment, EngineError> {
        let runtime = self.voice_id_runtime();
        let store = self.retention_store();
        let accepted = tokio::task::spawn_blocking(move || runtime.enroll_finish(&store)).await??;
        Ok(VoiceIdEnrollment {
            status: self.voice_id_status(),
            too_short: !accepted,
        })
    }

    pub fn voice_id_reset(&self) -> Result<VoiceIdStatus, EngineError> {
        self.voice_id_runtime().enroll_cancel();
        let store = self.retention_store();
        store.set_app_setting(PROFILE_KEY, "")?;
        store.set_app_setting(PROGRESS_KEY, "")?;
        store.set_app_setting(ENABLED_KEY, "0")?;
        Ok(self.voice_id_status())
    }

    pub fn voice_id_set_enabled(&self, enabled: bool) -> Result<VoiceIdStatus, EngineError> {
        if enabled && !self.voice_id_status().enrolled {
            return Err(failure("set up your voice first"));
        }
        self.retention_store()
            .set_app_setting(ENABLED_KEY, if enabled { "1" } else { "0" })?;
        Ok(self.voice_id_status())
    }

    /// The verifier voice mode uses, when a voice is enrolled and switched on.
    pub(crate) fn voice_id_check(&self) -> Option<std::sync::Arc<VoiceIdRuntime>> {
        let status = self.voice_id_status();
        (status.enrolled && status.enabled && status.model == VoiceIdModelState::Ready)
            .then(|| self.voice_id_runtime())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32, hz: f32) -> Vec<f32> {
        (0..(seconds * SAMPLE_RATE as f32) as usize)
            .map(|i| (i as f32 / SAMPLE_RATE as f32 * hz * std::f32::consts::TAU).sin() * 0.3)
            .collect()
    }

    #[test]
    fn features_have_a_row_per_frame_of_ten_milliseconds() {
        let features = fbank(&tone(1.0, 220.0));
        assert_eq!(features.len(), ((16_000 - LEN) / SHIFT + 1) * BINS);
        assert!(features.iter().all(|value| value.is_finite()));
        assert!(fbank(&[0.0; 200]).is_empty());
    }

    #[test]
    fn similarity_is_the_cosine_of_unit_vectors() {
        let a = [1.0_f32, 0.0, 0.0];
        assert!((cosine(&a, &a) - 1.0).abs() < 1e-6);
        assert!(cosine(&a, &[0.0, 1.0, 0.0]).abs() < 1e-6);
    }

    /// Needs the real model and two-speaker clip:
    /// `ELUCID_TEST_VOICE_ID=<wav with two speakers, segments known>`.
    #[test]
    fn the_model_puts_one_voice_together_and_two_apart() {
        let (Some(data), Some(clip)) = (
            std::env::var_os("ELUCID_TEST_DATA_DIR"),
            std::env::var_os("ELUCID_TEST_VOICE_ID"),
        ) else {
            return;
        };
        let runtime = VoiceIdRuntime::new(Path::new(&data));
        if !runtime.model_path().is_file() {
            return;
        }
        let (samples, rate) = decode_wav(&std::fs::read(&clip).unwrap()).unwrap();
        let samples = engine_speech::resample_mono(&samples, rate, SAMPLE_RATE).unwrap();
        let at = |from: f32, to: f32| {
            samples[(from * SAMPLE_RATE as f32) as usize..(to * SAMPLE_RATE as f32) as usize]
                .to_vec()
        };
        // 1-two-speakers-en.wav: speaker A in 1.5-3.4 and 4.5-6.3, speaker B in 9.4-11.4 and 12.3-14.6.
        let a1 = runtime.embedding(&at(1.5, 3.4)).unwrap();
        let a2 = runtime.embedding(&at(4.5, 6.3)).unwrap();
        let b1 = runtime.embedding(&at(9.4, 11.4)).unwrap();
        let b2 = runtime.embedding(&at(12.3, 14.6)).unwrap();
        let same = (cosine(&a1, &a2) + cosine(&b1, &b2)) / 2.0;
        let other =
            (cosine(&a1, &b1) + cosine(&a1, &b2) + cosine(&a2, &b1) + cosine(&a2, &b2)) / 4.0;
        eprintln!("same speaker {same:.2}, different speakers {other:.2}");
        assert!(same > MATCH_THRESHOLD);
        assert!(other < MATCH_THRESHOLD - 0.2);
        // The same check with a stored voice print.
        let root = tempfile::tempdir().unwrap();
        let engine = Engine::new(&root.path().join("data")).unwrap();
        let mut average: Vec<f32> = a1.iter().zip(&a2).map(|(x, y)| x + y).collect();
        let norm = average.iter().map(|v| v * v).sum::<f32>().sqrt();
        for v in &mut average {
            *v /= norm;
        }
        let profile = Profile {
            model: VOICE_ID_MODEL_ID.to_owned(),
            dimension: average.len(),
            embedding: average,
        };
        engine
            .retention_store()
            .set_app_setting(PROFILE_KEY, &serde_json::to_string(&profile).unwrap())
            .unwrap();
        let store = engine.retention_store();
        assert!(runtime.matches(&store, &at(1.5, 3.4)).unwrap());
        assert!(!runtime.matches(&store, &at(9.4, 11.4)).unwrap());
        assert!(!runtime.matches(&store, &vec![0.0; 2_000]).unwrap());
    }

    #[test]
    fn status_starts_without_a_model_or_a_voice() {
        let root = tempfile::tempdir().unwrap();
        let engine = Engine::new(&root.path().join("data")).unwrap();
        let status = engine.voice_id_status();
        assert_eq!(status.model, VoiceIdModelState::Missing);
        assert!(!status.enrolled && !status.enabled);
        assert!(engine.voice_id_set_enabled(true).is_err());
        assert!(engine.voice_id_reset().unwrap().samples == 0);
    }
}
