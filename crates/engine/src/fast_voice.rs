//! A voice that answers at once.
//!
//! On Linux this is Piper (rhasspy/piper, MIT) with one small voice for Swedish
//! and one for English. It is a program of its own that Elucid downloads on
//! request, checks against pinned SHA-256 sums and keeps running with the voice
//! in memory, so that a sentence takes tens of milliseconds on the processor. On
//! macOS the voices of the system do the same without a download.

use crate::engine::Engine;
use crate::error::EngineError;
use engine_speech::decode_wav;
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const VOICES_REVISION: &str = "b35e8d70c72a6e090b48d2886a80bce91d8a9593";
const PIPER_RELEASE: &str = "https://github.com/rhasspy/piper/releases/download/2023.11.14-2";
const PROGRESS_STEP: u64 = 512 * 1024;
/// Longer than any sentence takes, shorter than anybody waits for one.
const SENTENCE_TIMEOUT: Duration = Duration::from_secs(20);

struct Download {
    url: String,
    /// Below the folder of the fast voice.
    target: &'static str,
    bytes: u64,
    sha256: &'static str,
}

struct Voice {
    language: &'static str,
    name: &'static str,
    folder: &'static str,
    model: (u64, &'static str),
    config: (u64, &'static str),
}

const VOICES: &[Voice] = &[
    Voice {
        language: "sv",
        name: "sv_SE-nst-medium",
        folder: "sv/sv_SE/nst/medium",
        model: (
            63_104_526,
            "df011f56825a59dd1efc080c38a65a1ef70407e60f63050e9246f43a3d7e471e",
        ),
        config: (
            4_157,
            "d45dd74cbb4eca58694bf04a97e243044092476f28a55ae26424f0653086980a",
        ),
    },
    Voice {
        language: "en",
        name: "en_US-ljspeech-medium",
        folder: "en/en_US/ljspeech/medium",
        model: (
            63_531_379,
            "6f52a751e2349abe7a76735eb09dc1875298c77ea2342ffd2fef79ff81b87f22",
        ),
        config: (
            4_972,
            "141d612cc0a95ed7efc1ca936b845c2364967f2e9217c5dbfcf69fc4d6c65860",
        ),
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FastVoiceState {
    /// There is no build of it for this computer.
    Unsupported,
    Missing,
    Downloading,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FastVoiceStatus {
    pub state: FastVoiceState,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
    pub name: String,
    pub languages: Vec<String>,
    pub license: String,
    pub page_url: String,
    /// The voices come with the system: nothing to download.
    pub built_in: bool,
    pub active: bool,
}

struct Progress {
    state: FastVoiceState,
    bytes: u64,
    error: Option<String>,
}

struct Piper {
    child: Child,
    input: ChildStdin,
    finished: Receiver<String>,
}

impl Drop for Piper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct FastVoice {
    folder: PathBuf,
    progress: Mutex<Progress>,
    operation: Mutex<()>,
    running: Mutex<HashMap<&'static str, Piper>>,
    serial: AtomicU64,
}

fn failure(message: impl Into<String>) -> EngineError {
    EngineError::Voice(message.into())
}

fn piper_archive() -> Option<Download> {
    let (name, bytes, sha256) = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        (
            "piper_linux_x86_64.tar.gz",
            26_460_462,
            "a50cb45f355b7af1f6d758c1b360717877ba0a398cc8cbe6d2a7a3a26e225992",
        )
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        (
            "piper_linux_aarch64.tar.gz",
            26_004_717,
            "fea0fd2d87c54dbc7078d0f878289f404bd4d6eea6e7444a77835d1537ab88eb",
        )
    } else {
        return None;
    };
    Some(Download {
        url: format!("{PIPER_RELEASE}/{name}"),
        target: "piper.tar.gz",
        bytes,
        sha256,
    })
}

fn voice_downloads() -> Vec<Download> {
    VOICES
        .iter()
        .flat_map(|voice| {
            let file = |ending: &str, target, (bytes, sha256): (u64, &'static str)| Download {
                url: format!(
                    "https://huggingface.co/rhasspy/piper-voices/resolve/{VOICES_REVISION}/{}/{}{ending}",
                    voice.folder, voice.name
                ),
                target,
                bytes,
                sha256,
            };
            let (model, config) = match voice.language {
                "sv" => ("sv.onnx", "sv.onnx.json"),
                _ => ("en.onnx", "en.onnx.json"),
            };
            [
                file(".onnx", model, voice.model),
                file(".onnx.json", config, voice.config),
            ]
        })
        .collect()
}

fn total_bytes() -> u64 {
    piper_archive()
        .into_iter()
        .chain(voice_downloads())
        .map(|file| file.bytes)
        .sum()
}

/// The voice for a language: its own, a neighbour that reads it well enough, or
/// the English one.
fn voice_language(language: &str) -> &'static str {
    match language.split(['-', '_']).next().unwrap_or_default() {
        "sv" | "no" | "nb" | "nn" | "da" => "sv",
        _ => "en",
    }
}

impl FastVoice {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            folder: data_dir.join("models").join("fast-voice"),
            progress: Mutex::new(Progress {
                state: FastVoiceState::Missing,
                bytes: 0,
                error: None,
            }),
            operation: Mutex::new(()),
            running: Mutex::new(HashMap::new()),
            serial: AtomicU64::new(0),
        }
    }

    fn progress(&self) -> std::sync::MutexGuard<'_, Progress> {
        self.progress
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn binary(&self) -> PathBuf {
        self.folder.join("piper").join("piper")
    }

    pub fn is_ready(&self) -> bool {
        if cfg!(any(target_os = "macos", target_os = "windows")) {
            return true;
        }
        piper_archive().is_some()
            && self.binary().is_file()
            && voice_downloads()
                .iter()
                .all(|file| self.folder.join(file.target).is_file())
    }

    pub fn status(&self) -> FastVoiceStatus {
        let built_in = cfg!(any(target_os = "macos", target_os = "windows"));
        let total = if built_in { 0 } else { total_bytes() };
        let progress = self.progress();
        let (state, bytes) = if self.is_ready() {
            (FastVoiceState::Ready, total)
        } else if piper_archive().is_none() {
            (FastVoiceState::Unsupported, 0)
        } else {
            (progress.state, progress.bytes)
        };
        FastVoiceStatus {
            state,
            bytes_downloaded: bytes,
            total_bytes: total,
            error: progress.error.clone(),
            name: if built_in { "macOS voices" } else { "Piper" }.to_owned(),
            languages: vec!["sv".to_owned(), "en".to_owned()],
            license: "MIT · voices CC0 and public domain · eSpeak NG GPL-3.0".to_owned(),
            page_url: "https://github.com/rhasspy/piper".to_owned(),
            built_in,
            active: false,
        }
    }

    /// Download what is missing, check it and unpack it.
    pub fn prepare(&self) -> Result<(), EngineError> {
        let _operation = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self.is_ready() {
            return Ok(());
        }
        let result = self.download_all();
        let mut progress = self.progress();
        match &result {
            Ok(()) => {
                progress.state = FastVoiceState::Ready;
                progress.error = None;
            }
            Err(error) => {
                progress.state = FastVoiceState::Failed;
                progress.error = Some(error.to_string());
            }
        }
        result
    }

    fn download_all(&self) -> Result<(), EngineError> {
        let archive = piper_archive()
            .ok_or_else(|| failure("the fast voice is not available for this computer"))?;
        fs::create_dir_all(&self.folder)?;
        {
            let mut progress = self.progress();
            progress.state = FastVoiceState::Downloading;
            progress.bytes = 0;
            progress.error = None;
        }
        let mut done = 0;
        for file in voice_downloads() {
            let target = self.folder.join(file.target);
            if !target.is_file() {
                self.fetch(&file, &target, done)?;
            }
            done += file.bytes;
            self.progress().bytes = done;
        }
        if !self.binary().is_file() {
            let packed = self.folder.join(archive.target);
            self.fetch(&archive, &packed, done)?;
            let unpacked = self.folder.join("unpacking");
            let _ = fs::remove_dir_all(&unpacked);
            fs::create_dir_all(&unpacked)?;
            let status = engine_env::command("tar")
                .arg("-xzf")
                .arg(&packed)
                .arg("-C")
                .arg(&unpacked)
                .stdin(Stdio::null())
                .status()?;
            if !status.success() {
                return Err(failure("the fast voice could not be unpacked"));
            }
            let _ = fs::remove_dir_all(self.folder.join("piper"));
            fs::rename(unpacked.join("piper"), self.folder.join("piper"))?;
            let _ = fs::remove_dir_all(&unpacked);
            let _ = fs::remove_file(&packed);
        }
        Ok(())
    }

    fn fetch(&self, file: &Download, target: &Path, before: u64) -> Result<(), EngineError> {
        let client = Client::builder()
            .redirect(Policy::limited(8))
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(900))
            .build()
            .map_err(|error| failure(format!("http client: {error}")))?;
        let mut response = client
            .get(&file.url)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|error| failure(format!("could not download {}: {error}", file.target)))?;
        let part = target.with_extension("part");
        let mut out = File::create(&part)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; 256 * 1024];
        let (mut written, mut reported) = (0_u64, 0_u64);
        loop {
            let read = response.read(&mut buffer).map_err(|error| {
                failure(format!(
                    "the download of {} broke off: {error}",
                    file.target
                ))
            })?;
            if read == 0 {
                break;
            }
            out.write_all(&buffer[..read])?;
            hasher.update(&buffer[..read]);
            written += read as u64;
            if written > file.bytes {
                break;
            }
            if written - reported >= PROGRESS_STEP {
                reported = written;
                self.progress().bytes = before + written;
            }
        }
        out.sync_all()?;
        drop(out);
        let sum = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        if written != file.bytes || sum != file.sha256 {
            let _ = fs::remove_file(&part);
            return Err(failure(format!(
                "{} is not the file that was expected; nothing was installed",
                file.target
            )));
        }
        fs::rename(&part, target)?;
        Ok(())
    }

    /// Load the voices for these languages, so that the first sentence is as
    /// fast as the others.
    pub fn warm(&self, languages: &[String]) {
        for language in languages {
            let _ = self.speak("Ok.", language);
        }
    }

    /// Stop the programs and give their memory back.
    pub fn release(&self) {
        self.running
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }

    /// Mono samples and their rate. A long text is read sentence by sentence,
    /// so that no sentence takes longer than the voice is given.
    pub fn speak(&self, text: &str, language: &str) -> Result<(Vec<f32>, u32), EngineError> {
        let mut sound: Vec<f32> = Vec::new();
        let mut rate = 22_050;
        for piece in pieces(text) {
            let (samples, piece_rate) = self.speak_one(&piece, language)?;
            if !sound.is_empty() && piece_rate != rate {
                sound = engine_speech::resample_mono(&sound, rate, piece_rate)?;
            }
            rate = piece_rate;
            sound.extend(samples);
        }
        Ok((sound, rate))
    }

    fn speak_one(&self, text: &str, language: &str) -> Result<(Vec<f32>, u32), EngineError> {
        let path = sound_folder().join(format!(
            "elucid-voice-{}-{}.wav",
            std::process::id(),
            self.serial.fetch_add(1, Ordering::Relaxed)
        ));
        let spoken = if cfg!(target_os = "windows") {
            say_windows(text, voice_language(language), &path)
        } else if cfg!(target_os = "macos") {
            say(text, voice_language(language), &path)
        } else {
            self.piper(text, voice_language(language), &path)
        };
        let sound = spoken.and_then(|()| Ok(fs::read(&path)?));
        let _ = fs::remove_file(&path);
        Ok(decode_wav(&sound?)?)
    }

    fn piper(&self, text: &str, language: &'static str, path: &Path) -> Result<(), EngineError> {
        if !self.is_ready() {
            return Err(failure("download the fast voice first"));
        }
        let mut running = self
            .running
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let line = serde_json::json!({ "text": text, "output_file": path }).to_string();
        // A program that has died meanwhile is started again, once.
        for attempt in 0..2 {
            if !running.contains_key(language) {
                running.insert(language, self.start(language)?);
            }
            let Some(piper) = running.get_mut(language) else {
                break;
            };
            let written = writeln!(piper.input, "{line}").and_then(|()| piper.input.flush());
            if written.is_ok() && piper.finished.recv_timeout(SENTENCE_TIMEOUT).is_ok() {
                return Ok(());
            }
            running.remove(language);
            if attempt == 1 {
                break;
            }
        }
        Err(failure("the fast voice stopped working"))
    }

    fn start(&self, language: &str) -> Result<Piper, EngineError> {
        let mut child = engine_env::command(self.binary())
            .arg("--model")
            .arg(self.folder.join(format!("{language}.onnx")))
            .args(["--json-input", "--quiet", "--sentence_silence", "0.12"])
            .current_dir(&self.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| failure(format!("the fast voice could not start: {error}")))?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(failure("the fast voice could not start"));
        };
        let (sender, finished) = channel();
        // Piper names each file once it is written.
        std::thread::Builder::new()
            .name("elucid-fast-voice".to_owned())
            .spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    if sender.send(line).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Piper {
            child,
            input,
            finished,
        })
    }
}

/// Longest piece read at once: well within what the voice reads in its time.
const PIECE_CHARS: usize = 300;

/// A text cut into sentences, and a sentence that is too long at its commas
/// or spaces. One piece is one line for Piper.
fn pieces(text: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut piece = String::new();
    let flush = |piece: &mut String, pieces: &mut Vec<String>| {
        let clean = piece.split_whitespace().collect::<Vec<_>>().join(" ");
        if clean.chars().any(char::is_alphanumeric) {
            pieces.push(clean);
        }
        piece.clear();
    };
    let chars = text.chars().collect::<Vec<_>>();
    for (at, c) in chars.iter().enumerate() {
        piece.push(*c);
        let ends = matches!(c, '.' | '!' | '?' | '…' | '\n')
            && chars.get(at + 1).is_none_or(|next| next.is_whitespace());
        if ends {
            flush(&mut piece, &mut pieces);
        }
    }
    flush(&mut piece, &mut pieces);
    let mut out = Vec::new();
    for piece in pieces {
        let mut rest = piece.as_str();
        while rest.chars().count() > PIECE_CHARS {
            let head = rest
                .char_indices()
                .nth(PIECE_CHARS)
                .map_or(rest.len(), |(at, _)| at);
            let cut = rest[..head]
                .rfind([',', ';', ':'])
                .map(|at| at + 1)
                .or_else(|| rest[..head].rfind(' '))
                .unwrap_or(head);
            out.push(rest[..cut].trim().to_owned());
            rest = rest[cut..].trim_start();
        }
        if !rest.is_empty() {
            out.push(rest.to_owned());
        }
    }
    out
}

/// In memory where there is such a place: a reply never touches the disk.
fn sound_folder() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|folder| folder.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

/// The text and the file go in the environment: PowerShell takes ‘ ’ ‚ ‛ as
/// quotes as well as ', so text written into the script could end its string
/// and run as code, and an ordinary apostrophe could break the sentence.
const WINDOWS_SPEAK: &str = "Add-Type -AssemblyName System.Speech; \
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
try { $s.SelectVoiceByHints('NotSet', 'NotSet', 0, [Globalization.CultureInfo]::new($env:ELUCID_SPEAK_LANGUAGE)) } catch {}; \
$s.SetOutputToWaveFile($env:ELUCID_SPEAK_FILE); \
$s.Speak($env:ELUCID_SPEAK_TEXT); \
$s.Dispose()";

fn say_windows(text: &str, language: &str, out: &Path) -> Result<(), EngineError> {
    let mut command = engine_env::command("powershell.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashes up for each sentence.
        command.creation_flags(0x0800_0000);
    }
    let status = command
        .args(["-NoProfile", "-NonInteractive", "-Command", WINDOWS_SPEAK])
        .env("ELUCID_SPEAK_TEXT", text)
        .env(
            "ELUCID_SPEAK_LANGUAGE",
            if language == "sv" { "sv-SE" } else { "en-US" },
        )
        .env("ELUCID_SPEAK_FILE", out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| EngineError::Voice(format!("Windows speech failed: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(EngineError::Voice(
            "Windows SpeechSynthesizer failed.".to_owned(),
        ))
    }
}

fn say(text: &str, language: &str, path: &Path) -> Result<(), EngineError> {
    let speak = |voice: Option<&str>| {
        let mut command = engine_env::command("say");
        if let Some(voice) = voice {
            command.args(["-v", voice]);
        }
        command
            .arg("-o")
            .arg(path)
            .args(["--file-format=WAVE", "--data-format=LEI16@22050", "--"])
            .arg(text)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    };
    let voice = (language == "sv").then_some("Alva");
    if speak(voice) || (voice.is_some() && speak(None)) {
        return Ok(());
    }
    Err(failure("the system voice did not answer"))
}

impl Engine {
    pub(crate) fn fast_voice(&self) -> Arc<FastVoice> {
        Arc::clone(&self.inner.fast_voice)
    }

    pub fn fast_voice_status(&self) -> FastVoiceStatus {
        let mut status = self.fast_voice().status();
        status.active = self
            .voice_settings()
            .is_ok_and(|settings| settings.tts_engine == "fast");
        status
    }

    pub async fn prepare_fast_voice(&self) -> Result<FastVoiceStatus, EngineError> {
        let voice = self.fast_voice();
        tokio::task::spawn_blocking(move || voice.prepare()).await??;
        Ok(self.fast_voice_status())
    }

    /// Read replies aloud with the fast voice, or with the endpoint again.
    pub fn use_fast_voice(&self, on: bool) -> Result<crate::voice::VoiceStatus, EngineError> {
        if on && !self.fast_voice().is_ready() {
            return Err(failure("download the fast voice first"));
        }
        let mut settings = self.voice_settings()?;
        settings.tts_engine = if on { "fast" } else { "endpoint" }.to_owned();
        self.set_voice_settings(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_voice_has_its_two_files_and_neighbours_share_a_voice() {
        let files = voice_downloads();
        assert_eq!(files.len(), VOICES.len() * 2);
        assert!(
            files
                .iter()
                .all(|file| file.sha256.len() == 64 && file.bytes > 0)
        );
        assert_eq!(voice_language("sv-SE"), "sv");
        assert_eq!(voice_language("no"), "sv");
        assert_eq!(voice_language("fr"), "en");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_voice_that_is_not_there_is_an_error_and_no_download() {
        let folder = tempfile::tempdir().unwrap();
        let voice = FastVoice::new(folder.path());
        assert_eq!(voice.status().state, FastVoiceState::Missing);
        assert!(voice.speak("Hej", "sv").is_err());
        assert!(!folder.path().join("models").exists());
    }

    #[test]
    fn a_long_reply_is_read_sentence_by_sentence() {
        assert_eq!(
            pieces("Stockholm is the capital.\nIt has many islands! Right?"),
            [
                "Stockholm is the capital.",
                "It has many islands!",
                "Right?"
            ]
        );
        assert_eq!(pieces("  "), Vec::<String>::new());
        assert_eq!(
            pieces("3.5 is not a sentence end"),
            ["3.5 is not a sentence end"]
        );
        let long = format!("{} and {}", "word ".repeat(80), "more ".repeat(80));
        let cut = pieces(&long);
        assert!(cut.len() > 1);
        assert!(cut.iter().all(|piece| piece.chars().count() <= PIECE_CHARS));
        assert_eq!(
            cut.join(" "),
            long.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        let commas = format!("{}, {}", "åäö ".repeat(70).trim(), "slut");
        let cut = pieces(&commas);
        assert!(cut.iter().all(|piece| piece.chars().count() <= PIECE_CHARS));
    }

    #[test]
    fn the_windows_voice_never_sees_the_reply_as_code() {
        // Only the fixed script is code; the reply is read from the environment.
        assert!(WINDOWS_SPEAK.contains("$s.Speak($env:ELUCID_SPEAK_TEXT)"));
        assert!(WINDOWS_SPEAK.contains("$s.SetOutputToWaveFile($env:ELUCID_SPEAK_FILE)"));
        assert!(!WINDOWS_SPEAK.contains("Speak('"));
    }

    /// Needs the real files: `ELUCID_TEST_DATA_DIR=~/.local/share/dev.engine.desktop`.
    #[test]
    fn the_installed_voice_speaks_both_languages_fast() {
        let Some(data) = std::env::var_os("ELUCID_TEST_DATA_DIR") else {
            return;
        };
        let voice = FastVoice::new(Path::new(&data));
        if !voice.is_ready() {
            return;
        }
        voice.warm(&["sv".to_owned(), "en".to_owned()]);
        for (text, language) in [
            ("Jag öppnar kalendern åt dig.", "sv"),
            ("Opening the calendar.", "en"),
        ] {
            let started = std::time::Instant::now();
            let (samples, rate) = voice.speak(text, language).unwrap();
            let took = started.elapsed();
            eprintln!(
                "{language}: {took:?} for {:.2} s",
                samples.len() as f32 / rate as f32
            );
            assert!(samples.len() as u32 > rate);
        }
    }
}
