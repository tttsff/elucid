use crate::SpeechError;
use rubato::{FftFixedIn, Resampler};
use std::io::Cursor;

const STT_SAMPLE_RATE: u32 = 16_000;
const MIN_RECORDING_SECONDS: f32 = 0.2;
const SILENCE_PEAK: f32 = 0.0001;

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
    if duration_seconds > max_seconds as f32 + 0.25 {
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
}
