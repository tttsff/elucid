use base64::Engine as _;
use engine::{Engine, VoiceSettings, VoiceSpeakRequest};
use std::sync::{Arc, Mutex};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct SpeechStub {
    base_url: String,
    requests: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for SpeechStub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn speech_stub(audio: Vec<u8>) -> SpeechStub {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&requests);
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = Vec::new();
        let mut chunk = [0_u8; 4096];
        let header_end = loop {
            let read = socket.read(&mut chunk).await.unwrap();
            assert!(read > 0, "client closed before headers completed");
            buffer.extend_from_slice(&chunk[..read]);
            if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                break position + 4;
            }
        };
        let headers = String::from_utf8_lossy(&buffer[..header_end]).to_string();
        let length = headers
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .and_then(|value| value.trim().parse::<usize>().ok())
            })
            .unwrap_or(0);
        while buffer.len() < header_end + length {
            let read = socket.read(&mut chunk).await.unwrap();
            assert!(read > 0, "client closed before the body completed");
            buffer.extend_from_slice(&chunk[..read]);
        }
        let body = String::from_utf8_lossy(&buffer[header_end..header_end + length]).to_string();
        captured.lock().unwrap().push(format!("{headers}\n{body}"));
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: audio/wav\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            audio.len()
        );
        socket.write_all(response.as_bytes()).await.unwrap();
        socket.write_all(&audio).await.unwrap();
    });
    SpeechStub {
        base_url: format!("http://{address}"),
        requests,
        task,
    }
}

fn base_settings() -> VoiceSettings {
    VoiceSettings::default()
}

#[test]
fn voice_settings_are_normalized_validated_and_persisted() {
    let root = tempdir().unwrap();
    let data = root.path().join("data");
    let engine = Engine::new(&data).unwrap();
    let initial = engine.voice_status().unwrap();
    assert!(!initial.stt_configured);
    assert!(!initial.tts_configured);
    assert!(!initial.recording);
    assert!(
        initial
            .input_backends
            .iter()
            .any(|backend| backend.id == "auto")
    );

    let saved = engine
        .set_voice_settings(VoiceSettings {
            stt_base_url: "  http://127.0.0.1:8099/v1  ".to_owned(),
            stt_model: "  qwen3-asr  ".to_owned(),
            tts_base_url: "  https://speech.example.com/v1  ".to_owned(),
            tts_format: "MP3".to_owned(),
            input_device: Some("   ".to_owned()),
            ..base_settings()
        })
        .unwrap();
    assert_eq!(saved.settings.stt_base_url, "http://127.0.0.1:8099/v1");
    assert_eq!(saved.settings.stt_model, "qwen3-asr");
    assert_eq!(saved.settings.tts_base_url, "https://speech.example.com/v1");
    assert_eq!(saved.settings.tts_format, "mp3");
    assert_eq!(saved.settings.input_device, None);
    assert_eq!(saved.settings.input_backend, "auto");
    assert!(saved.stt_configured);
    assert!(saved.stt_local);
    assert!(saved.tts_configured);
    assert!(!saved.tts_local);

    assert!(
        engine
            .set_voice_settings(VoiceSettings {
                stt_base_url: "ftp://speech.example.com".to_owned(),
                ..base_settings()
            })
            .is_err()
    );
    drop(engine);

    let reopened = Engine::new(&data).unwrap();
    assert_eq!(reopened.voice_settings().unwrap().stt_model, "qwen3-asr");
}

#[tokio::test]
async fn remote_dictation_requires_consent_before_capture() {
    let root = tempdir().unwrap();
    let engine = Engine::new(&root.path().join("data")).unwrap();
    engine
        .set_voice_settings(VoiceSettings {
            stt_base_url: "https://speech.example.com/v1".to_owned(),
            ..base_settings()
        })
        .unwrap();
    let error = engine.voice_start_recording(false).await.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("remote speech-to-text requires explicit consent"),
        "{error}"
    );
    assert!(!engine.voice_status().unwrap().recording);
    assert!(engine.voice_stop_recording().await.is_err());
    engine.voice_cancel_recording().await.unwrap();
}

#[tokio::test]
async fn remote_read_aloud_requires_consent() {
    let root = tempdir().unwrap();
    let engine = Engine::new(&root.path().join("data")).unwrap();
    engine
        .set_voice_settings(VoiceSettings {
            tts_base_url: "https://speech.example.com/v1".to_owned(),
            ..base_settings()
        })
        .unwrap();
    let error = engine
        .voice_speak(VoiceSpeakRequest {
            text: "Hello".to_owned(),
            consent_remote: false,
        })
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("remote text-to-speech requires explicit consent"),
        "{error}"
    );
}

#[tokio::test]
async fn local_read_aloud_omits_fenced_code_and_returns_audio() {
    let stub = speech_stub(b"RIFFsynthesized".to_vec()).await;
    let root = tempdir().unwrap();
    let engine = Engine::new(&root.path().join("data")).unwrap();
    engine
        .set_voice_settings(VoiceSettings {
            tts_base_url: format!("{}/v1", stub.base_url),
            tts_model: "tts-model".to_owned(),
            tts_voice: "voice-a".to_owned(),
            tts_format: "wav".to_owned(),
            ..base_settings()
        })
        .unwrap();

    let audio = engine
        .voice_speak(VoiceSpeakRequest {
            text: "Hello\n```rust\nfn secret() {}\n```\nDone.".to_owned(),
            consent_remote: false,
        })
        .await
        .unwrap();
    assert_eq!(audio.mime, "audio/wav");
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(audio.data_base64)
            .unwrap(),
        b"RIFFsynthesized"
    );
    let requests = stub.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert!(
        request.starts_with("POST /v1/audio/speech HTTP/1.1"),
        "{request}"
    );
    assert!(request.contains("Hello"), "{request}");
    assert!(request.contains("Done."), "{request}");
    assert!(!request.contains("secret()"), "{request}");
}
