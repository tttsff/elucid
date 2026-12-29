//! Live TinyASR check: downloads the TinyASR runtime files from Hugging Face
//! and transcribes a recorded WAV. Ignored by default because it needs network
//! access and a speech sample.
//!
//! Run with:
//!   TINYASR_LIVE_WAV=/path/to/16k-mono.wav TINYASR_LIVE_LANG=sv \
//!     cargo test -p engine --test tinyasr_live -- --ignored --nocapture

use engine::{Engine, LanguageMode};
use std::path::PathBuf;

#[test]
#[ignore = "downloads TinyASR from Hugging Face and runs real speech recognition"]
fn download_and_transcribe_speech() {
    let data_dir = std::env::var_os("TINYASR_LIVE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("elucid-tinyasr-live"));
    std::fs::create_dir_all(&data_dir).expect("create data dir");
    let wav_path = std::env::var("TINYASR_LIVE_WAV").expect("TINYASR_LIVE_WAV");
    let language = std::env::var("TINYASR_LIVE_LANG").unwrap_or_else(|_| "sv".to_owned());
    let engine = Engine::new(&data_dir).expect("engine");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let status = runtime
        .block_on(engine.prepare_tinyasr_model(None))
        .expect("prepare TinyASR");
    println!("TINYASR STATUS: {status:?}");
    assert_eq!(status.installed_packs.len(), 2);
    let wav = std::fs::read(&wav_path).expect("read wav");
    let started = std::time::Instant::now();
    let (mode, hint) = if std::env::var("TINYASR_LIVE_AUTO").is_ok() {
        (LanguageMode::None, "")
    } else {
        (LanguageMode::Language, language.as_str())
    };
    let transcript = engine
        .tinyasr_transcribe_wav(&wav, mode, hint)
        .expect("transcribe");
    println!(
        "TINYASR TRANSCRIPT ({} ms, {}): {}",
        started.elapsed().as_millis(),
        transcript.language,
        transcript.text
    );
    assert!(
        !transcript.text.trim().is_empty(),
        "TinyASR returned an empty transcript"
    );
}
