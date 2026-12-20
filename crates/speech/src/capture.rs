use crate::SpeechError;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample, Stream, StreamConfig};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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

pub struct CaptureSession {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<Result<CapturedAudio, SpeechError>>>,
    info: CaptureInfo,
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
                while !worker_stop.load(Ordering::SeqCst)
                    && started.elapsed() < Duration::from_secs(u64::from(max_seconds))
                {
                    match sample_rx.recv_timeout(Duration::from_millis(25)) {
                        Ok(sample) => samples.push(sample),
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
    let mut backends = vec![CaptureBackendInfo {
        id: "auto".to_owned(),
        label: "Automatic (system default)".to_owned(),
    }];
    #[cfg(target_os = "linux")]
    {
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
    }
    backends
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
