//! Local omni voice model (MiniCPM-o 5.5) provisioning and runtime.
//!
//! The model is a pinned GGUF build (LLM + vision + audio + TTS + Token2Wav)
//! downloaded from Hugging Face into the app data directory, verified against
//! sha256, and served locally through `llama-omni-server` behind the bundled
//! OpenAI-compatible bridge (`bridge/omni_bridge.py`). The app only talks to
//! the bridge at a loopback URL.

use crate::ai::AiProviderInput;
use crate::engine::Engine;
use crate::error::EngineError;
use crate::voice::{VoiceSettings, VoiceStatus};
use engine_ai::ProviderKind;
use engine_speech::LanguageMode;
use engine_store::Store;
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{Disks, System};

pub const OMNI_MODEL_REPOSITORY: &str = "AtomicChat/MiniCPM-o-5_5-Uncensored-GGUF";
pub const OMNI_MODEL_REVISION: &str = "fc09d3d98a786a359c1198fa726736a7c0adfd9d";
pub const OMNI_MODEL_ID: &str = "minicpm-o-5.5";
pub const OMNI_PROVIDER_NAME: &str = "Local MiniCPM-o 5.5";
pub const OMNI_MODEL_NAME: &str = "MiniCPM-o 5.5 Uncensored";
pub const OMNI_MODEL_LICENSE: &str = "Apache-2.0";
pub const OMNI_MODEL_SOURCE: &str =
    "AtomicChat/MiniCPM-o-5_5-Uncensored-GGUF · uncensored · voice, vision and TTS";
const OMNI_RUNTIME_SETTINGS_KEY: &str = "voice.omni.runtime.v1";
const OMNI_MODEL_DIRECTORY_SETTING: &str = "voice.omni.model_directory.v1";
const OMNI_QUANT_SETTING_KEY: &str = "voice.omni.quant.v1";
const BRIDGE_SCRIPT: &str = include_str!("../bridge/omni_bridge.py");
const DEFAULT_BRIDGE_PORT: u16 = 8088;
const DEFAULT_OMNI_PORT: u16 = 19095;
const DOWNLOAD_PROGRESS_STEP: u64 = 512 * 1024;
pub const DEFAULT_OMNI_QUANT: &str = "q4-k-m";
/// Room left for the KV cache, compute buffers and speech modules.
const OMNI_MEMORY_HEADROOM: u64 = 2 * 1024 * 1024 * 1024;
/// Room left for temporary download files on the model disk.
const OMNI_DISK_HEADROOM: u64 = 2 * 1024 * 1024 * 1024;
const GIB: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OmniModelFile {
    pub path: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// Shared MiniCPM-o 5.5 files used by every language-model quant: the vision
/// encoder, audio encoder, TTS model and Token2Wav vocoder.
pub const OMNI_SHARED_FILES: &[OmniModelFile] = &[
    OmniModelFile {
        path: "audio/MiniCPM-o-5_5-audio-F16.gguf",
        bytes: 630_791_392,
        sha256: "b7e0f0c105a0acfd4da33c858c50e69a2bb57f68f81d8fdf89f26cd386f45cef",
    },
    OmniModelFile {
        path: "vision/MiniCPM-o-5_5-vision-F16.gguf",
        bytes: 1_106_898_496,
        sha256: "f7db92342114362372ad502159ff1ed2f457c04d2de0145a48ad57bfed8c7d6b",
    },
    OmniModelFile {
        path: "tts/MiniCPM-o-5_5-tts-F16.gguf",
        bytes: 837_197_888,
        sha256: "124ecc2d496e5cd44a694bb47db9fbc2247d73be987e77ce979591f9be03f521",
    },
    OmniModelFile {
        path: "tts/MiniCPM-o-5_5-projector-F16.gguf",
        bytes: 4_331_808,
        sha256: "3e60e7ecb957016c24c502f23358af95127116e6010445439ef063176f7353fd",
    },
    OmniModelFile {
        path: "token2wav-gguf/encoder.gguf",
        bytes: 151_338_848,
        sha256: "b8184d7a78d5bc40ae88aee946fdec898f4dd07f10fc966258dc951dc5db93b8",
    },
    OmniModelFile {
        path: "token2wav-gguf/flow_matching.gguf",
        bytes: 458_250_144,
        sha256: "f8d710a1bd986f2a4e8e826df42580f10b7f700150a653c4f6534d0bb8b00ad7",
    },
    OmniModelFile {
        path: "token2wav-gguf/flow_extra.gguf",
        bytes: 13_663_232,
        sha256: "df73ff4e43f7b1f96b8ffcf546c5d0fc49fa177c3d9f6d5c4b9acfe9e61c4905",
    },
    OmniModelFile {
        path: "token2wav-gguf/causal_hift.gguf",
        bytes: 83_079_104,
        sha256: "9bbba4ea8d102c6c31d20d889c054c3845eb99c5180959acd8b5f234a8415a73",
    },
    OmniModelFile {
        path: "token2wav-gguf/prompt_cache.gguf",
        bytes: 211_612_928,
        sha256: "419aeed1da6d65e37453b93e3f71637176ac3fc04900f59151b8dd0aa6ed3486",
    },
];

/// One selectable uncensored language-model quant from AtomicChat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OmniQuant {
    pub id: &'static str,
    pub label: &'static str,
    pub file: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    pub note: &'static str,
}

/// Standard (non-LCO) quants, best quality first. The smallest ones are the
/// fallbacks for computers with less memory.
pub const OMNI_QUANTS: &[OmniQuant] = &[
    OmniQuant {
        id: "ad-q5-k-m",
        label: "AD Q5_K_M",
        file: "MiniCPM-o-5_5-Uncensored-AD-Q5_K_M.gguf",
        bytes: 26_248_954_816,
        sha256: "af548fd9b4dc7ad9d578ffc4c2e8782355f84bc201469004f2886c306217de00",
        note: "Closest to the original model; needs the most memory.",
    },
    OmniQuant {
        id: "q4-k-m",
        label: "Q4_K_M",
        file: "MiniCPM-o-5_5-Uncensored-Q4_K_M.gguf",
        bytes: 22_138_536_896,
        sha256: "9d3f1e2247cd8ab02600ecb09c3d9aadfa26f4f7bbb973a4a0e81133d4e9943d",
        note: "Recommended default for voice and video.",
    },
    OmniQuant {
        id: "ad-iq3-s",
        label: "AD IQ3_S",
        file: "MiniCPM-o-5_5-Uncensored-AD-IQ3_S.gguf",
        bytes: 17_608_688_576,
        sha256: "d42ce8702bf1859d6fe89ca45ad0ee30040a31cd4e2b6d4dc78c0ca9291815a3",
        note: "Saves about 4.5 GB over Q4_K_M with close quality.",
    },
    OmniQuant {
        id: "gsq-rco-iq3-s",
        label: "GSQ-RCO IQ3_S",
        file: "MiniCPM-o-5_5-Uncensored-GSQ-RCO-IQ3_S.gguf",
        bytes: 17_418_095_552,
        sha256: "5edf4f2bbe9d81d7e00233f3583eb26811448b63bc430c1ff6b26f79ba4bef57",
        note: "Smaller IQ3 alternative; slightly lower fidelity than AD.",
    },
    OmniQuant {
        id: "ad-iq2-m",
        label: "AD IQ2_M",
        file: "MiniCPM-o-5_5-Uncensored-AD-IQ2_M.gguf",
        bytes: 13_666_042_816,
        sha256: "a8462da475f56646f0f41429092266ce2c348e78138170cf14f7714251869c3a",
        note: "Smallest standard file that still handles voice well.",
    },
    OmniQuant {
        id: "gsq-rco-iq2-m",
        label: "GSQ-RCO IQ2_M",
        file: "MiniCPM-o-5_5-Uncensored-GSQ-RCO-IQ2_M.gguf",
        bytes: 13_475_449_792,
        sha256: "87bf8d828f27d15523290ac5dd394ad76cf487c57d9febd6acee4d67dc13c1dc",
        note: "Smallest standard file; best for text, less steady in voice.",
    },
];

pub fn omni_quant(id: &str) -> &'static OmniQuant {
    OMNI_QUANTS
        .iter()
        .find(|quant| quant.id == id)
        .or_else(|| {
            OMNI_QUANTS
                .iter()
                .find(|quant| quant.id == DEFAULT_OMNI_QUANT)
        })
        .expect("the default quant is in the manifest")
}

pub fn omni_shared_bytes() -> u64 {
    OMNI_SHARED_FILES.iter().map(|file| file.bytes).sum()
}

pub fn omni_quant_total_bytes(quant: &OmniQuant) -> u64 {
    omni_shared_bytes().saturating_add(quant.bytes)
}

fn omni_manifest(quant: &OmniQuant) -> Vec<OmniModelFile> {
    let mut files = OMNI_SHARED_FILES.to_vec();
    files.push(OmniModelFile {
        path: quant.file,
        bytes: quant.bytes,
        sha256: quant.sha256,
    });
    files
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OmniModelState {
    Missing,
    Downloading,
    Verifying,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OmniModelStatus {
    pub state: OmniModelState,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
    pub directory: Option<String>,
    pub model_id: String,
    pub name: String,
    pub license: String,
    pub source: String,
    pub version: String,
    pub quant: String,
    pub shared_bytes: u64,
    pub quants: Vec<OmniQuantView>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OmniQuantView {
    pub id: String,
    pub label: String,
    pub file: String,
    pub bytes: u64,
    pub total_bytes: u64,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareInfo {
    pub cpu: String,
    pub cores: u32,
    pub memory_bytes: u64,
    /// Dedicated VRAM or unified GPU memory, when it can be read.
    pub gpu: Option<String>,
    pub gpu_memory_bytes: u64,
    pub unified: bool,
    /// Memory the recommendation was based on (VRAM, unified memory or RAM).
    pub usable_memory_bytes: u64,
    pub disk_free_bytes: u64,
    pub recommended_quant: String,
    pub recommendation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct OmniRuntimeSettings {
    pub binary_path: String,
    pub bridge_port: u16,
    pub omni_port: u16,
    pub threads: u32,
    pub context_size: u32,
    pub gpu_layers: i32,
}

impl Default for OmniRuntimeSettings {
    fn default() -> Self {
        Self {
            binary_path: String::new(),
            bridge_port: DEFAULT_BRIDGE_PORT,
            omni_port: DEFAULT_OMNI_PORT,
            threads: 8,
            context_size: 65536,
            gpu_layers: 99,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OmniRuntimeStatus {
    /// "stopped" | "starting" | "ready" | "failed"
    pub state: String,
    pub ready: bool,
    pub endpoint: String,
    pub error: Option<String>,
    pub binary_path: String,
    pub bridge_port: u16,
    pub omni_port: u16,
    pub model: OmniModelStatus,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenCapture {
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    pub source: String,
}

struct ModelSlot {
    state: OmniModelState,
    bytes: u64,
    error: Option<String>,
    directory: Option<PathBuf>,
}

struct RuntimeSlot {
    child: Option<Child>,
    error: Option<String>,
    state: String,
}

pub struct OmniRuntime {
    data_dir: PathBuf,
    store: Arc<Store>,
    cache_dir: PathBuf,
    quant: Mutex<String>,
    model: Mutex<ModelSlot>,
    model_op: Mutex<()>,
    runtime: Mutex<RuntimeSlot>,
}

impl Drop for OmniRuntime {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.runtime.lock()
            && let Some(mut child) = slot.child.take()
        {
            terminate_child(&mut child);
        }
    }
}

fn terminate_child(child: &mut Child) {
    if child.try_wait().ok().flatten().is_some() {
        return;
    }
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;
        let _ = killpg(Pid::from_raw(child.id() as i32), Signal::SIGTERM);
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
    }
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn sha256_file(path: &Path) -> Result<String, EngineError> {
    let mut handle = File::open(path).map_err(|error| {
        EngineError::Omni(format!("could not open {}: {error}", path.display()))
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        let read = handle.read(&mut buffer).map_err(|error| {
            EngineError::Omni(format!("could not read {}: {error}", path.display()))
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn verify_omni_file(path: &Path, file: &OmniModelFile) -> Result<(), EngineError> {
    let metadata = fs::metadata(path).map_err(|error| {
        EngineError::Omni(format!(
            "model file {} is missing or unreadable: {error}",
            file.path
        ))
    })?;
    if !metadata.is_file() {
        return Err(EngineError::Omni(format!(
            "model path {} is not a regular file",
            file.path
        )));
    }
    if metadata.len() != file.bytes {
        return Err(EngineError::Omni(format!(
            "model file {} has the wrong size: expected {}, found {}",
            file.path,
            file.bytes,
            metadata.len()
        )));
    }
    let actual = sha256_file(path)?;
    if actual != file.sha256 {
        return Err(EngineError::Omni(format!(
            "model file {} failed the sha256 check: expected {}, found {actual}",
            file.path, file.sha256
        )));
    }
    Ok(())
}

pub fn verify_omni_model_directory(directory: &Path, quant_id: &str) -> Result<(), EngineError> {
    for file in omni_manifest(omni_quant(quant_id)) {
        verify_omni_file(&directory.join(file.path), &file)?;
    }
    Ok(())
}

/// Fast startup check: every manifest file exists with the expected length. Full
/// sha256 verification runs on downloads and on an explicit directory choice.
fn check_omni_model_layout(directory: &Path, quant: &OmniQuant) -> Result<(), EngineError> {
    for file in omni_manifest(quant) {
        let path = directory.join(file.path);
        let metadata = fs::metadata(&path).map_err(|error| {
            EngineError::Omni(format!(
                "model file {} is missing or unreadable: {error}",
                file.path
            ))
        })?;
        if !metadata.is_file() || metadata.len() != file.bytes {
            return Err(EngineError::Omni(format!(
                "model file {} has the wrong size: expected {}, found {}",
                file.path,
                file.bytes,
                metadata.len()
            )));
        }
    }
    Ok(())
}

fn detect_engine_binary() -> String {
    if let Ok(value) = std::env::var("ELUCID_OMNI_SERVER")
        && Path::new(value.trim()).is_file()
    {
        return value.trim().to_owned();
    }
    if let Ok(value) = std::env::var("LLAMA_OMNI_SERVER")
        && Path::new(value.trim()).is_file()
    {
        return value.trim().to_owned();
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        for relative in [
            "Developer/llama.cpp-omni/build-vk/bin/llama-omni-server",
            "Developer/llama.cpp-omni/build/bin/llama-omni-server",
            "llama.cpp-omni/build-vk/bin/llama-omni-server",
            "llama.cpp-omni/build/bin/llama-omni-server",
        ] {
            candidates.push(home.join(relative));
        }
    }
    // GUI apps on macOS start with a minimal PATH, so check the Homebrew and
    // manual install prefixes explicitly.
    for prefix in ["/opt/homebrew/bin", "/usr/local/bin"] {
        candidates.push(PathBuf::from(prefix).join("llama-omni-server"));
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            candidates.push(dir.join("llama-omni-server"));
        }
    }
    candidates
        .into_iter()
        .find(|candidate| candidate.is_file())
        .map(|candidate| candidate.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn python_bridge_command() -> Command {
    let mut command = engine_env::command(python_executable());
    // AppImage runtimes export PYTHONHOME/PYTHONPATH pointing at the mount,
    // which has no Python standard library; the bridge is stdlib-only so the
    // system interpreter must start with its own defaults.
    command.env_remove("PYTHONHOME").env_remove("PYTHONPATH");
    command
}

fn python_executable() -> String {
    std::env::var("ELUCID_PYTHON")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "python3".to_owned())
}

fn bridge_health(port: u16) -> Result<bool, String> {
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(1500))
        .connect_timeout(Duration::from_millis(800))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get(format!("http://127.0.0.1:{port}/health"))
        .send()
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Ok(false);
    }
    let body = response.text().map_err(|error| error.to_string())?;
    let value: serde_json::Value =
        serde_json::from_str(&body).map_err(|error| error.to_string())?;
    Ok(value.get("status").and_then(|value| value.as_str()) == Some("ok"))
}

fn endpoint_for(bridge_port: u16) -> String {
    format!("http://127.0.0.1:{bridge_port}/v1")
}

fn format_gib(bytes: u64) -> String {
    if bytes == 0 {
        return "0 GB".to_owned();
    }
    let gib = bytes as f64 / GIB as f64;
    if gib >= 10.0 {
        format!("{gib:.0} GB")
    } else {
        format!("{gib:.1} GB")
    }
}

fn nvidia_smi_gpu() -> Option<(String, u64)> {
    let output = engine_env::command("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let mut parts = line.splitn(2, ',');
        let name = parts.next()?.trim().to_owned();
        let mib = parts.next()?.trim().parse::<u64>().ok()?;
        if mib > 0 && !name.is_empty() {
            return Some((name, mib * 1024 * 1024));
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn lspci_gpu_name() -> Option<String> {
    let output = engine_env::command("lspci").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if !lower.contains("vga compatible controller")
            && !lower.contains("display controller")
            && !lower.contains("3d controller")
        {
            continue;
        }
        if let Some(index) = line.find("controller: ") {
            let name = line[index + "controller: ".len()..].trim();
            if !name.is_empty() {
                return Some(name.to_owned());
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn linux_gpu() -> Option<(String, u64, u64)> {
    let entries = fs::read_dir("/sys/class/drm").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let device = entry.path().join("device");
        let read_number = |file: &str| -> u64 {
            fs::read_to_string(device.join(file))
                .ok()
                .and_then(|value| value.trim().parse::<u64>().ok())
                .unwrap_or(0)
        };
        let vram = read_number("mem_info_vram_total");
        let gtt = read_number("mem_info_gtt_total");
        if vram == 0 && gtt == 0 {
            continue;
        }
        let vendor = fs::read_to_string(device.join("vendor"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let mut label = fs::read_to_string(device.join("product_name"))
            .unwrap_or_default()
            .trim()
            .to_owned();
        if label.is_empty() {
            label = lspci_gpu_name().unwrap_or_else(|| {
                if vendor == "0x1002" {
                    "AMD GPU".to_owned()
                } else if vendor == "0x10de" {
                    "NVIDIA GPU".to_owned()
                } else if vendor == "0x8086" {
                    "Intel GPU".to_owned()
                } else {
                    "GPU".to_owned()
                }
            });
        }
        return Some((label, vram, gtt));
    }
    None
}

#[cfg(target_os = "windows")]
fn windows_gpu() -> Option<(String, u64)> {
    if let Some(found) = nvidia_smi_gpu() {
        return Some(found);
    }
    let output = engine_env::command("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_VideoController | Select-Object -First 1 -ExpandProperty Name",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let name = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!name.is_empty()).then_some((name, 0))
}

struct DetectedGpu {
    name: String,
    /// VRAM, or unified memory the GPU can use.
    memory: u64,
    unified: bool,
}

fn detect_gpu(memory_bytes: u64) -> Option<DetectedGpu> {
    #[cfg(target_os = "linux")]
    {
        if let Some((name, vram)) = nvidia_smi_gpu() {
            return Some(DetectedGpu {
                name,
                memory: vram,
                unified: false,
            });
        }
        let (name, vram, gtt) = linux_gpu()?;
        let lower = name.to_ascii_lowercase();
        // APUs (AMD Strix Halo / integrated Radeon and Intel graphics) share
        // system memory; their tiny dedicated VRAM is not the real budget.
        let integrated = lower.contains("intel")
            || lower.contains("radeon graphics")
            || lower.contains("radeon 8")
            || (vram > 0 && vram < 8 * GIB && gtt >= 16 * GIB);
        if integrated {
            let unified = if gtt > 0 {
                memory_bytes.min(vram.saturating_add(gtt))
            } else {
                memory_bytes
            };
            return Some(DetectedGpu {
                name,
                memory: unified.max(vram),
                unified: true,
            });
        }
        if vram > 0 {
            return Some(DetectedGpu {
                name,
                memory: vram,
                unified: false,
            });
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        let (name, vram) = windows_gpu()?;
        let lower = name.to_ascii_lowercase();
        let unified = vram == 0 || lower.contains("intel");
        return Some(DetectedGpu {
            name,
            memory: if unified { memory_bytes } else { vram },
            unified,
        });
    }
    #[cfg(target_os = "macos")]
    {
        if cfg!(target_arch = "aarch64") {
            return Some(DetectedGpu {
                name: "Apple GPU".to_owned(),
                memory: memory_bytes,
                unified: true,
            });
        }
        let _ = (nvidia_smi_gpu, memory_bytes);
        return None;
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = memory_bytes;
        None
    }
}

fn disk_free_bytes(data_dir: &Path) -> u64 {
    let path = fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let Ok(disks) = Disks::new_with_refreshed_list() else {
        return 0;
    };
    let mut best: Option<(usize, u64)> = None;
    for disk in &disks {
        let mount = disk.mount_point();
        let mount_path = fs::canonicalize(mount).unwrap_or_else(|_| mount.to_path_buf());
        if !path.starts_with(&mount_path) {
            continue;
        }
        let length = mount_path.as_os_str().len();
        if best.is_none_or(|(current, _)| length > current) {
            best = Some((length, disk.available_space()));
        }
    }
    best.map(|(_, bytes)| bytes).unwrap_or(0)
}

fn recommend_quant(usable_memory: u64, disk_free: u64) -> (String, String) {
    let fits_memory = |quant: &OmniQuant| {
        omni_quant_total_bytes(quant).saturating_add(OMNI_MEMORY_HEADROOM) <= usable_memory
    };
    let fits_disk = |quant: &OmniQuant| {
        disk_free == 0
            || omni_quant_total_bytes(quant).saturating_add(OMNI_DISK_HEADROOM) <= disk_free
    };
    for quant in OMNI_QUANTS {
        if fits_memory(quant) && fits_disk(quant) {
            return (
                quant.id.to_owned(),
                format!(
                    "{} ({} with voice and vision) fits this computer. {}",
                    quant.label,
                    format_gib(omni_quant_total_bytes(quant)),
                    quant.note
                ),
            );
        }
    }
    let smallest = OMNI_QUANTS.last().expect("the manifest has quants");
    let total = format_gib(omni_quant_total_bytes(smallest));
    let reason = if !fits_disk(smallest) && disk_free > 0 {
        format!(
            "Only {} of disk space is free; free space before downloading {} ({} with voice and vision).",
            format_gib(disk_free),
            smallest.label,
            total
        )
    } else if !fits_memory(smallest) {
        format!(
            "Only {} of usable memory was detected. {} ({} with voice and vision) is the smallest standard quant and may run slowly or need CPU offloading.",
            format_gib(usable_memory),
            smallest.label,
            total
        )
    } else {
        format!(
            "{} ({} with voice and vision) is the safest choice for this computer.",
            smallest.label, total
        )
    };
    (smallest.id.to_owned(), reason)
}

/// Read this computer's CPU, memory, GPU and free disk space, then recommend a
/// MiniCPM-o quant that fits.
pub fn system_hardware(data_dir: &Path) -> HardwareInfo {
    let (cpu, cores, memory_bytes) = match System::new() {
        Ok(mut system) => {
            system.refresh_memory();
            system.refresh_cpu_all();
            let cpu = system
                .cpus()
                .first()
                .map(|cpu| cpu.brand().trim().to_owned())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "CPU".to_owned());
            let cores = u32::try_from(system.cpus().len()).unwrap_or(0);
            (cpu, cores, system.total_memory())
        }
        Err(_) => (
            "CPU".to_owned(),
            std::thread::available_parallelism()
                .map(|count| count.get() as u32)
                .unwrap_or(1),
            0,
        ),
    };
    let gpu = detect_gpu(memory_bytes);
    let (gpu_name, gpu_memory_bytes, unified) = match gpu {
        Some(gpu) => (Some(gpu.name), gpu.memory, gpu.unified),
        None => (None, 0, false),
    };
    let usable_memory_bytes = if gpu_memory_bytes > 0 && (unified || gpu_memory_bytes >= 6 * GIB) {
        gpu_memory_bytes
    } else {
        memory_bytes
    };
    let disk_free = disk_free_bytes(data_dir);
    let (recommended_quant, recommendation) = recommend_quant(usable_memory_bytes, disk_free);
    HardwareInfo {
        cpu,
        cores,
        memory_bytes,
        gpu: gpu_name,
        gpu_memory_bytes,
        unified,
        usable_memory_bytes,
        disk_free_bytes: disk_free,
        recommended_quant,
        recommendation,
    }
}

fn stored_quant(store: &Store) -> String {
    store
        .app_setting(OMNI_QUANT_SETTING_KEY)
        .ok()
        .flatten()
        .map(|value| value.trim().to_owned())
        .filter(|id| OMNI_QUANTS.iter().any(|quant| quant.id == id))
        .unwrap_or_else(|| DEFAULT_OMNI_QUANT.to_owned())
}

impl OmniRuntime {
    pub fn new(data_dir: &Path, store: Arc<Store>) -> Self {
        let cache_dir = data_dir.join("models").join("minicpm-o-5-5");
        let quant = stored_quant(&store);
        let runtime = Self {
            data_dir: data_dir.to_path_buf(),
            store,
            cache_dir,
            quant: Mutex::new(quant),
            model: Mutex::new(ModelSlot {
                state: OmniModelState::Missing,
                bytes: 0,
                error: None,
                directory: None,
            }),
            model_op: Mutex::new(()),
            runtime: Mutex::new(RuntimeSlot {
                child: None,
                error: None,
                state: "stopped".to_owned(),
            }),
        };
        runtime.adopt();
        runtime
    }

    pub fn selected_quant(&self) -> &'static OmniQuant {
        let id = self
            .quant
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        omni_quant(&id)
    }

    fn adopted_directory(&self) -> Option<PathBuf> {
        self.store
            .app_setting(OMNI_MODEL_DIRECTORY_SETTING)
            .ok()
            .flatten()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }

    /// Re-check the selected quant in the configured directory (or the cache).
    /// `missing_state` keeps a not-yet-downloaded quant as "missing" instead of
    /// "failed" so the UI offers a download rather than an error.
    fn refresh_model_slot(&self, missing_state: bool) {
        let quant = self.selected_quant();
        let persisted = self.adopted_directory();
        let exists = persisted.is_some() || self.cache_dir.exists();
        let target = persisted.unwrap_or_else(|| self.cache_dir.clone());
        let mut slot = self.model.lock().unwrap_or_else(|error| error.into_inner());
        if !exists {
            slot.state = OmniModelState::Missing;
            slot.bytes = 0;
            slot.error = None;
            slot.directory = None;
            return;
        }
        slot.directory = Some(target.clone());
        match check_omni_model_layout(&target, quant) {
            Ok(()) => {
                slot.state = OmniModelState::Ready;
                slot.bytes = omni_quant_total_bytes(quant);
                slot.error = None;
            }
            Err(error) => {
                slot.bytes = 0;
                let missing_file = error.to_string().contains("is missing or unreadable");
                if missing_state || missing_file {
                    slot.state = OmniModelState::Missing;
                    slot.error = None;
                } else {
                    slot.state = OmniModelState::Failed;
                    slot.error = Some(error.to_string());
                }
            }
        }
    }

    fn adopt(&self) {
        self.refresh_model_slot(false);
    }

    fn quant_views() -> Vec<OmniQuantView> {
        OMNI_QUANTS
            .iter()
            .map(|quant| OmniQuantView {
                id: quant.id.to_owned(),
                label: quant.label.to_owned(),
                file: quant.file.to_owned(),
                bytes: quant.bytes,
                total_bytes: omni_quant_total_bytes(quant),
                note: quant.note.to_owned(),
            })
            .collect()
    }

    pub fn model_status(&self) -> OmniModelStatus {
        let quant = self.selected_quant();
        let slot = self.model.lock().unwrap_or_else(|error| error.into_inner());
        OmniModelStatus {
            state: slot.state,
            bytes_downloaded: slot.bytes,
            total_bytes: omni_quant_total_bytes(quant),
            error: slot.error.clone(),
            directory: slot
                .directory
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned()),
            model_id: OMNI_MODEL_ID.to_owned(),
            name: OMNI_MODEL_NAME.to_owned(),
            license: OMNI_MODEL_LICENSE.to_owned(),
            source: OMNI_MODEL_SOURCE.to_owned(),
            version: format!("{OMNI_MODEL_REPOSITORY}@{OMNI_MODEL_REVISION}"),
            quant: quant.id.to_owned(),
            shared_bytes: omni_shared_bytes(),
            quants: Self::quant_views(),
        }
    }

    /// Choose a quant. The active engine must be stopped first so it never
    /// keeps a language file the model status no longer describes.
    pub fn set_quant(&self, id: &str) -> Result<OmniModelStatus, EngineError> {
        let Some(quant) = OMNI_QUANTS.iter().find(|quant| quant.id == id) else {
            return Err(EngineError::Omni(format!("unknown MiniCPM-o quant: {id}")));
        };
        let current = self.selected_quant().id;
        if current == quant.id {
            return Ok(self.model_status());
        }
        let running = {
            let mut slot = self
                .runtime
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(child) = slot.child.as_mut() {
                child.try_wait().ok().flatten().is_none()
            } else {
                false
            }
        };
        if running || bridge_health(self.settings().bridge_port) == Ok(true) {
            return Err(EngineError::Omni(
                "stop the local voice engine before changing the model quant".to_owned(),
            ));
        }
        self.store
            .set_app_setting(OMNI_QUANT_SETTING_KEY, quant.id)?;
        *self.quant.lock().unwrap_or_else(|error| error.into_inner()) = quant.id.to_owned();
        self.refresh_model_slot(true);
        Ok(self.model_status())
    }

    fn set_progress(&self, bytes: u64) {
        let mut slot = self.model.lock().unwrap_or_else(|error| error.into_inner());
        slot.state = OmniModelState::Downloading;
        slot.bytes = bytes;
        slot.error = None;
    }

    fn mark_failed(&self, error: &EngineError) {
        let mut slot = self.model.lock().unwrap_or_else(|error| error.into_inner());
        slot.state = OmniModelState::Failed;
        slot.error = Some(error.to_string());
    }

    fn model_directory(&self) -> Result<PathBuf, EngineError> {
        let slot = self.model.lock().unwrap_or_else(|error| error.into_inner());
        if slot.state != OmniModelState::Ready {
            return Err(EngineError::Omni(
                "the MiniCPM-o model is not ready yet".to_owned(),
            ));
        }
        if let Some(directory) = &slot.directory {
            return Ok(directory.clone());
        }
        Err(EngineError::Omni(
            "the MiniCPM-o model directory is missing".to_owned(),
        ))
    }

    pub fn ensure_ready(&self) -> Result<PathBuf, EngineError> {
        let _operation = self
            .model_op
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let quant = self.selected_quant();
        {
            let slot = self.model.lock().unwrap_or_else(|error| error.into_inner());
            if slot.state == OmniModelState::Ready
                && let Some(directory) = &slot.directory
                && check_omni_model_layout(directory, quant).is_ok()
            {
                return Ok(directory.clone());
            }
        }
        if check_omni_model_layout(&self.cache_dir, quant).is_ok() {
            let mut slot = self.model.lock().unwrap_or_else(|error| error.into_inner());
            slot.state = OmniModelState::Ready;
            slot.bytes = omni_quant_total_bytes(quant);
            slot.error = None;
            slot.directory = Some(self.cache_dir.clone());
            drop(slot);
            let _ = self.store.set_app_setting(
                OMNI_MODEL_DIRECTORY_SETTING,
                &self.cache_dir.to_string_lossy(),
            );
            return Ok(self.cache_dir.clone());
        }
        fs::create_dir_all(&self.cache_dir)?;
        let client = Client::builder()
            .redirect(Policy::custom(|attempt| {
                if attempt.previous().len() >= 8 {
                    attempt.stop()
                } else if attempt.url().scheme() == "https" {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(6 * 60 * 60))
            .user_agent("Elucid/0.1 (MiniCPM-o model downloader)")
            .build()
            .map_err(|error| {
                EngineError::Omni(format!("could not build the HTTP client: {error}"))
            })?;
        let mut completed = 0_u64;
        {
            let mut slot = self.model.lock().unwrap_or_else(|error| error.into_inner());
            slot.state = OmniModelState::Downloading;
            slot.bytes = 0;
            slot.error = None;
            slot.directory = None;
        }
        for file in omni_manifest(quant) {
            let final_path = self.cache_dir.join(file.path);
            if verify_omni_file(&final_path, &file).is_ok() {
                completed = completed.saturating_add(file.bytes);
                self.set_progress(completed);
                continue;
            }
            if let Err(error) = self.download_one(&client, &file, completed) {
                self.mark_failed(&error);
                return Err(error);
            }
            if let Err(error) = verify_omni_file(&final_path, &file) {
                self.mark_failed(&error);
                return Err(error);
            }
            completed = completed.saturating_add(file.bytes);
            self.set_progress(completed);
        }
        {
            let mut slot = self.model.lock().unwrap_or_else(|error| error.into_inner());
            slot.state = OmniModelState::Verifying;
        }
        if let Err(error) = verify_omni_model_directory(&self.cache_dir, quant.id) {
            self.mark_failed(&error);
            return Err(error);
        }
        {
            let mut slot = self.model.lock().unwrap_or_else(|error| error.into_inner());
            slot.state = OmniModelState::Ready;
            slot.bytes = omni_quant_total_bytes(quant);
            slot.error = None;
            slot.directory = Some(self.cache_dir.clone());
        }
        let _ = self.store.set_app_setting(
            OMNI_MODEL_DIRECTORY_SETTING,
            &self.cache_dir.to_string_lossy(),
        );
        Ok(self.cache_dir.clone())
    }

    fn download_one(
        &self,
        client: &Client,
        file: &OmniModelFile,
        completed: u64,
    ) -> Result<(), EngineError> {
        let final_path = self.cache_dir.join(file.path);
        let part_path = self.cache_dir.join(format!("{}.part", file.path));
        if let Some(parent) = part_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let url = format!(
            "https://huggingface.co/{OMNI_MODEL_REPOSITORY}/resolve/{OMNI_MODEL_REVISION}/{}",
            file.path
        );
        let response = client.get(&url).send().map_err(|error| {
            EngineError::Omni(format!("could not download {}: {error}", file.path))
        })?;
        if !response.status().is_success() {
            return Err(EngineError::Omni(format!(
                "model file {} returned HTTP {}",
                file.path,
                response.status()
            )));
        }
        if let Some(length) = response.content_length()
            && length != file.bytes
        {
            return Err(EngineError::Omni(format!(
                "model file {} has HTTP Content-Length {length}, expected {}",
                file.path, file.bytes
            )));
        }
        let mut handle = File::create(&part_path)?;
        let mut reader = response.take(file.bytes.saturating_add(1));
        let mut buffer = vec![0_u8; 256 * 1024];
        let mut written = 0_u64;
        let mut reported = 0_u64;
        loop {
            let read = reader.read(&mut buffer).map_err(|error| {
                EngineError::Omni(format!("download of {} failed: {error}", file.path))
            })?;
            if read == 0 {
                break;
            }
            handle.write_all(&buffer[..read])?;
            written += read as u64;
            if written > file.bytes {
                return Err(EngineError::Omni(format!(
                    "model file {} was larger than expected",
                    file.path
                )));
            }
            if written.saturating_sub(reported) >= DOWNLOAD_PROGRESS_STEP {
                reported = written;
                self.set_progress(completed.saturating_add(written));
            }
        }
        drop(handle);
        if written != file.bytes {
            return Err(EngineError::Omni(format!(
                "model file {} downloaded {written} bytes, expected {}",
                file.path, file.bytes
            )));
        }
        fs::rename(&part_path, &final_path)?;
        Ok(())
    }

    pub fn use_directory(&self, directory: &Path) -> Result<(), EngineError> {
        let quant = self.selected_quant();
        verify_omni_model_directory(directory, quant.id)?;
        let encoded = directory.to_string_lossy().into_owned();
        self.store
            .set_app_setting(OMNI_MODEL_DIRECTORY_SETTING, &encoded)?;
        let mut slot = self.model.lock().unwrap_or_else(|error| error.into_inner());
        slot.state = OmniModelState::Ready;
        slot.bytes = omni_quant_total_bytes(quant);
        slot.error = None;
        slot.directory = Some(directory.to_path_buf());
        Ok(())
    }

    pub fn settings(&self) -> OmniRuntimeSettings {
        let raw = self
            .store
            .app_setting(OMNI_RUNTIME_SETTINGS_KEY)
            .ok()
            .flatten();
        let mut settings = raw
            .as_deref()
            .and_then(|raw| serde_json::from_str::<OmniRuntimeSettings>(raw).ok())
            .unwrap_or_default();
        // Older builds defaulted to a 32k (or 16k) voice context and the voice
        // model cut long sentences off. Raise the stored value once, keeping
        // larger or later user-chosen values untouched.
        let migrated_key = "voice.omni.context.v2";
        if self
            .store
            .app_setting(migrated_key)
            .ok()
            .flatten()
            .is_none()
        {
            if raw.is_some() && settings.context_size <= 32_768 {
                settings.context_size = 65_536;
                if let Ok(encoded) = serde_json::to_string(&settings) {
                    let _ = self
                        .store
                        .set_app_setting(OMNI_RUNTIME_SETTINGS_KEY, &encoded);
                }
            }
            let _ = self.store.set_app_setting(migrated_key, "1");
        }
        if settings.binary_path.trim().is_empty() {
            settings.binary_path = detect_engine_binary();
        }
        settings
    }

    pub fn save_settings(
        &self,
        mut settings: OmniRuntimeSettings,
    ) -> Result<OmniRuntimeSettings, EngineError> {
        settings.binary_path = settings.binary_path.trim().to_owned();
        if settings.bridge_port < 1024 || settings.omni_port < 1024 {
            return Err(EngineError::Omni(
                "ports must be between 1024 and 65535".to_owned(),
            ));
        }
        if settings.bridge_port == settings.omni_port {
            return Err(EngineError::Omni(
                "the bridge port and the engine port must differ".to_owned(),
            ));
        }
        if settings.threads == 0 || settings.threads > 256 {
            return Err(EngineError::Omni(
                "threads must be between 1 and 256".to_owned(),
            ));
        }
        if settings.context_size < 2048 || settings.context_size > 1_048_576 {
            return Err(EngineError::Omni(
                "context size must be between 2048 and 1048576".to_owned(),
            ));
        }
        if settings.binary_path.chars().count() > 2048 {
            return Err(EngineError::Omni(
                "the engine binary path is too long".to_owned(),
            ));
        }
        let encoded = serde_json::to_string(&settings)
            .map_err(|error| EngineError::Omni(error.to_string()))?;
        self.store
            .set_app_setting(OMNI_RUNTIME_SETTINGS_KEY, &encoded)?;
        Ok(settings)
    }

    fn write_bridge_script(&self) -> Result<PathBuf, EngineError> {
        let directory = self.data_dir.join("omni");
        fs::create_dir_all(&directory)?;
        let path = directory.join("omni_bridge.py");
        let existing = fs::read_to_string(&path).unwrap_or_default();
        if existing != BRIDGE_SCRIPT {
            fs::write(&path, BRIDGE_SCRIPT)?;
        }
        Ok(path)
    }

    pub fn status(&self) -> OmniRuntimeStatus {
        let settings = self.settings();
        let model = self.model_status();
        let endpoint = endpoint_for(settings.bridge_port);
        let (state, error) = {
            let mut slot = self
                .runtime
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let mut state = slot.state.clone();
            let mut error = slot.error.clone();
            if let Some(child) = slot.child.as_mut() {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        slot.child = None;
                        state = "failed".to_owned();
                        error = Some(format!(
                            "the local voice engine exited ({status}); see the omni log"
                        ));
                    }
                    Ok(None) => {
                        if state != "failed" {
                            match bridge_health(settings.bridge_port) {
                                Ok(true) => state = "ready".to_owned(),
                                _ => state = "starting".to_owned(),
                            }
                        }
                    }
                    Err(_) => {}
                }
            } else if bridge_health(settings.bridge_port) == Ok(true) {
                // Left running by an Elucid that was closed the hard way: it
                // serves this one just as well.
                state = "ready".to_owned();
                error = None;
            } else if state == "ready" || state == "starting" {
                state = "stopped".to_owned();
            }
            slot.state = state.clone();
            slot.error = error.clone();
            (state, error)
        };
        OmniRuntimeStatus {
            ready: state == "ready",
            state,
            endpoint,
            error,
            binary_path: settings.binary_path,
            bridge_port: settings.bridge_port,
            omni_port: settings.omni_port,
            model,
        }
    }

    pub fn start(&self) -> Result<OmniRuntimeStatus, EngineError> {
        let settings = self.settings();
        let model_directory = self.model_directory()?;
        let mut slot = self
            .runtime
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(child) = slot.child.as_mut() {
            if child.try_wait().ok().flatten().is_none() {
                drop(slot);
                return Ok(self.status());
            }
            slot.child = None;
        }
        // A leftover bridge from a previous run (same loopback endpoint) can be
        // adopted instead of colliding on the port.
        if bridge_health(settings.bridge_port) == Ok(true) {
            slot.error = None;
            slot.state = "ready".to_owned();
            drop(slot);
            return Ok(self.status());
        }
        if settings.binary_path.is_empty() || !Path::new(&settings.binary_path).is_file() {
            return Err(EngineError::Omni(
                "set the path to the llama-omni-server binary first".to_owned(),
            ));
        }
        let script = self.write_bridge_script()?;
        let log_path = self.data_dir.join("omni").join("omni.log");
        let log_handle = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;
        let log_error = log_handle.try_clone()?;
        let mut command = python_bridge_command();
        command
            .arg(&script)
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(settings.bridge_port.to_string())
            .arg("--omni-url")
            .arg(format!("http://127.0.0.1:{}", settings.omni_port))
            .arg("--model")
            .arg(OMNI_MODEL_ID)
            .arg("--omni-server-bin")
            .arg(settings.binary_path.trim())
            .arg("--model-dir")
            .arg(&model_directory)
            .arg("--model-file")
            .arg(self.selected_quant().file)
            .arg("--omni-port")
            .arg(settings.omni_port.to_string())
            .arg("--ctx")
            .arg(settings.context_size.to_string())
            .arg("--threads")
            .arg(settings.threads.to_string())
            .arg("--ngl")
            .arg(settings.gpu_layers.to_string())
            .arg("--engine-log")
            .arg(&log_path)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log_handle))
            .stderr(Stdio::from(log_error));
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let child = command.spawn().map_err(|error| {
            EngineError::Omni(format!("could not start the local voice engine: {error}"))
        })?;
        slot.child = Some(child);
        slot.error = None;
        slot.state = "starting".to_owned();
        drop(slot);
        Ok(self.status())
    }

    pub fn stop(&self) -> OmniRuntimeStatus {
        let bridge_port = self.settings().bridge_port;
        let stopped_child = {
            let mut slot = self
                .runtime
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let child = slot.child.take();
            let stopped = child.is_some();
            if let Some(mut child) = child {
                terminate_child(&mut child);
            }
            slot.state = "stopped".to_owned();
            slot.error = None;
            stopped
        };
        if !stopped_child && bridge_health(bridge_port) == Ok(true) {
            // Ask a leftover/untracked bridge on our loopback endpoint to stop.
            if let Ok(client) = Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(3))
                .build()
            {
                let _ = client
                    .post(format!("http://127.0.0.1:{bridge_port}/shutdown"))
                    .send();
            }
            let deadline = Instant::now() + Duration::from_secs(6);
            while Instant::now() < deadline && bridge_health(bridge_port) == Ok(true) {
                std::thread::sleep(Duration::from_millis(120));
            }
        }
        self.status()
    }
}

const SCREEN_WIDTH: u32 = 1280;

/// Name and logical width of the screen the user is at, where the desktop tells.
fn focused_screen() -> Option<(String, f64)> {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let output = engine_env::command("hyprctl")
        .args(["-j", "monitors"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let screens: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let screen = screens
        .as_array()?
        .iter()
        .find(|screen| screen["focused"].as_bool() == Some(true))?;
    let name = screen["name"].as_str()?.to_owned();
    let is_turned = screen["transform"].as_i64().unwrap_or(0) % 2 == 1;
    let side = if is_turned { "height" } else { "width" };
    let width = screen[side].as_f64()? / screen["scale"].as_f64().filter(|scale| *scale > 0.0)?;
    (width > 0.0).then_some((name, width))
}

/// Width and height from the frame header of a JPEG.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    while at + 9 < bytes.len() {
        if bytes[at] != 0xFF {
            return None;
        }
        let marker = bytes[at + 1];
        let pair = |at: usize| u32::from(u16::from_be_bytes([bytes[at], bytes[at + 1]]));
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            return Some((pair(at + 7), pair(at + 5)));
        }
        at += 2 + pair(at + 2) as usize;
    }
    None
}

fn capture_screen() -> Result<ScreenCapture, EngineError> {
    use base64::Engine as _;
    #[cfg(target_os = "macos")]
    {
        let temp = std::env::temp_dir().join(format!(
            "elucid-screen-{}-{}.png",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        let output = engine_env::command("screencapture")
            .args(["-x", "-t", "png"])
            .arg(&temp)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        if let Ok(output) = output
            && output.status.success()
        {
            let bytes = fs::read(&temp).unwrap_or_default();
            let _ = fs::remove_file(&temp);
            if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() >= 24 {
                let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
                let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
                let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
                return Ok(ScreenCapture {
                    data_url: format!("data:image/png;base64,{encoded}"),
                    width,
                    height,
                    source: "screencapture -x -t png".to_owned(),
                });
            }
        }
        let _ = fs::remove_file(&temp);
    }
    // One screen, as wide as a vision model looks at it anyway, as JPEG: a third
    // of the bytes, and up to half a second less before the answer.
    let focused = focused_screen();
    let jpeg = |scale: &str, screen: Option<&str>| {
        let mut args = ["-t", "jpeg", "-q", "80", "-s", scale]
            .map(str::to_owned)
            .to_vec();
        if let Some(screen) = screen {
            args.extend(["-o".to_owned(), screen.to_owned()]);
        }
        args.push("-".to_owned());
        ("grim", args)
    };
    let plain = |program: &'static str, args: &[&str]| {
        (
            program,
            args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(),
        )
    };
    let mut attempts = Vec::new();
    if let Some((name, width)) = &focused {
        let scale = (f64::from(SCREEN_WIDTH) / width).min(1.0);
        attempts.push(jpeg(&format!("{scale:.3}"), Some(name)));
    }
    attempts.extend([
        jpeg("1", None),
        plain("grim", &["-t", "png", "-"]),
        plain("import", &["-window", "root", "png:-"]),
        plain("scrot", &["-o", "-"]),
    ]);
    for (program, args) in attempts {
        let Ok(output) = engine_env::command(program)
            .args(&args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            continue;
        };
        if !output.status.success() || output.stdout.is_empty() {
            continue;
        }
        let bytes = output.stdout;
        let is_png = bytes.starts_with(b"\x89PNG\r\n\x1a\n");
        let is_jpeg = bytes.starts_with(&[0xFF, 0xD8]);
        if !is_png && !is_jpeg {
            continue;
        }
        let (width, height) = if is_png && bytes.len() >= 24 {
            (
                u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
                u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
            )
        } else {
            jpeg_size(&bytes).unwrap_or((0, 0))
        };
        let mime = if is_png { "image/png" } else { "image/jpeg" };
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        return Ok(ScreenCapture {
            data_url: format!("data:{mime};base64,{encoded}"),
            width,
            height,
            source: format!("{program} {}", args.join(" ")),
        });
    }
    Err(EngineError::Omni(
        "no screen capture tool is available (tried screencapture, grim, import, scrot)".to_owned(),
    ))
}

impl Engine {
    fn inner_omni_runtime(&self) -> Arc<OmniRuntime> {
        Arc::clone(&self.inner.omni)
    }

    pub fn omni_model_status(&self) -> OmniModelStatus {
        self.inner_omni_runtime().model_status()
    }

    pub async fn prepare_omni_model(&self) -> Result<OmniModelStatus, EngineError> {
        let runtime = self.inner_omni_runtime();
        let worker = Arc::clone(&runtime);
        tokio::task::spawn_blocking(move || worker.ensure_ready()).await??;
        Ok(runtime.model_status())
    }

    pub fn use_omni_model_directory(
        &self,
        directory: &Path,
    ) -> Result<OmniModelStatus, EngineError> {
        let runtime = self.inner_omni_runtime();
        runtime.use_directory(directory)?;
        Ok(runtime.model_status())
    }

    pub fn omni_runtime_settings(&self) -> OmniRuntimeSettings {
        self.inner_omni_runtime().settings()
    }

    pub fn set_omni_runtime_settings(
        &self,
        settings: OmniRuntimeSettings,
    ) -> Result<OmniRuntimeSettings, EngineError> {
        self.inner_omni_runtime().save_settings(settings)
    }

    pub fn omni_runtime_status(&self) -> OmniRuntimeStatus {
        self.inner_omni_runtime().status()
    }

    pub fn set_omni_quant(&self, id: &str) -> Result<OmniModelStatus, EngineError> {
        self.inner_omni_runtime().set_quant(id)
    }

    pub fn system_hardware(&self) -> HardwareInfo {
        system_hardware(&self.inner_omni_runtime().data_dir)
    }

    pub fn omni_runtime_start(&self) -> Result<OmniRuntimeStatus, EngineError> {
        self.inner_omni_runtime().start()
    }

    pub fn omni_runtime_stop(&self) -> Result<OmniRuntimeStatus, EngineError> {
        Ok(self.inner_omni_runtime().stop())
    }

    /// Point an AI provider and the voice STT/TTS settings at the local
    /// MiniCPM-o omni engine so voice mode talks, listens and speaks through it.
    pub fn omni_use_for_voice(&self) -> Result<VoiceStatus, EngineError> {
        let runtime = self.inner_omni_runtime();
        let status = runtime.status();
        if !status.ready {
            return Err(EngineError::Omni(
                "start the local MiniCPM-o voice engine first".to_owned(),
            ));
        }
        let endpoint = status.endpoint.clone();
        let existing = self
            .ai_providers()?
            .into_iter()
            .find(|provider| provider.base_url == endpoint || provider.name == OMNI_PROVIDER_NAME);
        self.ai_save_provider(AiProviderInput {
            id: existing.map(|provider| provider.id),
            name: OMNI_PROVIDER_NAME.to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: endpoint.clone(),
            model: OMNI_MODEL_ID.to_owned(),
            timeout_ms: 600_000,
            context_tokens: 65_536,
            is_default: true,
        })?;
        let mut settings: VoiceSettings = self.voice_settings()?;
        settings.stt_base_url = endpoint.clone();
        settings.stt_model = OMNI_MODEL_ID.to_owned();
        settings.stt_language_mode = LanguageMode::None;
        settings.stt_language = String::new();
        if self.inner.tinyasr.ensure_ready().is_ok() {
            settings.stt_engine = "tinyasr".to_owned();
        }
        // The fast voice starts within a tenth of a second; the model needs
        // several for the same sentence.
        if self.inner.fast_voice.is_ready() {
            settings.tts_engine = "fast".to_owned();
        }
        settings.tts_base_url = endpoint;
        settings.tts_model = OMNI_MODEL_ID.to_owned();
        settings.tts_voice = String::new();
        settings.tts_format = "wav".to_owned();
        self.set_voice_settings(settings)
    }

    pub fn capture_screen(&self) -> Result<ScreenCapture, EngineError> {
        capture_screen()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_command_drops_inherited_python_environment() {
        let command = python_bridge_command();
        let envs: Vec<_> = command.get_envs().collect();
        assert!(
            envs.iter()
                .any(|(name, value)| *name == "PYTHONHOME" && value.is_none())
        );
        assert!(
            envs.iter()
                .any(|(name, value)| *name == "PYTHONPATH" && value.is_none())
        );
    }

    #[test]
    fn bridge_script_starts_through_the_bridge_command() {
        let directory = tempfile::tempdir().unwrap();
        let script = directory.path().join("omni_bridge.py");
        std::fs::write(&script, BRIDGE_SCRIPT).unwrap();
        let output = match python_bridge_command().arg(&script).arg("--help").output() {
            Ok(output) => output,
            // Environments without a system Python have nothing to start here.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => panic!("could not start python3: {error}"),
        };
        assert!(
            output.status.success(),
            "bridge --help failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn every_quant_has_a_unique_id_and_a_pinned_file() {
        let mut ids: Vec<&str> = OMNI_QUANTS.iter().map(|quant| quant.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), OMNI_QUANTS.len());
        assert!(
            OMNI_QUANTS
                .iter()
                .any(|quant| quant.id == DEFAULT_OMNI_QUANT)
        );
        for quant in OMNI_QUANTS {
            assert!(quant.file.ends_with(".gguf"));
            assert_eq!(quant.sha256.len(), 64);
            assert!(quant.bytes > 10 * GIB);
        }
        assert_eq!(omni_shared_bytes(), 3_497_163_840);
        assert_eq!(omni_quant("missing").id, DEFAULT_OMNI_QUANT);
    }

    #[test]
    fn this_computer_gets_a_valid_recommendation() {
        let hardware = system_hardware(Path::new("/tmp"));
        assert!(!hardware.cpu.is_empty());
        assert!(!hardware.recommendation.is_empty());
        assert!(
            OMNI_QUANTS
                .iter()
                .any(|quant| quant.id == hardware.recommended_quant)
        );
    }

    #[test]
    fn memory_picks_the_best_quant_that_fits() {
        let plenty = 128 * GIB;
        assert_eq!(recommend_quant(plenty, 400 * GIB).0, "ad-q5-k-m");
        assert_eq!(recommend_quant(32 * GIB, plenty).0, "ad-q5-k-m");
        assert_eq!(recommend_quant(28 * GIB, plenty).0, "q4-k-m");
        assert_eq!(recommend_quant(24 * GIB, plenty).0, "ad-iq3-s");
        assert_eq!(recommend_quant(20 * GIB, plenty).0, "ad-iq2-m");
        assert_eq!(recommend_quant(16 * GIB, plenty).0, "gsq-rco-iq2-m");
        // A small disk downgrades the choice even on a strong computer.
        assert_eq!(recommend_quant(plenty, 20 * GIB).0, "ad-iq2-m");
        assert_eq!(recommend_quant(plenty, 17 * GIB).0, "gsq-rco-iq2-m");
        // Unknown disk space (0) does not block a memory-based choice.
        assert_eq!(recommend_quant(plenty, 0).0, "ad-q5-k-m");
    }
}
