//! Takes the reply out of the microphone.
//!
//! The reply is played by this process, so every sample that can come back from
//! the speakers is known. An adaptive filter learns the way from the speakers to
//! the microphone (delay, room, loudness) and subtracts what it predicts; what is
//! left is the person who talks over it.
//!
//! A partitioned frequency-domain NLMS filter in two copies: one is always
//! learning, the other does the work and takes over the learned values only when
//! they are better. That way somebody talking cannot spoil it.

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::sync::Arc;

/// Samples per step at 16 kHz.
pub const ECHO_FRAME: usize = 512;
/// The longest way back that is learned: 12 frames, 384 ms.
const PARTS: usize = 12;
const STEP: f32 = 0.5;
/// Lessons drawn from each frame. A reply is short: what takes many seconds to
/// learn comes too late.
const LESSONS: usize = 4;

type Spectrum = Vec<Complex32>;

pub struct EchoCanceller {
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    played_before: Vec<f32>,
    played: VecDeque<Spectrum>,
    working: Vec<Spectrum>,
    learning: Vec<Spectrum>,
    working_error: f32,
    learning_error: f32,
    heard: f32,
    /// Frames since the last sound was played.
    silent_for: usize,
}

impl Default for EchoCanceller {
    fn default() -> Self {
        let mut planner = RealFftPlanner::new();
        let bins = ECHO_FRAME + 1;
        let empty = || vec![vec![Complex32::default(); bins]; PARTS];
        Self {
            forward: planner.plan_fft_forward(ECHO_FRAME * 2),
            inverse: planner.plan_fft_inverse(ECHO_FRAME * 2),
            played_before: vec![0.0; ECHO_FRAME],
            played: empty().into(),
            working: empty(),
            learning: empty(),
            working_error: 0.0,
            learning_error: 0.0,
            heard: 0.0,
            silent_for: PARTS,
        }
    }
}

fn energy(samples: &[f32]) -> f32 {
    samples.iter().map(|sample| sample * sample).sum()
}

impl EchoCanceller {
    /// `heard` without what `played` left in it. Both are the same stretch of
    /// time, [`ECHO_FRAME`] samples at 16 kHz.
    pub fn clean(&mut self, heard: &[f32], played: &[f32]) -> Vec<f32> {
        debug_assert!(heard.len() == ECHO_FRAME && played.len() == ECHO_FRAME);
        self.silent_for = if energy(played) > 1e-7 {
            0
        } else {
            self.silent_for.saturating_add(1)
        };
        let mut block = std::mem::replace(&mut self.played_before, played.to_vec());
        block.extend_from_slice(played);
        let newest = self.spectrum(block);
        self.played.pop_back();
        self.played.push_front(newest);
        if self.silent_for >= PARTS {
            return heard.to_vec();
        }

        let work = self.error(&self.working, heard);
        let learn = self.error(&self.learning, heard);
        let smooth = |before: f32, now: f32| before * 0.8 + now * 0.2;
        self.working_error = smooth(self.working_error, energy(&work));
        self.learning_error = smooth(self.learning_error, energy(&learn));
        self.heard = smooth(self.heard, energy(heard));
        if self.learning_error < self.working_error * 0.85 && self.learning_error < self.heard * 0.7
        {
            self.working.clone_from(&self.learning);
            self.working_error = self.learning_error;
        } else if self.learning_error > self.working_error * 1.6 {
            self.learning.clone_from(&self.working);
            self.learning_error = self.working_error;
        }
        self.learn(&learn);
        for _ in 1..LESSONS {
            let left = self.error(&self.learning, heard);
            self.learn(&left);
        }
        // A filter that makes it worse is worth less than none.
        if energy(&work) > energy(heard) {
            heard.to_vec()
        } else {
            work
        }
    }

    fn spectrum(&self, mut block: Vec<f32>) -> Spectrum {
        let mut spectrum = self.forward.make_output_vec();
        let _ = self.forward.process(&mut block, &mut spectrum);
        spectrum
    }

    fn error(&self, filter: &[Spectrum], heard: &[f32]) -> Vec<f32> {
        let mut sum = vec![Complex32::default(); ECHO_FRAME + 1];
        for (weights, played) in filter.iter().zip(&self.played) {
            for ((sum, weight), played) in sum.iter_mut().zip(weights).zip(played) {
                *sum += weight * played;
            }
        }
        let echo = self.samples(sum);
        heard
            .iter()
            .zip(&echo[ECHO_FRAME..])
            .map(|(heard, echo)| heard - echo)
            .collect()
    }

    fn samples(&self, mut spectrum: Spectrum) -> Vec<f32> {
        // Rounding must not leave an imaginary part where there can be none.
        spectrum[0].im = 0.0;
        spectrum[ECHO_FRAME].im = 0.0;
        let mut samples = self.inverse.make_output_vec();
        let _ = self.inverse.process(&mut spectrum, &mut samples);
        let scale = 1.0 / (ECHO_FRAME * 2) as f32;
        for sample in &mut samples {
            *sample *= scale;
        }
        samples
    }

    fn learn(&mut self, error: &[f32]) {
        let mut block = vec![0.0; ECHO_FRAME];
        block.extend_from_slice(error);
        let error = self.spectrum(block);
        let mut step = vec![0.0_f32; ECHO_FRAME + 1];
        for played in &self.played {
            for (power, bin) in step.iter_mut().zip(played) {
                *power += bin.norm_sqr();
            }
        }
        for power in &mut step {
            *power = STEP / (*power + 0.05);
        }
        for part in 0..PARTS {
            let change = self.played[part]
                .iter()
                .zip(&error)
                .zip(&step)
                .map(|((played, error), step)| played.conj() * error * *step)
                .collect::<Vec<_>>();
            // Keep each part to its own stretch of time.
            let mut change = self.samples(change);
            change[ECHO_FRAME..].fill(0.0);
            let change = self.spectrum(change);
            for (weight, change) in self.learning[part].iter_mut().zip(change) {
                *weight += change;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise that comes and goes like speech.
    fn speech(seed: u32, length: usize) -> Vec<f32> {
        let mut state = seed;
        let mut low = 0.0_f32;
        (0..length)
            .map(|at| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let noise = state as f32 / u32::MAX as f32 - 0.5;
                low = low * 0.7 + noise * 0.3;
                low * (at as f32 / 3_100.0).sin().abs()
            })
            .collect()
    }

    fn through_the_room(played: &[f32]) -> Vec<f32> {
        (0..played.len())
            .map(|at| {
                [(1_450, 0.6), (1_610, 0.25), (2_300, 0.12), (3_900, 0.05)]
                    .iter()
                    .filter_map(|(late, share)| at.checked_sub(*late).map(|at| played[at] * share))
                    .sum()
            })
            .collect()
    }

    fn run(canceller: &mut EchoCanceller, heard: &[f32], played: &[f32]) -> Vec<f32> {
        heard
            .as_chunks::<ECHO_FRAME>()
            .0
            .iter()
            .zip(played.as_chunks::<ECHO_FRAME>().0)
            .flat_map(|(heard, played)| canceller.clean(heard, played))
            .collect()
    }

    #[test]
    fn the_reply_is_gone_after_a_few_seconds_and_a_person_stays() {
        let length = 16_000 * 6;
        let played = speech(7, length);
        let echo = through_the_room(&played);
        let mut canceller = EchoCanceller::default();
        let left = run(&mut canceller, &echo, &played);
        let tail = 16_000 * 4..left.len();
        let loss = energy(&echo[tail.clone()]) / energy(&left[tail]).max(1e-12);
        assert!(loss > 100.0, "only {loss} times quieter");

        // Now somebody talks over it, as loud as the echo.
        let person = speech(99, 16_000 * 2);
        let played = speech(21, 16_000 * 2);
        let mixed = through_the_room(&played)
            .iter()
            .zip(&person)
            .map(|(echo, person)| echo + person * 0.6)
            .collect::<Vec<_>>();
        let left = run(&mut canceller, &mixed, &played);
        let wrong = left[8_000..]
            .iter()
            .zip(&person[8_000..])
            .map(|(left, person)| left - person * 0.6)
            .collect::<Vec<_>>();
        let voice = energy(&person[8_000..left.len()]) * 0.36;
        assert!(
            energy(&wrong) < voice * 0.3,
            "{} of {voice}",
            energy(&wrong)
        );
    }

    #[test]
    fn silence_from_the_speakers_changes_nothing() {
        let person = speech(3, ECHO_FRAME * 20);
        let quiet = vec![0.0; person.len()];
        assert_eq!(run(&mut EchoCanceller::default(), &person, &quiet), person);
    }
}
