use crate::SpeechError;
use rubato::{FftFixedIn, Resampler};
use std::io::Cursor;

const STT_SAMPLE_RATE: u32 = 16_000;
const MIN_RECORDING_SECONDS: f32 = 0.2;
const SILENCE_PEAK: f32 = 0.0001;
const TRIM_FRAME_SECONDS: f32 = 0.02;
const TRIM_PAD_SECONDS: f32 = 0.12;

/// Trim leading and trailing silence (20 ms RMS frames) with a short padding
/// around the speech. Keeps long idle stretches out of the STT model, whose
/// audio encoder only holds ~30 seconds of positions.
fn trim_silence(samples: Vec<f32>, sample_rate: u32) -> Vec<f32> {
    if samples.is_empty() || sample_rate == 0 {
        return samples;
    }
    let frame = ((sample_rate as f32) * TRIM_FRAME_SECONDS).round().max(1.0) as usize;
    let frames = samples.len() / frame;
    if frames == 0 {
        return samples;
    }
    let mut frame_rms = Vec::with_capacity(frames);
    let mut peak_frame_rms = 0.0_f32;
    for index in 0..frames {
        let slice = &samples[index * frame..(index + 1) * frame];
        let sum: f64 = slice
            .iter()
            .map(|sample| f64::from(*sample) * f64::from(*sample))
            .sum();
        let rms = (sum / frame as f64).sqrt() as f32;
        peak_frame_rms = peak_frame_rms.max(rms);
        frame_rms.push(rms);
    }
    let gate = (peak_frame_rms * 0.04).max(0.0015);
    let Some(first) = frame_rms.iter().position(|rms| *rms >= gate) else {
        return samples;
    };
    let Some(last) = frame_rms.iter().rposition(|rms| *rms >= gate) else {
        return samples;
    };
    let pad_frames = ((sample_rate as f32 * TRIM_PAD_SECONDS) / frame as f32).ceil() as usize;
    let start_frame = first.saturating_sub(pad_frames);
    let end_frame = (last + 1 + pad_frames).min(frames);
    let start = start_frame * frame;
    let end = (end_frame * frame).min(samples.len());
    samples[start..end].to_vec()
}

/// Downsampled-to-16-kHz mono WAV used for STT. The input is always mono, as
/// mixed by the capture callback.
pub fn prepare_for_stt(
    samples: Vec<f32>,
    sample_rate: u32,
    max_seconds: u32,
) -> Result<(Vec<u8>, u64), SpeechError> {
    if sample_rate == 0 {
        return Err(SpeechError::Capture(
            "the audio device reported a zero sample rate".to_owned(),
        ));
    }
    if samples.is_empty() {
        return Err(SpeechError::RecordingTooShort);
    }
    let duration_seconds = samples.len() as f32 / sample_rate as f32;
    if duration_seconds < MIN_RECORDING_SECONDS {
        return Err(SpeechError::RecordingTooShort);
    }
    // Sound servers do hand out values that are not numbers.
    let mut samples = samples
        .into_iter()
        .map(|sample| if sample.is_finite() { sample } else { 0.0 })
        .collect::<Vec<_>>();
    // A recording that ran a moment past its limit keeps the limit.
    samples.truncate(sample_rate as usize * max_seconds as usize);
    // Far more than the limit was never recorded under it.
    if duration_seconds > max_seconds as f32 + 1.0 {
        return Err(SpeechError::Capture(
            "the captured audio exceeded its maximum duration".to_owned(),
        ));
    }
    let peak = samples
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    if peak < SILENCE_PEAK {
        return Err(SpeechError::RecordingSilent);
    }
    let samples = trim_silence(samples, sample_rate);
    if (samples.len() as f32 / sample_rate as f32) < MIN_RECORDING_SECONDS {
        return Err(SpeechError::RecordingTooShort);
    }
    let duration_seconds = samples.len() as f32 / sample_rate as f32;
    let resampled = if sample_rate == STT_SAMPLE_RATE {
        samples
    } else {
        resample_mono(&samples, sample_rate, STT_SAMPLE_RATE)?
    };
    let wav = encode_wav_pcm16(&resampled, STT_SAMPLE_RATE)?;
    Ok((wav, (duration_seconds * 1000.0).round() as u64))
}

pub fn resample_mono(
    samples: &[f32],
    input_rate: u32,
    output_rate: u32,
) -> Result<Vec<f32>, SpeechError> {
    if input_rate == 0 || output_rate == 0 {
        return Err(SpeechError::Capture(
            "resampling requires non-zero sample rates".to_owned(),
        ));
    }
    if input_rate == output_rate || samples.is_empty() {
        return Ok(samples.to_vec());
    }
    let mut resampler =
        FftFixedIn::<f32>::new(input_rate as usize, output_rate as usize, 1024, 2, 1).map_err(
            |error| SpeechError::Capture(format!("could not create the resampler: {error}")),
        )?;
    let target =
        ((samples.len() as f64) * (output_rate as f64) / (input_rate as f64)).round() as usize;
    let delay = resampler.output_delay();
    let mut output = Vec::with_capacity(target + delay);
    let mut position = 0_usize;
    let mut iterations = 0_usize;
    while position < samples.len() {
        let needed = resampler.input_frames_next();
        let take = needed.min(samples.len() - position);
        let mut chunk = vec![0.0_f32; needed];
        chunk[..take].copy_from_slice(&samples[position..position + take]);
        let produced = resampler
            .process(&[chunk], None)
            .map_err(|error| SpeechError::Capture(format!("resampling failed: {error}")))?;
        output.extend_from_slice(&produced[0]);
        position += take;
        iterations += 1;
        if iterations > 1_000_000 {
            return Err(SpeechError::Capture(
                "resampling did not make progress".to_owned(),
            ));
        }
        if take < needed {
            break;
        }
    }
    while output.len() < target + delay {
        let needed = resampler.input_frames_next();
        let produced = resampler
            .process(&[vec![0.0_f32; needed]], None)
            .map_err(|error| SpeechError::Capture(format!("resampling flush failed: {error}")))?;
        output.extend_from_slice(&produced[0]);
        iterations += 1;
        if iterations > 1_000_000 {
            return Err(SpeechError::Capture(
                "resampling did not flush in time".to_owned(),
            ));
        }
    }
    Ok(output
        .into_iter()
        .skip(delay)
        .take(target)
        .collect::<Vec<_>>())
}

/// Resamples a stream block by block, keeping the filter state in between.
pub struct StreamResampler {
    inner: Option<FftFixedIn<f32>>,
    pending: Vec<f32>,
}

impl StreamResampler {
    pub fn new(input_rate: u32, output_rate: u32) -> Result<Self, SpeechError> {
        if input_rate == 0 || output_rate == 0 {
            return Err(SpeechError::Capture(
                "resampling requires non-zero sample rates".to_owned(),
            ));
        }
        let inner = if input_rate == output_rate {
            None
        } else {
            // 10 ms blocks: the delay stays far below one speech frame.
            Some(
                FftFixedIn::<f32>::new(
                    input_rate as usize,
                    output_rate as usize,
                    (input_rate as usize / 100).max(1),
                    1,
                    1,
                )
                .map_err(|error| {
                    SpeechError::Capture(format!("could not create the resampler: {error}"))
                })?,
            )
        };
        Ok(Self {
            inner,
            pending: Vec::new(),
        })
    }

    pub fn push(&mut self, samples: &[f32]) -> Result<Vec<f32>, SpeechError> {
        let Some(inner) = self.inner.as_mut() else {
            return Ok(samples
                .iter()
                .map(|sample| if sample.is_finite() { *sample } else { 0.0 })
                .collect());
        };
        // Sound servers do hand out NaN when streams come and go, and one of
        // them would stay in the filter for good.
        self.pending.extend(
            samples
                .iter()
                .map(|sample| if sample.is_finite() { *sample } else { 0.0 }),
        );
        let mut output = Vec::new();
        let mut used = 0;
        loop {
            let needed = inner.input_frames_next();
            if self.pending.len() - used < needed {
                break;
            }
            let produced = inner
                .process(&[&self.pending[used..used + needed]], None)
                .map_err(|error| SpeechError::Capture(format!("resampling failed: {error}")))?;
            output.extend_from_slice(&produced[0]);
            used += needed;
        }
        self.pending.drain(..used);
        Ok(output)
    }
}

/// Decode a PCM16, PCM32 or float WAV reply to mono samples and its rate.
///
/// Speech servers that stream write a placeholder data size, so the size in the
/// header is only an upper bound here.
pub fn decode_wav(bytes: &[u8]) -> Result<(Vec<f32>, u32), SpeechError> {
    let malformed = |message: &str| SpeechError::Malformed(message.to_owned());
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(malformed("the speech reply is not WAV audio"));
    }
    let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let u32_at =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let mut at = 12;
    let mut format = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32_at(at + 4) as usize;
        let body = at + 8;
        let end = body.saturating_add(size).min(bytes.len());
        if id == b"fmt " && end - body >= 16 {
            let mut kind = u16_at(body);
            if kind == 0xFFFE && end - body >= 26 {
                kind = u16_at(body + 24);
            }
            format = Some((kind, u16_at(body + 2), u32_at(body + 4), u16_at(body + 14)));
        } else if id == b"data" {
            let Some((kind, channels, rate, bits)) = format else {
                return Err(malformed("the WAV audio has no format"));
            };
            let data = &bytes[body..end];
            let samples: Vec<f32> = match (kind, bits) {
                (1, 16) => data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|raw| f32::from(i16::from_le_bytes([raw[0], raw[1]])) / 32_768.0)
                    .collect(),
                (1, 32) => data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|raw| {
                        i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as f32
                            / 2_147_483_648.0
                    })
                    .collect(),
                (3, 32) => data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|raw| f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
                    .collect(),
                _ => return Err(malformed("the WAV sample format is not supported")),
            };
            if rate == 0 || channels == 0 {
                return Err(malformed("the WAV format is not valid"));
            }
            let channels = usize::from(channels);
            let mono = if channels == 1 {
                samples
            } else {
                samples
                    .chunks_exact(channels)
                    .map(|frame| frame.iter().sum::<f32>() / channels as f32)
                    .collect()
            };
            return Ok((mono, rate));
        }
        at = body.saturating_add(size).saturating_add(size & 1);
    }
    Err(malformed("the WAV audio has no samples"))
}

pub fn encode_wav_pcm16(samples: &[f32], sample_rate: u32) -> Result<Vec<u8>, SpeechError> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut bytes = Vec::new();
    let writer = Cursor::new(&mut bytes);
    let mut writer = hound::WavWriter::new(writer, spec)
        .map_err(|error| SpeechError::Malformed(format!("could not encode WAV: {error}")))?;
    for sample in samples {
        let sample = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
        writer
            .write_sample(sample)
            .map_err(|error| SpeechError::Malformed(format!("could not write WAV: {error}")))?;
    }
    writer
        .finalize()
        .map_err(|error| SpeechError::Malformed(format!("could not finalize WAV: {error}")))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_is_mono_pcm16_at_the_target_rate() {
        let samples = (0..16_000)
            .map(|index| (index as f32 / 16_000.0 * std::f32::consts::TAU).sin() * 0.5)
            .collect::<Vec<_>>();
        let (wav, duration) = prepare_for_stt(samples, 16_000, 60).unwrap();
        assert_eq!(duration, 1000);
        let reader = hound::WavReader::new(Cursor::new(wav)).unwrap();
        assert_eq!(reader.spec().channels, 1);
        assert_eq!(reader.spec().sample_rate, 16_000);
        assert_eq!(reader.spec().bits_per_sample, 16);
        assert_eq!(reader.len(), 16_000);
    }

    #[test]
    fn leading_and_trailing_silence_is_trimmed_before_stt() {
        let mut samples = vec![0.0_f32; 16_000 * 2];
        for index in 0..16_000 {
            samples[16_000 + index] =
                (index as f32 / 16_000.0 * std::f32::consts::TAU * 220.0).sin() * 0.4;
        }
        samples.extend(std::iter::repeat_n(0.0_f32, 16_000));
        let (wav, duration) = prepare_for_stt(samples, 16_000, 60).unwrap();
        let reader = hound::WavReader::new(Cursor::new(wav)).unwrap();
        let frames = reader.len();
        assert!(frames >= 16_000, "speech is kept: {frames}");
        assert!(frames < 16_000 * 2, "idle stretches are trimmed: {frames}");
        assert!(duration < 1500);
    }

    #[test]
    fn stream_resampling_keeps_length_and_level_across_uneven_blocks() {
        let samples = (0..48_000)
            .map(|index| (index as f32 / 48_000.0 * std::f32::consts::TAU * 200.0).sin() * 0.5)
            .collect::<Vec<_>>();
        let mut resampler = StreamResampler::new(48_000, 16_000).unwrap();
        let mut output = Vec::new();
        for block in samples.chunks(777) {
            output.extend(resampler.push(block).unwrap());
        }
        assert!(
            (15_600..=16_000).contains(&output.len()),
            "{}",
            output.len()
        );
        let peak = output[4_000..12_000]
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        assert!((peak - 0.5).abs() < 0.03, "{peak}");
        let mut same = StreamResampler::new(16_000, 16_000).unwrap();
        assert_eq!(same.push(&[0.1, 0.2]).unwrap(), vec![0.1, 0.2]);
    }

    #[test]
    fn wav_replies_decode_even_with_a_streaming_data_size() {
        let mut wav = encode_wav_pcm16(&[0.5, -0.5, 0.25], 22_050).unwrap();
        let (samples, rate) = decode_wav(&wav).unwrap();
        assert_eq!((samples.len(), rate), (3, 22_050));
        assert!((samples[0] - 0.5).abs() < 0.001);
        wav[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode_wav(&wav).unwrap().0.len(), 3);
        assert!(decode_wav(b"ID3 not wav").is_err());
    }

    #[test]
    fn resampling_preserves_duration_and_rejects_silence() {
        let samples = (0..48_000)
            .map(|index| (index as f32 / 48_000.0 * std::f32::consts::TAU).sin() * 0.5)
            .collect::<Vec<_>>();
        let resampled = resample_mono(&samples, 48_000, 16_000).unwrap();
        assert_eq!(resampled.len(), 16_000);
        assert!(resampled.iter().any(|sample| sample.abs() > 0.1));
        assert!(matches!(
            prepare_for_stt(vec![0.0; 16_000], 16_000, 60),
            Err(SpeechError::RecordingSilent)
        ));
        assert!(matches!(
            prepare_for_stt(vec![0.0; 100], 16_000, 60),
            Err(SpeechError::RecordingTooShort)
        ));
    }

    #[test]
    fn a_recording_a_moment_past_its_limit_is_kept_and_cleaned() {
        let rate = 16_000;
        let mut samples = (0..rate as usize * 60 + 4_000)
            .map(|at| (at as f32 / 8.0).sin() * 0.3)
            .collect::<Vec<_>>();
        samples[100] = f32::NAN;
        samples[200] = f32::INFINITY;
        let (wav, _) = prepare_for_stt(samples, rate, 60).unwrap();
        assert!(wav.len() > 44);
        let long = vec![0.3; rate as usize * 62];
        assert!(prepare_for_stt(long, rate, 60).is_err());
    }
}
