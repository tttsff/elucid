//! Reply playback that can be ducked or cut off in the middle of a word.
//!
//! Playing the voice here instead of in the webview keeps the delay to the first
//! sound short, joins sentences without gaps, and tells the listener how loud
//! the speakers are right now, which is how it knows a person from an echo.

use crate::SpeechError;
use crate::audio::resample_mono;
use crate::capture::{host_for, quick_config};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const READY_TIMEOUT: Duration = Duration::from_secs(10);
/// How fast the gain moves, per sample: about 15 ms for a full change at 48 kHz.
const GAIN_STEP: f32 = 1.0 / 720.0;

/// Played sound that nobody asks for is dropped after this long.
const KEPT_SECONDS: usize = 20;

struct Shared {
    queue: Mutex<VecDeque<f32>>,
    gain: AtomicU32,
    level: AtomicU32,
    /// What went to the speakers since somebody asked, silence included.
    played: Mutex<Vec<f32>>,
    stop: AtomicBool,
    /// The speakers went away or the stream can no longer play.
    lost: AtomicBool,
}

impl Shared {
    fn queue(&self) -> std::sync::MutexGuard<'_, VecDeque<f32>> {
        self.queue.lock().unwrap_or_else(|error| error.into_inner())
    }
}

pub struct Player {
    shared: Arc<Shared>,
    join: Option<JoinHandle<()>>,
    sample_rate: u32,
}

impl Player {
    pub fn start() -> Result<Self, SpeechError> {
        let host = host_for(None)?;
        let device = host
            .default_output_device()
            .ok_or_else(|| SpeechError::Capture("no output device is available".to_owned()))?;
        let config = device
            .default_output_config()
            .map_err(|error| SpeechError::Capture(error.to_string()))?;
        let format = config.sample_format();
        let sample_rate = config.sample_rate();
        let quick = quick_config(&config);
        let config: StreamConfig = config.into();
        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::new()),
            gain: AtomicU32::new(1.0_f32.to_bits()),
            level: AtomicU32::new(0.0_f32.to_bits()),
            played: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
            lost: AtomicBool::new(false),
        });
        let worker = Arc::clone(&shared);
        let (ready_tx, ready_rx) = sync_channel::<Result<(), SpeechError>>(1);
        let join = std::thread::Builder::new()
            .name("engine-speech-player".to_owned())
            .spawn(move || {
                let open = |config: StreamConfig| match format {
                    SampleFormat::F32 => output::<f32>(&device, config, Arc::clone(&worker)),
                    SampleFormat::I16 => output::<i16>(&device, config, Arc::clone(&worker)),
                    SampleFormat::I32 => output::<i32>(&device, config, Arc::clone(&worker)),
                    SampleFormat::U16 => output::<u16>(&device, config, Arc::clone(&worker)),
                    other => Err(SpeechError::UnsupportedFormat(other.to_string())),
                };
                let stream = open(quick).or_else(|_| open(config)).and_then(|stream| {
                    stream
                        .play()
                        .map_err(|error| SpeechError::Capture(error.to_string()))?;
                    Ok(stream)
                });
                let stream = match stream {
                    Ok(stream) => stream,
                    Err(error) => {
                        let _ = ready_tx.send(Err(error));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(()));
                while !worker.stop.load(Ordering::SeqCst) {
                    std::thread::park_timeout(Duration::from_millis(200));
                }
                drop(stream);
            })
            .map_err(|error| SpeechError::Capture(error.to_string()))?;
        match ready_rx.recv_timeout(READY_TIMEOUT) {
            Ok(Ok(())) => Ok(Self {
                shared,
                join: Some(join),
                sample_rate,
            }),
            Ok(Err(error)) => Err(error),
            Err(_) => {
                shared.stop.store(true, Ordering::SeqCst);
                Err(SpeechError::Capture(
                    "the speakers did not become ready in time".to_owned(),
                ))
            }
        }
    }

    /// Whether the speakers went away. Nothing more can be played then.
    pub fn lost(&self) -> bool {
        self.shared.lost.load(Ordering::SeqCst)
    }

    /// Queue mono samples right after whatever is still playing.
    pub fn play(&self, samples: &[f32], sample_rate: u32) -> Result<(), SpeechError> {
        if self.lost() {
            return Err(SpeechError::Capture(
                "the speakers are no longer available".to_owned(),
            ));
        }
        let samples = resample_mono(samples, sample_rate, self.sample_rate)?;
        self.shared.queue().extend(samples);
        Ok(())
    }

    /// Drop everything that has not been heard yet.
    pub fn clear(&self) {
        self.shared.queue().clear();
        self.set_gain(1.0);
    }

    pub fn set_gain(&self, gain: f32) {
        self.shared
            .gain
            .store(gain.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn is_playing(&self) -> bool {
        !self.shared.queue().is_empty()
    }

    /// Loudest recent output (RMS, fading over about a quarter of a second, so
    /// that it still covers the sound on its way from the speakers).
    pub fn level(&self) -> f32 {
        f32::from_bits(self.shared.level.load(Ordering::Relaxed))
    }
}

impl Player {
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Everything played since the last call, at [`Player::sample_rate`]. The
    /// reference for taking the reply out of the microphone.
    pub fn take_played(&self) -> Vec<f32> {
        std::mem::take(
            &mut *self
                .shared
                .played
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
        )
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            join.thread().unpark();
            let _ = join.join();
        }
    }
}

fn output<T>(
    device: &cpal::Device,
    config: StreamConfig,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, SpeechError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels.max(1));
    let rate = config.sample_rate.max(1) as f32;
    let mut gain = 1.0_f32;
    let errors = Arc::clone(&shared);
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _| {
                let target = f32::from_bits(shared.gain.load(Ordering::Relaxed));
                let frames = data.len() / channels;
                let mut energy = 0.0_f32;
                let mut mono = Vec::with_capacity(frames);
                {
                    let mut queue = shared.queue();
                    for frame in data.chunks_mut(channels) {
                        gain += (target - gain).clamp(-GAIN_STEP, GAIN_STEP);
                        let sample = queue.pop_front().unwrap_or(0.0) * gain;
                        energy += sample * sample;
                        mono.push(sample);
                        frame.fill(T::from_sample(sample));
                    }
                }
                if let Ok(mut played) = shared.played.lock() {
                    // Nobody listens while the microphone is off.
                    if played.len() > rate as usize * KEPT_SECONDS {
                        played.clear();
                    }
                    played.append(&mut mono);
                }
                let rms = (energy / frames.max(1) as f32).sqrt();
                let before = f32::from_bits(shared.level.load(Ordering::Relaxed));
                let fade = (-(frames as f32 / rate) / 0.25).exp();
                shared
                    .level
                    .store(rms.max(before * fade).to_bits(), Ordering::Relaxed);
            },
            {
                move |error: cpal::Error| {
                    eprintln!("elucid: reply playback: {error}");
                    if !matches!(
                        error.kind(),
                        cpal::ErrorKind::Xrun
                            | cpal::ErrorKind::RealtimeDenied
                            | cpal::ErrorKind::DeviceChanged
                    ) {
                        // Nothing plays what is queued: the reply would never end.
                        errors.queue().clear();
                        errors.lost.store(true, Ordering::SeqCst);
                    }
                }
            },
            None,
        )
        .map_err(|error| SpeechError::Capture(error.to_string()))
}
