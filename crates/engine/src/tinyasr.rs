//! TinyASR (TelegramMessenger/TinyASR) local speech-to-text provisioning.
//!
//! TinyASR ships small INT4 Zipformer recognisers (~30–38 MiB gzipped) that
//! cover 75 languages together with a Silero VAD model and a spoken-language
//! identification model. The files are downloaded from Hugging Face, verified
//! against sha256, decompressed, and executed in-process through the `tinyasr`
//! Rust crate so voice mode can hear you without any speech server.

use crate::engine::Engine;
use crate::error::EngineError;
use engine_speech::LanguageMode;
use flate2::read::GzDecoder;
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const TINYASR_REPOSITORY: &str = "TelegramMessenger/TinyASR";
pub const TINYASR_REVISION: &str = "0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239";
pub const TINYASR_MODEL_ID: &str = "tinyasr";
pub const TINYASR_NAME: &str = "TinyASR";
pub const TINYASR_LICENSE: &str = "Apache-2.0";
pub const TINYASR_SOURCE: &str = "TelegramMessenger/TinyASR · INT4 Zipformer speech-to-text";
pub const TINYASR_PAGE_URL: &str = "https://huggingface.co/TelegramMessenger/TinyASR";
/// Language packs downloaded by the default "Download TinyASR" action: Swedish
/// with its Nordic/Dutch neighbours, and English with Russian/Ukrainian.
pub const TINYASR_DEFAULT_PACKS: &[&str] = &["nl-sv-no-da-is-af", "en-ru-uk"];
const DOWNLOAD_PROGRESS_STEP: u64 = 512 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct TinyAsrFile {
    /// Path inside the Hugging Face repository.
    pub path: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    /// Relative path inside the local TinyASR cache directory.
    pub target: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct TinyAsrPack {
    pub id: &'static str,
    pub languages: &'static [&'static str],
    pub file: TinyAsrFile,
}

pub const TINYASR_SHARED_FILES: &[TinyAsrFile] = &[
    TinyAsrFile {
        path: "models/silero_vad.onnx.gz",
        bytes: 1936861,
        sha256: "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
        target: "silero_vad.onnx",
    },
    TinyAsrFile {
        path: "models/tinylid.bin.gz",
        bytes: 3877996,
        sha256: "40237963d6012b31ac8a62a3efe887f0a1a1a07ed6dd99bf0b3e48b739029876",
        target: "tinylid.bin",
    },
    TinyAsrFile {
        path: "models/tinypar.tpar.gz",
        bytes: 714826,
        sha256: "cc84c450dd4e4fd84932e09f1e4154cced22ce2026a2e949d26ceeca072a4d50",
        target: "tinypar.tpar",
    },
];

pub const TINYASR_PACKS: &[TinyAsrPack] = &[
    TinyAsrPack {
        id: "am",
        languages: &["am"],
        file: TinyAsrFile {
            path: "models/am.tzf.gz",
            bytes: 36730123,
            sha256: "51a75b6df8bdc1b1d220015c5a9849499dfe63b8e1c59b7e9d4fa5777f6bb827",
            target: "packs/am.tzf",
        },
    },
    TinyAsrPack {
        id: "ar",
        languages: &["ar"],
        file: TinyAsrFile {
            path: "models/ar.tzf.gz",
            bytes: 31288180,
            sha256: "ab77dcb6a17fd2b4b0d0ecf1534f6b1147ab28dbabcd6e5a4c4340bdd5eeb4e3",
            target: "packs/ar.tzf",
        },
    },
    TinyAsrPack {
        id: "be",
        languages: &["be"],
        file: TinyAsrFile {
            path: "models/be.tzf.gz",
            bytes: 36771925,
            sha256: "550c75a2e67f7d9a8f9a294a30d174ea3d4e6823035ce7905581f034c406f744",
            target: "packs/be.tzf",
        },
    },
    TinyAsrPack {
        id: "bg-sr-hr-bs-sl-mk",
        languages: &["bg", "sr", "hr", "bs", "sl", "mk"],
        file: TinyAsrFile {
            path: "models/bg-sr-hr-bs-sl-mk.tzf.gz",
            bytes: 36792910,
            sha256: "5a0818f88129b4ca15a6e5684901329a056661d9b8b8025d69ac8bb242d9d189",
            target: "packs/bg-sr-hr-bs-sl-mk.tzf",
        },
    },
    TinyAsrPack {
        id: "bn",
        languages: &["bn"],
        file: TinyAsrFile {
            path: "models/bn.tzf.gz",
            bytes: 35834382,
            sha256: "acf676cdf33b97072f83224a5af7af105f1a4d86d7e448b6a4afc5d387cba791",
            target: "packs/bn.tzf",
        },
    },
    TinyAsrPack {
        id: "el",
        languages: &["el"],
        file: TinyAsrFile {
            path: "models/el.tzf.gz",
            bytes: 35845004,
            sha256: "d3f8672c1908d2bcc34c92ee33b32ea89deea0c0e94559b923d5b4a7f3cc2361",
            target: "packs/el.tzf",
        },
    },
    TinyAsrPack {
        id: "en-es-it-pt",
        languages: &["en", "es", "it", "pt"],
        file: TinyAsrFile {
            path: "models/en-es-it-pt.tzf.gz",
            bytes: 32201841,
            sha256: "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20",
            target: "packs/en-es-it-pt.tzf",
        },
    },
    TinyAsrPack {
        id: "en-fa",
        languages: &["en", "fa"],
        file: TinyAsrFile {
            path: "models/en-fa.tzf.gz",
            bytes: 30111631,
            sha256: "026ec5da9f9eede7619f2c18e1fe2766a389dd6368f998572d2edc7cb9e36411",
            target: "packs/en-fa.tzf",
        },
    },
    TinyAsrPack {
        id: "en-km",
        languages: &["en", "km"],
        file: TinyAsrFile {
            path: "models/en-km.tzf.gz",
            bytes: 30127841,
            sha256: "3c967ecf85208ef859f8610084df306b844f01a82f072aeda1413f960774d590",
            target: "packs/en-km.tzf",
        },
    },
    TinyAsrPack {
        id: "en-ru-uk",
        languages: &["en", "ru", "uk"],
        file: TinyAsrFile {
            path: "models/en-ru-uk.tzf.gz",
            bytes: 33400935,
            sha256: "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53",
            target: "packs/en-ru-uk.tzf",
        },
    },
    TinyAsrPack {
        id: "fa",
        languages: &["fa"],
        file: TinyAsrFile {
            path: "models/fa.tzf.gz",
            bytes: 35815690,
            sha256: "88dce8f9af55e337f325834222808017fe5764a35e5a8ac52375b4779808e71f",
            target: "packs/fa.tzf",
        },
    },
    TinyAsrPack {
        id: "fr-de",
        languages: &["fr", "de"],
        file: TinyAsrFile {
            path: "models/fr-de.tzf.gz",
            bytes: 32274593,
            sha256: "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226",
            target: "packs/fr-de.tzf",
        },
    },
    TinyAsrPack {
        id: "gu-bn-pa-si-or-as",
        languages: &["gu", "bn", "pa", "si", "or", "as"],
        file: TinyAsrFile {
            path: "models/gu-bn-pa-si-or-as.tzf.gz",
            bytes: 38290793,
            sha256: "5199fb8981ed019731d7baa1b078043607814b9c10ee76f0ef741a4583d9c83d",
            target: "packs/gu-bn-pa-si-or-as.tzf",
        },
    },
    TinyAsrPack {
        id: "he",
        languages: &["he"],
        file: TinyAsrFile {
            path: "models/he.tzf.gz",
            bytes: 37799563,
            sha256: "dcda824d137c690816796803af6dfccaab82beb3a1d9387e446803b12aa2d365",
            target: "packs/he.tzf",
        },
    },
    TinyAsrPack {
        id: "hi-mr-ur",
        languages: &["hi", "mr", "ur"],
        file: TinyAsrFile {
            path: "models/hi-mr-ur.tzf.gz",
            bytes: 31845582,
            sha256: "e3e961db0dfb0fc7508b70015280a1e7aae97d5a458840ca08b7d475e59a94ed",
            target: "packs/hi-mr-ur.tzf",
        },
    },
    TinyAsrPack {
        id: "hu-fi-et",
        languages: &["hu", "fi", "et"],
        file: TinyAsrFile {
            path: "models/hu-fi-et.tzf.gz",
            bytes: 37774766,
            sha256: "1a9748a89206e1dd0d34111d36e9c26e6ce81118da9258287601adcaaebca353",
            target: "packs/hu-fi-et.tzf",
        },
    },
    TinyAsrPack {
        id: "id-ms",
        languages: &["id", "ms"],
        file: TinyAsrFile {
            path: "models/id-ms.tzf.gz",
            bytes: 31307736,
            sha256: "5f4dc3a9a59b4ffbac3dfcef3cbd487c1859cb3967f38c1400e7a85230ae7eac",
            target: "packs/id-ms.tzf",
        },
    },
    TinyAsrPack {
        id: "ja",
        languages: &["ja"],
        file: TinyAsrFile {
            path: "models/ja.tzf.gz",
            bytes: 38764152,
            sha256: "a45ae9ceefd835f445129186d305162ee40a2c7603b2c8bd762e4a51cbb303d7",
            target: "packs/ja.tzf",
        },
    },
    TinyAsrPack {
        id: "ka-hy",
        languages: &["ka", "hy"],
        file: TinyAsrFile {
            path: "models/ka-hy.tzf.gz",
            bytes: 36813389,
            sha256: "28977ea8f4dae34968e1bc8f717dc8c34773fdbad97e5991c4fa369e22e5d73b",
            target: "packs/ka-hy.tzf",
        },
    },
    TinyAsrPack {
        id: "kk-ky",
        languages: &["kk", "ky"],
        file: TinyAsrFile {
            path: "models/kk-ky.tzf.gz",
            bytes: 37766858,
            sha256: "9af0bc3bb49824d7c5e02a9f81118b19d5d8984af75479a8ab18e8e0ccc7bd12",
            target: "packs/kk-ky.tzf",
        },
    },
    TinyAsrPack {
        id: "ko",
        languages: &["ko"],
        file: TinyAsrFile {
            path: "models/ko.tzf.gz",
            bytes: 37771646,
            sha256: "90628502ceb88b0d06f7d47a0d01f2a2c5be7ff5df940050c8a58837396a24f0",
            target: "packs/ko.tzf",
        },
    },
    TinyAsrPack {
        id: "ku",
        languages: &["ku"],
        file: TinyAsrFile {
            path: "models/ku.tzf.gz",
            bytes: 36787158,
            sha256: "142e1985f19571e75761fecd7d40d27d67f6c21090e4245cdebbb28205b08ae8",
            target: "packs/ku.tzf",
        },
    },
    TinyAsrPack {
        id: "lt-lv",
        languages: &["lt", "lv"],
        file: TinyAsrFile {
            path: "models/lt-lv.tzf.gz",
            bytes: 36807639,
            sha256: "908d833e27a77289c20ff114b9567e45836d33eb7b79af037df649906b7d6991",
            target: "packs/lt-lv.tzf",
        },
    },
    TinyAsrPack {
        id: "mn",
        languages: &["mn"],
        file: TinyAsrFile {
            path: "models/mn.tzf.gz",
            bytes: 36715471,
            sha256: "4ad0c074a4996f2e7de27a96504b5967fb53dc218b1c701c7c7b34d87f50f295",
            target: "packs/mn.tzf",
        },
    },
    TinyAsrPack {
        id: "my",
        languages: &["my"],
        file: TinyAsrFile {
            path: "models/my.tzf.gz",
            bytes: 35838550,
            sha256: "d0deec7b8c745e5f66424c3b98e745d300b0c5f881372a040216dfcbdffda7ce",
            target: "packs/my.tzf",
        },
    },
    TinyAsrPack {
        id: "nl-sv-no-da-is-af",
        languages: &["nl", "sv", "no", "da", "is", "af"],
        file: TinyAsrFile {
            path: "models/nl-sv-no-da-is-af.tzf.gz",
            bytes: 38278216,
            sha256: "f3953e13b986071c11fc333ae6d9ca973fc0a67e9364fb5203e4ac7082e8d234",
            target: "packs/nl-sv-no-da-is-af.tzf",
        },
    },
    TinyAsrPack {
        id: "pl-cs-sk",
        languages: &["pl", "cs", "sk"],
        file: TinyAsrFile {
            path: "models/pl-cs-sk.tzf.gz",
            bytes: 31813763,
            sha256: "66ecf9a7b787e9dc77e8b1eb56357e38f309101ea8c531825b34961f8da891fd",
            target: "packs/pl-cs-sk.tzf",
        },
    },
    TinyAsrPack {
        id: "ro-sq",
        languages: &["ro", "sq"],
        file: TinyAsrFile {
            path: "models/ro-sq.tzf.gz",
            bytes: 36809390,
            sha256: "3ded1e7a2330cf38ebabbf1521d90f91ab6f3c32fbf01be009910fc190546d91",
            target: "packs/ro-sq.tzf",
        },
    },
    TinyAsrPack {
        id: "ta-te-kn-ml",
        languages: &["ta", "te", "kn", "ml"],
        file: TinyAsrFile {
            path: "models/ta-te-kn-ml.tzf.gz",
            bytes: 38749394,
            sha256: "650a602c38c3472f0edc7aed79419fa059dc1b8887dc2e49e2333503add04853",
            target: "packs/ta-te-kn-ml.tzf",
        },
    },
    TinyAsrPack {
        id: "tg",
        languages: &["tg"],
        file: TinyAsrFile {
            path: "models/tg.tzf.gz",
            bytes: 36742394,
            sha256: "362f72d70df36b7c7dfeb78b440165d2c3035468dcb39eed0997aa371ebe2f69",
            target: "packs/tg.tzf",
        },
    },
    TinyAsrPack {
        id: "th-lo",
        languages: &["th", "lo"],
        file: TinyAsrFile {
            path: "models/th-lo.tzf.gz",
            bytes: 36804870,
            sha256: "0293cfe94a3a344c308365e348570427d6436f7bcc737da961d69eedc4c2b7d8",
            target: "packs/th-lo.tzf",
        },
    },
    TinyAsrPack {
        id: "tk",
        languages: &["tk"],
        file: TinyAsrFile {
            path: "models/tk.tzf.gz",
            bytes: 36778359,
            sha256: "17c8a03f92f6a80f3d20536fea81b685b8fe801f7b2226c767cf0f27fb27c967",
            target: "packs/tk.tzf",
        },
    },
    TinyAsrPack {
        id: "tr-az",
        languages: &["tr", "az"],
        file: TinyAsrFile {
            path: "models/tr-az.tzf.gz",
            bytes: 31313496,
            sha256: "8c24de3262e4615cb0734a32be7ebf9e48eaddf60d9a9bfd4f95d16bb0691a78",
            target: "packs/tr-az.tzf",
        },
    },
    TinyAsrPack {
        id: "tt-ba",
        languages: &["tt", "ba"],
        file: TinyAsrFile {
            path: "models/tt-ba.tzf.gz",
            bytes: 37754681,
            sha256: "3417ec872ce7cd9fff0935534a01d788d05b66d5c3e1b6c84f2b46d020442052",
            target: "packs/tt-ba.tzf",
        },
    },
    TinyAsrPack {
        id: "uz",
        languages: &["uz"],
        file: TinyAsrFile {
            path: "models/uz.tzf.gz",
            bytes: 34192838,
            sha256: "28593eb4d94907077162a508c3953913e25ee1ae7e1c49888812e86e4a955546",
            target: "packs/uz.tzf",
        },
    },
    TinyAsrPack {
        id: "vi",
        languages: &["vi"],
        file: TinyAsrFile {
            path: "models/vi.tzf.gz",
            bytes: 36794068,
            sha256: "57435cb0ccc03aabd571b15fe550dcb5474f7abc75d4e7f541aaa7d5cf6d25fe",
            target: "packs/vi.tzf",
        },
    },
    TinyAsrPack {
        id: "yue",
        languages: &["yue"],
        file: TinyAsrFile {
            path: "models/yue.tzf.gz",
            bytes: 39728127,
            sha256: "8e7cce5aed5c546930259bb7f0eb5073b72194c2a403775b5b30e00c32fec29e",
            target: "packs/yue.tzf",
        },
    },
    TinyAsrPack {
        id: "zh",
        languages: &["zh"],
        file: TinyAsrFile {
            path: "models/zh.tzf.gz",
            bytes: 37248428,
            sha256: "533cd1ccf30fc6f4e0308dfa81f80f0323bacc51a927c1850a24e7a8e176bb59",
            target: "packs/zh.tzf",
        },
    },
];

fn shared_file(target: &str) -> &'static TinyAsrFile {
    TINYASR_SHARED_FILES
        .iter()
        .find(|file| file.target == target)
        .expect("shared TinyASR file is listed")
}

fn default_bundle_files() -> Vec<&'static TinyAsrFile> {
    let mut files: Vec<&'static TinyAsrFile> = TINYASR_SHARED_FILES.iter().collect();
    for id in TINYASR_DEFAULT_PACKS {
        if let Some(pack) = TINYASR_PACKS.iter().find(|pack| pack.id == *id) {
            files.push(&pack.file);
        }
    }
    files
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TinyAsrState {
    Missing,
    Downloading,
    Verifying,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TinyAsrPackStatus {
    pub id: String,
    pub languages: Vec<String>,
    pub bytes: u64,
    pub installed: bool,
    pub default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TinyAsrStatus {
    pub state: TinyAsrState,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
    pub directory: Option<String>,
    pub model_id: String,
    pub name: String,
    pub license: String,
    pub source: String,
    pub version: String,
    pub page_url: String,
    pub installed_packs: Vec<String>,
    pub packs: Vec<TinyAsrPackStatus>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TinyAsrTranscript {
    pub text: String,
    pub language: String,
}

struct TinyAsrSlot {
    state: TinyAsrState,
    bytes: u64,
    total: u64,
    error: Option<String>,
}

pub struct TinyAsrRuntime {
    cache_dir: PathBuf,
    slot: Mutex<TinyAsrSlot>,
    operation: Mutex<()>,
    /// Recognizers in memory by pack id. Reading one from disk takes longer than
    /// recognizing a whole sentence with it.
    loaded: Mutex<HashMap<&'static str, Arc<tinyasr::Models>>>,
    detector: Mutex<Option<tinyasr::lid::Model>>,
}

impl TinyAsrRuntime {
    pub fn new(data_dir: &Path) -> Self {
        let cache_dir = data_dir.join("models").join("tinyasr");
        let runtime = Self {
            cache_dir,
            slot: Mutex::new(TinyAsrSlot {
                state: TinyAsrState::Missing,
                bytes: 0,
                total: 0,
                error: None,
            }),
            operation: Mutex::new(()),
            loaded: Mutex::new(HashMap::new()),
            detector: Mutex::new(None),
        };
        runtime.adopt();
        runtime
    }

    fn adopt(&self) {
        let (installed, total) = self.default_bundle_progress();
        let ready = self.usable();
        let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
        slot.total = total;
        slot.bytes = installed;
        slot.state = if ready {
            TinyAsrState::Ready
        } else {
            TinyAsrState::Missing
        };
    }

    fn target_path(&self, file: &TinyAsrFile) -> PathBuf {
        self.cache_dir.join(file.target)
    }

    fn file_installed(&self, file: &TinyAsrFile) -> bool {
        self.target_path(file).is_file()
    }

    fn installed_packs(&self) -> Vec<&'static TinyAsrPack> {
        TINYASR_PACKS
            .iter()
            .filter(|pack| self.file_installed(&pack.file))
            .collect()
    }

    fn usable(&self) -> bool {
        self.file_installed(shared_file("silero_vad.onnx")) && !self.installed_packs().is_empty()
    }

    fn default_bundle_progress(&self) -> (u64, u64) {
        let files = default_bundle_files();
        let total = files.iter().map(|file| file.bytes).sum();
        let installed = files
            .iter()
            .filter(|file| self.file_installed(file))
            .map(|file| file.bytes)
            .sum();
        (installed, total)
    }

    pub fn status(&self) -> TinyAsrStatus {
        let (installed, total) = self.default_bundle_progress();
        let ready = self.usable();
        let (state, bytes, error) = {
            let slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
            match slot.state {
                TinyAsrState::Downloading | TinyAsrState::Verifying => {
                    (slot.state, slot.bytes, slot.error.clone())
                }
                TinyAsrState::Failed => (TinyAsrState::Failed, slot.bytes, slot.error.clone()),
                _ if ready => (TinyAsrState::Ready, installed, None),
                _ => (TinyAsrState::Missing, installed, None),
            }
        };
        TinyAsrStatus {
            state,
            bytes_downloaded: bytes,
            total_bytes: total,
            error,
            directory: Some(self.cache_dir.to_string_lossy().into_owned()),
            model_id: TINYASR_MODEL_ID.to_owned(),
            name: TINYASR_NAME.to_owned(),
            license: TINYASR_LICENSE.to_owned(),
            source: TINYASR_SOURCE.to_owned(),
            version: format!("{TINYASR_REPOSITORY}@{TINYASR_REVISION}"),
            page_url: TINYASR_PAGE_URL.to_owned(),
            installed_packs: self
                .installed_packs()
                .into_iter()
                .map(|pack| pack.id.to_owned())
                .collect(),
            packs: TINYASR_PACKS
                .iter()
                .map(|pack| TinyAsrPackStatus {
                    id: pack.id.to_owned(),
                    languages: pack
                        .languages
                        .iter()
                        .map(|lang| (*lang).to_owned())
                        .collect(),
                    bytes: pack.file.bytes,
                    installed: self.file_installed(&pack.file),
                    default: TINYASR_DEFAULT_PACKS.contains(&pack.id),
                })
                .collect(),
            active: false,
        }
    }

    fn set_progress(&self, state: TinyAsrState, bytes: u64, total: u64) {
        let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
        slot.state = state;
        slot.bytes = bytes;
        slot.total = total;
        slot.error = None;
    }

    fn mark_failed(&self, error: &EngineError) {
        let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
        slot.state = TinyAsrState::Failed;
        slot.error = Some(error.to_string());
    }

    fn mark_ready(&self) {
        let (installed, total) = self.default_bundle_progress();
        let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
        slot.state = TinyAsrState::Ready;
        slot.bytes = installed;
        slot.total = total;
        slot.error = None;
    }

    /// Download and verify the shared runtime files plus either the default
    /// language packs (`pack == None`) or one specific pack id.
    pub fn prepare(&self, pack: Option<&str>) -> Result<(), EngineError> {
        let _operation = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut files: Vec<&'static TinyAsrFile> = TINYASR_SHARED_FILES.iter().collect();
        match pack {
            Some(id) => {
                let id = id.trim();
                let pack = TINYASR_PACKS
                    .iter()
                    .find(|pack| pack.id == id)
                    .ok_or_else(|| {
                        EngineError::TinyAsr(format!("unknown TinyASR language pack: {id}"))
                    })?;
                files.push(&pack.file);
            }
            None => {
                for id in TINYASR_DEFAULT_PACKS {
                    if let Some(pack) = TINYASR_PACKS.iter().find(|pack| pack.id == *id) {
                        files.push(&pack.file);
                    }
                }
            }
        }
        let total: u64 = files.iter().map(|file| file.bytes).sum();
        let mut done: u64 = files
            .iter()
            .filter(|file| self.file_installed(file))
            .map(|file| file.bytes)
            .sum();
        self.set_progress(TinyAsrState::Downloading, done, total);
        for file in files {
            if self.file_installed(file) {
                continue;
            }
            if let Err(error) = self.fetch_file(file, done, total) {
                self.mark_failed(&error);
                return Err(error);
            }
            done += file.bytes;
            self.set_progress(TinyAsrState::Downloading, done, total);
        }
        self.mark_ready();
        Ok(())
    }

    fn fetch_file(
        &self,
        file: &TinyAsrFile,
        base_done: u64,
        total: u64,
    ) -> Result<(), EngineError> {
        let target = self.target_path(file);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let downloads = self.cache_dir.join(".downloads");
        fs::create_dir_all(&downloads)?;
        let temp = downloads.join(format!("{}.gz.part", file.target.replace('/', "_")));
        let url = format!(
            "https://huggingface.co/{TINYASR_REPOSITORY}/resolve/{TINYASR_REVISION}/{}",
            file.path
        );
        let client = Client::builder()
            .redirect(Policy::limited(8))
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|error| EngineError::TinyAsr(format!("http client: {error}")))?;
        let mut response = client.get(&url).send().map_err(|error| {
            EngineError::TinyAsr(format!("could not download {}: {error}", file.path))
        })?;
        if !response.status().is_success() {
            return Err(EngineError::TinyAsr(format!(
                "could not download {}: HTTP {}",
                file.path,
                response.status()
            )));
        }
        self.set_progress(TinyAsrState::Downloading, base_done, total);
        let mut out = File::create(&temp)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; 256 * 1024];
        let mut written: u64 = 0;
        let mut reported: u64 = 0;
        loop {
            let read = response.read(&mut buffer).map_err(|error| {
                EngineError::TinyAsr(format!(
                    "download of {} was interrupted: {error}",
                    file.path
                ))
            })?;
            if read == 0 {
                break;
            }
            out.write_all(&buffer[..read])?;
            hasher.update(&buffer[..read]);
            written += read as u64;
            if written - reported >= DOWNLOAD_PROGRESS_STEP {
                reported = written;
                let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
                slot.state = TinyAsrState::Downloading;
                slot.bytes = base_done + written.min(file.bytes);
                slot.total = total;
            }
        }
        out.flush()?;
        drop(out);
        let digest: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if digest != file.sha256 {
            let _ = fs::remove_file(&temp);
            return Err(EngineError::TinyAsr(format!(
                "{} failed the sha256 check: expected {}, found {digest}",
                file.path, file.sha256
            )));
        }
        self.set_progress(TinyAsrState::Verifying, base_done + file.bytes, total);
        let partial = target.with_extension("part");
        let mut decoder = GzDecoder::new(File::open(&temp)?);
        let mut destination = File::create(&partial)?;
        std::io::copy(&mut decoder, &mut destination).map_err(|error| {
            EngineError::TinyAsr(format!("could not unpack {}: {error}", file.path))
        })?;
        destination.flush()?;
        drop(destination);
        fs::rename(&partial, &target)?;
        let _ = fs::remove_file(&temp);
        Ok(())
    }

    pub fn ensure_ready(&self) -> Result<(), EngineError> {
        if self.usable() {
            return Ok(());
        }
        Err(EngineError::TinyAsr(
            "download the TinyASR speech model first".to_owned(),
        ))
    }

    /// Transcribe a 16 kHz mono PCM16 WAV recording.
    pub fn transcribe_wav(
        &self,
        wav: &[u8],
        language_mode: LanguageMode,
        language: &str,
    ) -> Result<TinyAsrTranscript, EngineError> {
        let samples = decode_pcm16_wav(wav)?;
        self.transcribe(&samples, language_mode, language)
    }

    pub fn transcribe(
        &self,
        samples: &[f32],
        language_mode: LanguageMode,
        language: &str,
    ) -> Result<TinyAsrTranscript, EngineError> {
        self.ensure_ready()?;
        if samples.is_empty() {
            return Ok(TinyAsrTranscript {
                text: String::new(),
                language: String::new(),
            });
        }
        let hint = language_hint(language_mode, language);
        let (pack, lang) = self.choose_pack(samples, hint.as_deref())?;
        self.transcribe_in(pack, &lang, samples, &[], 0.0)
    }

    /// Recognize a finished recording in one known language, preferring these
    /// phrases by `boost`.
    pub(crate) fn transcribe_in(
        &self,
        pack: &'static TinyAsrPack,
        lang: &str,
        samples: &[f32],
        phrases: &[&str],
        boost: f32,
    ) -> Result<TinyAsrTranscript, EngineError> {
        let models = self.models(pack)?;
        let mut transcription = tinyasr::Transcription::new(&models, lang, tinyasr::DEFAULT_BEAM)
            .map_err(|error| {
            EngineError::TinyAsr(format!("could not start TinyASR recognition: {error}"))
        })?;
        transcription.set_context_phrases(phrases, boost);
        transcription.push(samples);
        transcription.finish();
        let mut text = String::new();
        for piece in transcription {
            append_words(&mut text, &piece);
        }
        Ok(TinyAsrTranscript {
            text: text.trim().to_owned(),
            language: lang.to_owned(),
        })
    }

    /// The recognizer of one language pack, read from disk only the first time.
    pub(crate) fn models(
        &self,
        pack: &'static TinyAsrPack,
    ) -> Result<Arc<tinyasr::Models>, EngineError> {
        let mut loaded = self
            .loaded
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(models) = loaded.get(pack.id) {
            return Ok(Arc::clone(models));
        }
        let vad_path = self.target_path(shared_file("silero_vad.onnx"));
        let mut models = tinyasr::Models::load_file(self.target_path(&pack.file), &vad_path)
            .map_err(|error| {
                EngineError::TinyAsr(format!(
                    "could not load the TinyASR model {}: {error}",
                    pack.id
                ))
            })?;
        let para_path = self.target_path(shared_file("tinypar.tpar"));
        if para_path.is_file() {
            let _ = models.set_para_file(Some(&para_path));
        }
        let threads = std::thread::available_parallelism()
            .map(|count| count.get().min(8))
            .unwrap_or(1)
            .max(1);
        models.set_threads(threads);
        let models = Arc::new(models);
        loaded.insert(pack.id, Arc::clone(&models));
        Ok(models)
    }

    /// Read what a conversation in these languages needs, before the first word.
    pub(crate) fn warm(&self, languages: &[String]) {
        for language in languages {
            if let Some(pack) = self.pack_for(language) {
                let _ = self.models(pack);
            }
        }
        // One pass over silence also loads the language detector.
        let _ = self.detect_language(&[0.0; 16_000], languages);
    }

    /// Give the memory back when nobody is talking any more.
    pub(crate) fn release(&self) {
        self.loaded
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        *self
            .detector
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
    }

    /// The Silero speech detector that ships with TinyASR.
    pub(crate) fn speech_detector(&self) -> Option<tinyasr::Vad> {
        let bytes = fs::read(self.target_path(shared_file("silero_vad.onnx"))).ok()?;
        tinyasr::Vad::from_onnx(&bytes).ok()
    }

    pub(crate) fn pack_for(&self, language: &str) -> Option<&'static TinyAsrPack> {
        self.installed_packs()
            .into_iter()
            .find(|pack| pack_has_language(pack, language))
    }

    /// Which language is spoken. Close relatives are easy to mix up in a short
    /// clip, so a language the user is not known to speak has to be certain.
    pub(crate) fn detect_language(&self, samples: &[f32], preferred: &[String]) -> Option<String> {
        const CERTAIN: f32 = 0.9;
        let mut slot = self
            .detector
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if slot.is_none() {
            let mut detector =
                tinyasr::lid::Model::from_file(self.target_path(shared_file("tinylid.bin")))
                    .ok()?;
            if let Ok(bytes) = fs::read(self.target_path(shared_file("silero_vad.onnx"))) {
                let _ = detector.set_vad(&bytes);
            }
            *slot = Some(detector);
        }
        let detector = slot.as_mut()?;
        let installed = self
            .installed_packs()
            .into_iter()
            .flat_map(|pack| pack.languages.iter().copied())
            .collect::<Vec<_>>();
        let known = installed
            .iter()
            .copied()
            .filter(|code| preferred.iter().any(|want| language_matches(code, want)))
            .collect::<Vec<_>>();
        let (detected, probability) = detector.detect(samples, &installed)?;
        if known.is_empty() || known.contains(&detected.as_str()) || probability >= CERTAIN {
            return Some(detected);
        }
        detector
            .detect(samples, &known)
            .map(|(language, _)| language)
    }

    fn choose_pack(
        &self,
        samples: &[f32],
        hint: Option<&str>,
    ) -> Result<(&'static TinyAsrPack, String), EngineError> {
        let installed = self.installed_packs();
        if let Some(hint) = hint {
            let pack = self.pack_for(hint).ok_or_else(|| {
                EngineError::TinyAsr(format!(
                    "no installed TinyASR language pack covers '{hint}'; installed packs: {}",
                    installed
                        .iter()
                        .map(|pack| pack.id)
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })?;
            let lang = pack
                .languages
                .iter()
                .find(|language| language_matches(language, hint))
                .copied()
                .unwrap_or(hint);
            return Ok((pack, lang.to_owned()));
        }
        if let Some(detected) = self.detect_language(samples, &preferred_languages(None))
            && let Some(pack) = self.pack_for(&detected)
        {
            return Ok((pack, detected));
        }
        if let Some(pack) = self.pack_for("en") {
            return Ok((pack, "en".to_owned()));
        }
        let pack = installed.first().copied().ok_or_else(|| {
            EngineError::TinyAsr("download the TinyASR speech model first".to_owned())
        })?;
        let lang = pack.languages.first().copied().unwrap_or("en");
        Ok((pack, lang.to_owned()))
    }
}

/// The languages this person most likely speaks to a computer: the one they
/// chose, English, and the language and country of the system ("en_SE" is
/// somebody in Sweden with an English desktop).
pub(crate) fn preferred_languages(hint: Option<&str>) -> Vec<String> {
    languages_of_locale(hint, &system_locale())
}

/// The language and country of the system. An app opened from the desktop on
/// macOS or Windows is not told them in its environment.
fn system_locale() -> String {
    let told = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()));
    if let Some(locale) = told {
        return locale;
    }
    let ask = |program: &str, args: &[&str]| {
        std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .filter(|locale| !locale.is_empty())
    };
    let found = if cfg!(target_os = "macos") {
        ask("defaults", &["read", "-g", "AppleLocale"])
    } else if cfg!(target_os = "windows") {
        ask(
            "powershell.exe",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[Globalization.CultureInfo]::CurrentCulture.Name",
            ],
        )
    } else {
        None
    };
    found.unwrap_or_default()
}

fn languages_of_locale(hint: Option<&str>, locale: &str) -> Vec<String> {
    let mut languages = Vec::new();
    let mut add = |language: &str| {
        let language = language.to_ascii_lowercase();
        if language.len() >= 2 && language != "posix" && !languages.contains(&language) {
            languages.push(language);
        }
    };
    if let Some(hint) = hint {
        add(hint);
    }
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let mut parts = name.split(['_', '-']);
    add(parts.next().unwrap_or_default());
    let country = parts.next().unwrap_or_default();
    if let Some((_, language)) = [
        ("SE", "sv"),
        ("NO", "no"),
        ("DK", "da"),
        ("IS", "is"),
        ("NL", "nl"),
        ("UA", "uk"),
        ("DE", "de"),
        ("FR", "fr"),
        ("ES", "es"),
        ("IT", "it"),
        ("PL", "pl"),
        ("FI", "fi"),
        ("PT", "pt"),
        ("BR", "pt"),
        ("JP", "ja"),
        ("KR", "ko"),
        ("CN", "zh"),
        ("VN", "vi"),
        ("TR", "tr"),
    ]
    .iter()
    .find(|(code, _)| *code == country)
    {
        add(language);
    }
    add("en");
    languages
}

fn language_matches(code: &str, hint: &str) -> bool {
    let normalize = |value: &str| value.trim().replace('_', "-").to_ascii_lowercase();
    let code = normalize(code);
    let hint = normalize(hint);
    code == hint || code.split('-').next() == Some(hint.as_str())
}

fn pack_has_language(pack: &TinyAsrPack, hint: &str) -> bool {
    pack.languages
        .iter()
        .any(|language| language_matches(language, hint))
}

fn normalize_language(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let base = trimmed.split(['-', '_']).next().unwrap_or(trimmed).trim();
    if base.is_empty() {
        None
    } else {
        Some(base.to_ascii_lowercase())
    }
}

pub(crate) fn language_hint(mode: LanguageMode, language: &str) -> Option<String> {
    match mode {
        LanguageMode::None => None,
        LanguageMode::Language => normalize_language(language),
        LanguageMode::Languages => {
            let list: Vec<String> = serde_json::from_str(language).unwrap_or_default();
            list.iter().find_map(|item| normalize_language(item))
        }
    }
}

pub(crate) fn append_words(text: &mut String, words: &[tinyasr::Word]) {
    for word in words {
        if word.text == "\n" || word.text == "\n\n" {
            text.push_str(&word.text);
            continue;
        }
        if !word.join && !text.is_empty() && !text.ends_with('\n') && !text.ends_with(' ') {
            text.push(' ');
        }
        text.push_str(&word.text);
    }
}

/// Decode the 16 kHz mono PCM16 WAV produced by `engine_speech::prepare_for_stt`.
fn decode_pcm16_wav(wav: &[u8]) -> Result<Vec<f32>, EngineError> {
    if wav.len() < 12 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err(EngineError::TinyAsr(
            "the recording is not a WAV file".to_owned(),
        ));
    }
    let mut offset = 12usize;
    let mut format: Option<(u16, u16, u16)> = None;
    let mut data: Option<&[u8]> = None;
    while offset + 8 <= wav.len() {
        let id = &wav[offset..offset + 4];
        let size = u32::from_le_bytes([
            wav[offset + 4],
            wav[offset + 5],
            wav[offset + 6],
            wav[offset + 7],
        ]) as usize;
        let body_start = offset + 8;
        let body_end = (body_start + size).min(wav.len());
        if id == b"fmt " && body_end - body_start >= 16 {
            let body = &wav[body_start..body_end];
            let audio_format = u16::from_le_bytes([body[0], body[1]]);
            let channels = u16::from_le_bytes([body[2], body[3]]);
            let bits = u16::from_le_bytes([body[14], body[15]]);
            format = Some((audio_format, channels, bits));
        } else if id == b"data" {
            data = Some(&wav[body_start..body_end]);
        }
        offset = body_start + size + (size & 1);
    }
    let (audio_format, channels, bits) = format
        .ok_or_else(|| EngineError::TinyAsr("the recording has no WAV format chunk".to_owned()))?;
    let pcm =
        data.ok_or_else(|| EngineError::TinyAsr("the recording has no audio data".to_owned()))?;
    if audio_format != 1 || channels != 1 || bits != 16 {
        return Err(EngineError::TinyAsr(format!(
            "TinyASR expects 16-bit mono PCM audio (found format {audio_format}, {channels} channels, {bits}-bit)"
        )));
    }
    let (pairs, _) = pcm.as_chunks::<2>();
    Ok(pairs
        .iter()
        .map(|pair| i16::from_le_bytes(*pair) as f32 / 32768.0)
        .collect())
}

impl Engine {
    fn inner_tinyasr_runtime(&self) -> Arc<TinyAsrRuntime> {
        Arc::clone(&self.inner.tinyasr)
    }

    pub fn tinyasr_status(&self) -> TinyAsrStatus {
        let mut status = self.inner_tinyasr_runtime().status();
        status.active = self
            .voice_settings()
            .map(|settings| settings.stt_engine == "tinyasr")
            .unwrap_or(false);
        status
    }

    pub async fn prepare_tinyasr_model(
        &self,
        pack: Option<String>,
    ) -> Result<TinyAsrStatus, EngineError> {
        let runtime = self.inner_tinyasr_runtime();
        let worker = Arc::clone(&runtime);
        tokio::task::spawn_blocking(move || worker.prepare(pack.as_deref())).await??;
        Ok(self.tinyasr_status())
    }

    /// Use TinyASR for microphone speech-to-text in voice mode.
    pub fn tinyasr_use_for_voice(&self) -> Result<crate::voice::VoiceStatus, EngineError> {
        self.inner_tinyasr_runtime().ensure_ready()?;
        let mut settings = self.voice_settings()?;
        settings.stt_engine = "tinyasr".to_owned();
        self.set_voice_settings(settings)
    }

    /// Transcribe a 16 kHz mono PCM16 WAV recording with TinyASR using an
    /// explicit language mode/hint.
    pub fn tinyasr_transcribe_wav(
        &self,
        wav: &[u8],
        language_mode: LanguageMode,
        language: &str,
    ) -> Result<TinyAsrTranscript, EngineError> {
        self.inner_tinyasr_runtime()
            .transcribe_wav(wav, language_mode, language)
    }

    pub(crate) fn tinyasr_runtime(&self) -> Arc<TinyAsrRuntime> {
        self.inner_tinyasr_runtime()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_join_respects_spaces_and_breaks() {
        let word = |text: &str, join: bool| tinyasr::Word {
            text: text.to_owned(),
            start: 0.0,
            end: 0.0,
            join,
        };
        let mut text = String::new();
        append_words(
            &mut text,
            &[
                word("Hello", false),
                word(",", true),
                word("world", false),
                word("\n", true),
                word("next", false),
            ],
        );
        assert_eq!(text, "Hello, world\nnext");
    }

    #[test]
    fn language_hint_handles_modes() {
        assert_eq!(language_hint(LanguageMode::None, "sv"), None);
        assert_eq!(
            language_hint(LanguageMode::Language, "sv-SE"),
            Some("sv".to_owned())
        );
        assert_eq!(
            language_hint(LanguageMode::Languages, "[\"sv\",\"en\"]"),
            Some("sv".to_owned())
        );
        assert_eq!(language_hint(LanguageMode::Languages, "not-json"), None);
    }

    #[test]
    fn likely_languages_follow_the_choice_the_locale_and_the_country() {
        assert_eq!(languages_of_locale(None, "en_SE.UTF-8"), ["en", "sv"]);
        assert_eq!(languages_of_locale(None, "sv_SE.UTF-8"), ["sv", "en"]);
        assert_eq!(languages_of_locale(Some("da"), "C"), ["da", "en"]);
    }

    #[test]
    fn default_packs_exist() {
        for id in TINYASR_DEFAULT_PACKS {
            assert!(TINYASR_PACKS.iter().any(|pack| pack.id == *id), "{id}");
        }
        assert!(pack_has_language(
            TINYASR_PACKS
                .iter()
                .find(|pack| pack.id == "nl-sv-no-da-is-af")
                .unwrap(),
            "sv"
        ));
        assert!(pack_has_language(
            TINYASR_PACKS
                .iter()
                .find(|pack| pack.id == "en-ru-uk")
                .unwrap(),
            "en"
        ));
    }

    #[test]
    fn decode_pcm16_wav_reads_samples() {
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + 4).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&32000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&4u32.to_le_bytes());
        wav.extend_from_slice(&16384i16.to_le_bytes());
        wav.extend_from_slice(&(-16384i16).to_le_bytes());
        let samples = decode_pcm16_wav(&wav).unwrap();
        assert_eq!(samples.len(), 2);
        assert!((samples[0] - 0.5).abs() < 1e-4);
        assert!((samples[1] + 0.5).abs() < 1e-4);
    }
}
