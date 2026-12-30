use crate::SpeechError;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample, Stream, StreamConfig};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const READY_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone)]
pub struct InputDevice {
    pub name: String,
    pub default: bool,
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureBackendInfo {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct CaptureInfo {
    pub device: String,
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Debug)]
pub struct CapturedAudio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub dropped_frames: u64,
}

/// Live audio levels of an active capture (updated about every 50 ms).
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureLevels {
    pub rms: f32,
    pub peak: f32,
    pub elapsed_ms: u64,
}

struct LevelShared {
    rms: AtomicU32,
    peak: AtomicU32,
    samples: AtomicU64,
}

impl LevelShared {
    fn new() -> Self {
        Self {
            rms: AtomicU32::new(0.0_f32.to_bits()),
            peak: AtomicU32::new(0.0_f32.to_bits()),
            samples: AtomicU64::new(0),
        }
    }

    fn publish(&self, rms: f32, peak: f32, samples: u64) {
        self.rms.store(rms.to_bits(), Ordering::Relaxed);
        self.peak.store(peak.to_bits(), Ordering::Relaxed);
        self.samples.store(samples, Ordering::Relaxed);
    }
}

pub struct CaptureSession {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<Result<CapturedAudio, SpeechError>>>,
    info: CaptureInfo,
    levels: Arc<LevelShared>,
}

impl CaptureSession {
    pub fn start(
        device: Option<&str>,
        max_seconds: u32,
        backend: Option<&str>,
    ) -> Result<Self, SpeechError> {
        let max_seconds = max_seconds.clamp(1, 60);
        let host = host_for(backend)?;
        let selected = match device.map(str::trim).filter(|value| !value.is_empty()) {
            Some(name) => host
                .input_devices()
                .map_err(|error| SpeechError::Capture(error.to_string()))?
                .find(|candidate| candidate.to_string() == name)
                .ok_or_else(|| SpeechError::InputDeviceNotFound(name.to_owned()))?,
            None => host
                .default_input_device()
                .ok_or(SpeechError::NoInputDevice)?,
        };
        let config = selected
            .default_input_config()
            .map_err(|error| SpeechError::Capture(error.to_string()))?;
        let sample_format = config.sample_format();
        let sample_rate = config.sample_rate();
        let channels = config.channels();
        let stream_config: StreamConfig = config.into();
        let info = CaptureInfo {
            device: selected.to_string(),
            sample_rate,
            channels,
        };
        let (ready_tx, ready_rx) = sync_channel::<CaptureInfo>(1);
        let (sample_tx, sample_rx) = sync_channel::<f32>(16_384);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let dropped = Arc::new(AtomicU64::new(0));
        let worker_dropped = Arc::clone(&dropped);
        let error = Arc::new(Mutex::new(None::<String>));
        let worker_error = Arc::clone(&error);
        let levels = Arc::new(LevelShared::new());
        let worker_levels = Arc::clone(&levels);
        let ready_info = info.clone();
        let join = std::thread::Builder::new()
            .name("engine-speech-capture".to_owned())
            .spawn(move || -> Result<CapturedAudio, SpeechError> {
                let stream = build_stream(
                    &selected,
                    sample_format,
                    &stream_config,
                    channels,
                    sample_tx,
                    Arc::clone(&worker_dropped),
                    Arc::clone(&worker_error),
                    Arc::clone(&worker_stop),
                )?;
                stream
                    .play()
                    .map_err(|error| SpeechError::Capture(error.to_string()))?;
                if ready_tx.send(ready_info).is_err() {
                    return Err(SpeechError::Capture(
                        "the recording was cancelled before it started".to_owned(),
                    ));
                }
                let started = Instant::now();
                let mut samples = Vec::new();
                let window_len = ((sample_rate as usize) / 20).max(1);
                let mut window_sq = 0.0_f64;
                let mut window_peak = 0.0_f32;
                let mut window_count = 0_usize;
                while !worker_stop.load(Ordering::SeqCst)
                    && started.elapsed() < Duration::from_secs(u64::from(max_seconds))
                {
                    match sample_rx.recv_timeout(Duration::from_millis(25)) {
                        Ok(sample) => {
                            samples.push(sample);
                            window_sq += f64::from(sample) * f64::from(sample);
                            window_peak = window_peak.max(sample.abs());
                            window_count += 1;
                            if window_count >= window_len {
                                let rms = (window_sq / window_count as f64).sqrt() as f32;
                                worker_levels.publish(rms, window_peak, samples.len() as u64);
                                window_sq = 0.0;
                                window_peak = 0.0;
                                window_count = 0;
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                drop(stream);
                while let Ok(sample) = sample_rx.try_recv() {
                    samples.push(sample);
                }
                if let Ok(error) = worker_error.lock()
                    && let Some(error) = error.as_ref()
                {
                    return Err(SpeechError::Capture(error.clone()));
                }
                Ok(CapturedAudio {
                    samples,
                    sample_rate,
                    dropped_frames: worker_dropped.load(Ordering::SeqCst),
                })
            })
            .map_err(|error| SpeechError::Capture(error.to_string()))?;

        match ready_rx.recv_timeout(READY_TIMEOUT) {
            Ok(info) => Ok(Self {
                stop,
                join: Some(join),
                info,
                levels,
            }),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                stop.store(true, Ordering::SeqCst);
                let _ = join.join();
                Err(SpeechError::Capture(
                    "the microphone did not become ready in time".to_owned(),
                ))
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let result = join
                    .join()
                    .map_err(|_| SpeechError::Capture("the capture thread panicked".to_owned()))?;
                match result {
                    Err(error) => Err(error),
                    Ok(_) => Err(SpeechError::Capture(
                        "the capture thread stopped before sending its device information"
                            .to_owned(),
                    )),
                }
            }
        }
    }

    pub fn info(&self) -> &CaptureInfo {
        &self.info
    }

    /// Latest audio level window (~50 ms) and elapsed capture time.
    pub fn levels(&self) -> CaptureLevels {
        let rms = f32::from_bits(self.levels.rms.load(Ordering::Relaxed));
        let peak = f32::from_bits(self.levels.peak.load(Ordering::Relaxed));
        let samples = self.levels.samples.load(Ordering::Relaxed);
        let elapsed_ms = if self.info.sample_rate > 0 {
            samples.saturating_mul(1000) / u64::from(self.info.sample_rate)
        } else {
            0
        };
        CaptureLevels {
            rms,
            peak,
            elapsed_ms,
        }
    }

    pub fn stop(mut self) -> Result<CapturedAudio, SpeechError> {
        self.stop.store(true, Ordering::SeqCst);
        let Some(join) = self.join.take() else {
            return Err(SpeechError::Capture(
                "the recording was already stopped".to_owned(),
            ));
        };
        join.join()
            .map_err(|_| SpeechError::Capture("the capture thread panicked".to_owned()))?
    }
}

impl Drop for CaptureSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

pub fn capture_backends() -> Vec<CaptureBackendInfo> {
    let backends = vec![CaptureBackendInfo {
        id: "auto".to_owned(),
        label: "Automatic (system default)".to_owned(),
    }];
    #[cfg(target_os = "linux")]
    {
        let mut backends = backends;
        for id in cpal::available_hosts() {
            let (value, label) = match id {
                cpal::HostId::PulseAudio => ("pulseaudio", "PulseAudio"),
                cpal::HostId::Alsa => ("alsa", "ALSA"),
            };
            if backends.iter().any(|backend| backend.id == value) {
                continue;
            }
            backends.push(CaptureBackendInfo {
                id: value.to_owned(),
                label: label.to_owned(),
            });
        }
        backends
    }
    #[cfg(not(target_os = "linux"))]
    {
        backends
    }
}

fn host_for(backend: Option<&str>) -> Result<cpal::Host, SpeechError> {
    let selected = backend
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("auto")
        .to_ascii_lowercase();
    match selected.as_str() {
        "auto" => Ok(cpal::default_host()),
        #[cfg(target_os = "linux")]
        "pulseaudio" => host_from_id(cpal::HostId::PulseAudio),
        #[cfg(target_os = "linux")]
        "alsa" => host_from_id(cpal::HostId::Alsa),
        other => Err(SpeechError::InvalidSettings(format!(
            "unknown input backend: {other}"
        ))),
    }
}

#[cfg(target_os = "linux")]
fn host_from_id(id: cpal::HostId) -> Result<cpal::Host, SpeechError> {
    cpal::host_from_id(id)
        .map_err(|error| SpeechError::Capture(format!("audio backend unavailable: {error}")))
}

pub fn list_input_devices(backend: Option<&str>) -> Result<Vec<InputDevice>, SpeechError> {
    let host = host_for(backend)?;
    let default_name = host.default_input_device().map(|device| device.to_string());
    let devices = host
        .input_devices()
        .map_err(|error| SpeechError::Capture(error.to_string()))?;
    let mut result = Vec::new();
    for device in devices {
        let name = device.to_string();
        let Ok(config) = device.default_input_config() else {
            continue;
        };
        result.push(InputDevice {
            default: default_name.as_deref() == Some(name.as_str()),
            sample_rate: config.sample_rate(),
            channels: config.channels(),
            name,
        });
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
fn build_stream(
    device: &cpal::Device,
    format: SampleFormat,
    config: &StreamConfig,
    channels: u16,
    sender: SyncSender<f32>,
    dropped: Arc<AtomicU64>,
    error: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
) -> Result<Stream, SpeechError> {
    match format {
        SampleFormat::I8 => {
            build_typed_stream::<i8>(device, config, channels, sender, dropped, error, stop)
        }
        SampleFormat::I16 => {
            build_typed_stream::<i16>(device, config, channels, sender, dropped, error, stop)
        }
        SampleFormat::I32 => {
            build_typed_stream::<i32>(device, config, channels, sender, dropped, error, stop)
        }
        SampleFormat::F32 => {
            build_typed_stream::<f32>(device, config, channels, sender, dropped, error, stop)
        }
        SampleFormat::F64 => {
            build_typed_stream::<f64>(device, config, channels, sender, dropped, error, stop)
        }
        SampleFormat::U8 => {
            build_typed_stream::<u8>(device, config, channels, sender, dropped, error, stop)
        }
        SampleFormat::U16 => {
            build_typed_stream::<u16>(device, config, channels, sender, dropped, error, stop)
        }
        SampleFormat::U32 => {
            build_typed_stream::<u32>(device, config, channels, sender, dropped, error, stop)
        }
        other => Err(SpeechError::UnsupportedFormat(other.to_string())),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_typed_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    channels: u16,
    sender: SyncSender<f32>,
    dropped: Arc<AtomicU64>,
    error: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
) -> Result<Stream, SpeechError>
where
    T: SizedSample,
    f32: cpal::FromSample<T>,
{
    let frame_channels = usize::from(channels.max(1));
    device
        .build_input_stream::<T, _, _>(
            *config,
            move |data, _| {
                for frame in data.chunks(frame_channels) {
                    let mut sum = 0.0_f32;
                    for &sample in frame {
                        sum += sample.to_sample::<f32>();
                    }
                    let mono = sum / frame_channels as f32;
                    match sender.try_send(mono) {
                        Ok(()) => {}
                        Err(TrySendError::Full(_)) => {
                            dropped.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(TrySendError::Disconnected(_)) => return,
                    }
                }
            },
            move |stream_error| match stream_error.kind() {
                cpal::ErrorKind::Xrun
                | cpal::ErrorKind::RealtimeDenied
                | cpal::ErrorKind::DeviceChanged => {}
                _ => {
                    stop.store(true, Ordering::SeqCst);
                    if let Ok(mut slot) = error.lock()
                        && slot.is_none()
                    {
                        *slot = Some(stream_error.to_string());
                    }
                }
            },
            None,
        )
        .map_err(|error| SpeechError::Capture(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_backends_are_rejected_before_opening_a_device() {
        assert!(matches!(
            host_for(Some("not-a-backend")),
            Err(SpeechError::InvalidSettings(_))
        ));
        assert_eq!(capture_backends()[0].id, "auto");
        assert!(
            capture_backends()
                .iter()
                .all(|backend| backend.id != "pipewire")
        );
        assert!(matches!(
            host_for(Some("pipewire")),
            Err(SpeechError::InvalidSettings(_))
        ));
    }
}
