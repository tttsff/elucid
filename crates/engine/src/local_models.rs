//! Local uncensored agent models: pinned Hugging Face catalog, verified
//! downloads, hardware recommendation and a managed llama-server runtime.

use crate::engine::Engine;
use crate::error::EngineError;
use crate::omni::{HardwareInfo, system_hardware};
use engine_ai::ProviderKind;
use engine_store::Store;
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const SETTING_ACTIVE: &str = "local_models.active.v1";
const SETTING_BINARY: &str = "local_models.binary_path.v1";
const DEFAULT_SERVER_PORT: u16 = 19096;
const PORT_SCAN: u16 = 32;
const MEMORY_HEADROOM: u64 = 2 * 1024 * 1024 * 1024;
const DISK_HEADROOM: u64 = 2 * 1024 * 1024 * 1024;
const DOWNLOAD_PROGRESS_STEP: u64 = 512 * 1024;
const SERVER_LOAD_TIMEOUT: Duration = Duration::from_secs(300);
const PROVIDER_TIMEOUT_MS: u64 = 600_000;

pub struct LocalModelFile {
    pub path: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

pub struct LocalQuant {
    pub id: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub files: &'static [LocalModelFile],
}

impl LocalModel {
    /// Every file needed for one quant: its weight files plus the shared
    /// vision projector when the model has one.
    pub fn files_for_quant<'a>(
        &'a self,
        quant: &'a LocalQuant,
    ) -> impl Iterator<Item = &'a LocalModelFile> {
        quant.files.iter().chain(self.vision.iter())
    }

    pub fn quant_total_bytes(&self, quant: &LocalQuant) -> u64 {
        self.files_for_quant(quant).map(|file| file.bytes).sum()
    }

    pub fn has_vision(&self) -> bool {
        self.vision.is_some()
    }
}

pub struct LocalModel {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub source: &'static str,
    pub license: &'static str,
    pub params: &'static str,
    pub context_tokens: u32,
    pub repo: &'static str,
    pub revision: &'static str,
    /// Optional multimodal projector (mmproj) that lets a text GGUF see images.
    pub vision: Option<LocalModelFile>,
    pub quants: &'static [LocalQuant],
}

pub const LOCAL_MODELS: &[LocalModel] = &[
    LocalModel {
        id: "qwen4-35b-a3b",
        name: "Qwen4 35B-A3B Uncensored",
        description: "Qwen4 35B MoE (3B active) uncensored imatrix quant. Newest flagship for high-memory machines; fast for its size and strong at coding and tool use.",
        source: "AtomicChat/Qwen4-35B-A3B-Uncensored-GGUF · abliterated imatrix",
        license: "Apache-2.0",
        params: "35B · 3B active",
        context_tokens: 32_768,
        repo: "AtomicChat/Qwen4-35B-A3B-Uncensored-GGUF",
        revision: "5c806d5813624c54d62b49fdc89c80c8b067510e",
        vision: Some(LocalModelFile {
            path: "mmproj-Qwen4-35B-A3B-F16.gguf",
            bytes: 899283104,
            sha256: "2cbab98319622627295d8bc182e79e504e5417c868633119fe1c0037561f1855",
        }),
        quants: &[
            LocalQuant {
                id: "q8-0",
                label: "Q8_0",
                note: "Highest fidelity; needs the most memory and disk.",
                files: &[
                    LocalModelFile {
                        path: "Qwen4-35B-A3B-Uncensored-Q8_0-00001-of-00002.gguf",
                        bytes: 38232744224,
                        sha256: "66e3792b6bfccd284bc29cf8d59f436e01962caef4c3bb77940f2a4e09c14e98",
                    },
                    LocalModelFile {
                        path: "Qwen4-35B-A3B-Uncensored-Q8_0-00002-of-00002.gguf",
                        bytes: 21760487616,
                        sha256: "537fac733dd303202d4d13e517fd27eb0726b4e6452a45ae6540fa5db067ba0e",
                    },
                ],
            },
            LocalQuant {
                id: "q4-k-m",
                label: "Q4_K_M",
                note: "Recommended balance of quality and size.",
                files: &[
                    LocalModelFile {
                        path: "Qwen4-35B-A3B-Uncensored-AD-Q4_K_M-00001-of-00002.gguf",
                        bytes: 24496398624,
                        sha256: "0348b2cef11d8364a3c24da4ff85bcedda56e1d2bf32a8c6920f3045b107eb82",
                    },
                    LocalModelFile {
                        path: "Qwen4-35B-A3B-Uncensored-AD-Q4_K_M-00002-of-00002.gguf",
                        bytes: 14080315584,
                        sha256: "4efe6316660dd33f098820555c7f94b5c4d8c895421185b228314be08c8fd651",
                    },
                ],
            },
            LocalQuant {
                id: "iq3-s",
                label: "IQ3_S",
                note: "Smaller imatrix quant for limited memory.",
                files: &[
                    LocalModelFile {
                        path: "Qwen4-35B-A3B-Uncensored-AD-IQ3_S-00001-of-00002.gguf",
                        bytes: 19568091424,
                        sha256: "62aff77b4b3e26b23c6e1e50c3e9eb6f185585a4b9d5f2361789377de966d0dc",
                    },
                    LocalModelFile {
                        path: "Qwen4-35B-A3B-Uncensored-AD-IQ3_S-00002-of-00002.gguf",
                        bytes: 11520258240,
                        sha256: "49b857ad091ade192fedea77effbb613853803ec78cfef2a021d0502106ad089",
                    },
                ],
            },
        ],
    },
    LocalModel {
        id: "qwen3.8-27b-uncensored",
        name: "Qwen3.8 27B Uncensored",
        description: "Qwen3.8 27B uncensored GGUF with the MTP head retained. Strong general and coding model for 24 GB+ machines.",
        source: "JonathanColetti/Qwen3.8-27B-Uncensored-GGUF · uncensored · MTP",
        license: "Apache-2.0",
        params: "27B",
        context_tokens: 32_768,
        repo: "JonathanColetti/Qwen3.8-27B-Uncensored-GGUF",
        revision: "45d0fc0ad6cfcf9eeee6008ddaea925536409b18",
        vision: Some(LocalModelFile {
            path: "mmproj-Qwen3.8-27B-Uncensored-F16.gguf",
            bytes: 927606912,
            sha256: "5ac423f8a29059dc24e51bc6a43e9380dcd57a9347f28b62591e0b3f60b7081c",
        }),
        quants: &[
            LocalQuant {
                id: "q8-0",
                label: "Q8_0",
                note: "Highest fidelity; needs the most memory and disk.",
                files: &[LocalModelFile {
                    path: "Qwen3.8-27B-Uncensored-Q8_0.gguf",
                    bytes: 29047084448,
                    sha256: "fb2cb9aa5407264aec6698faf41183f337809352abe0bd8fb750c0b689f4ced2",
                }],
            },
            LocalQuant {
                id: "q5-k-m",
                label: "Q5_K_M",
                note: "High quality with a smaller memory footprint.",
                files: &[LocalModelFile {
                    path: "Qwen3.8-27B-Uncensored-Q5_K_M.gguf",
                    bytes: 19535701408,
                    sha256: "24780644a95f759a9aeeb228c3d852028f2fd40ce0b74d68134246ec4a959547",
                }],
            },
            LocalQuant {
                id: "q4-k-m",
                label: "Q4_K_M",
                note: "Recommended balance of quality and size.",
                files: &[LocalModelFile {
                    path: "Qwen3.8-27B-Uncensored-Q4_K_M.gguf",
                    bytes: 16810714528,
                    sha256: "4c5e2db039e9325ac7724c8846c71356a24ad1cdfa28002d73ecb6be645f9675",
                }],
            },
            LocalQuant {
                id: "iq4-xs",
                label: "IQ4_XS",
                note: "Compact i-quant with good quality.",
                files: &[LocalModelFile {
                    path: "Qwen3.8-27B-Uncensored-IQ4_XS.gguf",
                    bytes: 15309039008,
                    sha256: "53adc4bbed67044d662273356bbf3a50fdec667ac21bbf18d13e5815fbccc7f5",
                }],
            },
        ],
    },
    LocalModel {
        id: "muse-glimmer-1.5-30b",
        name: "Muse-Glimmer 1.5 30B Uncensored",
        description: "Muse-Glimmer 1.5 30B uncensored abliterated model from AtomicChat. Conversational and creative with high-quality GGUF quants.",
        source: "AtomicChat/Muse-Glimmer-1.5-30B-Uncensored-GGUF · abliterated",
        license: "Apache-2.0",
        params: "30B",
        context_tokens: 32_768,
        repo: "AtomicChat/Muse-Glimmer-1.5-30B-Uncensored-GGUF",
        revision: "374efede686a35eda293590226a672b71c10d2a2",
        vision: Some(LocalModelFile {
            path: "mmproj-Muse-Glimmer-1.5-30B-Uncensored-F16.gguf",
            bytes: 3849174048,
            sha256: "c59b3318db3e93dda9c60a651b4fcbff81451540946b5ee46ea1dfe1a8d146c7",
        }),
        quants: &[
            LocalQuant {
                id: "q8-0",
                label: "Q8_0",
                note: "Highest fidelity; needs the most memory and disk.",
                files: &[LocalModelFile {
                    path: "Muse-Glimmer-1.5-30B-Uncensored-Q8_0.gguf",
                    bytes: 29612982752,
                    sha256: "804a11de4dda3d941ff43a3e3fb279288d0d5cf27a92a1e0624ec807b3dd20d7",
                }],
            },
            LocalQuant {
                id: "q5-k-m",
                label: "Q5_K_M",
                note: "High quality with a smaller memory footprint.",
                files: &[LocalModelFile {
                    path: "Muse-Glimmer-1.5-30B-Uncensored-Q5_K_M.gguf",
                    bytes: 19811400416,
                    sha256: "5a2784cd68d257d42f2507a78ca6da02e13106ccd9dd054e3f64fc8d730878a1",
                }],
            },
            LocalQuant {
                id: "q4-k-m",
                label: "Q4_K_M",
                note: "Recommended balance of quality and size.",
                files: &[LocalModelFile {
                    path: "Muse-Glimmer-1.5-30B-Uncensored-Q4_K_M.gguf",
                    bytes: 16935316192,
                    sha256: "8550cacbb313e343263de526873a3b2300da712b92e7600be4e3b1301c7381a3",
                }],
            },
            LocalQuant {
                id: "q3-k-m",
                label: "Q3_K_M",
                note: "Smaller file for tight memory.",
                files: &[LocalModelFile {
                    path: "Muse-Glimmer-1.5-30B-Uncensored-Q3_K_M.gguf",
                    bytes: 13680542176,
                    sha256: "f0683380ee9dc1b22fcf3d70b9a684ca9561c5fb3e3440a64996e3e09ac20ef3",
                }],
            },
        ],
    },
    LocalModel {
        id: "gemma-4-26b-a4b-heretic",
        name: "Gemma 4 26B A4B Uncensored",
        description: "Gemma 4 26B A4B MoE (4B active) ultra-uncensored heretic fine-tune. Fast on modest GPUs with a 256K-capable base.",
        source: "llmfan46/gemma-4-26B-A4B-it-ultra-uncensored-heretic-GGUF · heretic",
        license: "Gemma 4 license",
        params: "26B · 4B active",
        context_tokens: 32_768,
        repo: "llmfan46/gemma-4-26B-A4B-it-ultra-uncensored-heretic-GGUF",
        revision: "382b5e6e0009dcb51be50c8301aeb1512442c449",
        vision: Some(LocalModelFile {
            path: "gemma-4-26B-A4B-it-mmproj-BF16.gguf",
            bytes: 1194828000,
            sha256: "b3ee6c97d5a5bb1ae9eb93bf14c1d1b51a0179a45ac1076b195931814c759e1e",
        }),
        quants: &[
            LocalQuant {
                id: "q8-0",
                label: "Q8_0",
                note: "Highest fidelity; needs the most memory and disk.",
                files: &[LocalModelFile {
                    path: "gemma-4-26B-A4B-it-ultra-uncensored-heretic-Q8_0.gguf",
                    bytes: 26859858464,
                    sha256: "c3d2d0ae681472a3634ad05348f769288844d794c338c8e22fea10acc1e76a14",
                }],
            },
            LocalQuant {
                id: "q5-k-m",
                label: "Q5_K_M",
                note: "High quality with a smaller memory footprint.",
                files: &[LocalModelFile {
                    path: "gemma-4-26B-A4B-it-ultra-uncensored-heretic-Q5_K_M.gguf",
                    bytes: 19132889632,
                    sha256: "ba7770ef0f90d3422edb249dcc17d5044cac580c5406cea5c90d8438a2d2266e",
                }],
            },
            LocalQuant {
                id: "q4-k-m",
                label: "Q4_K_M",
                note: "Recommended balance of quality and size.",
                files: &[LocalModelFile {
                    path: "gemma-4-26B-A4B-it-ultra-uncensored-heretic-Q4_K_M.gguf",
                    bytes: 16796015136,
                    sha256: "acae52237b2abba49223a346ff8154fa15489f103676e6d10107cfa099720e38",
                }],
            },
            LocalQuant {
                id: "q3-k-m",
                label: "Q3_K_M",
                note: "Smaller file for tight memory.",
                files: &[LocalModelFile {
                    path: "gemma-4-26B-A4B-it-ultra-uncensored-heretic-Q3_K_M.gguf",
                    bytes: 13286732832,
                    sha256: "b50de27ea0c22d05479b79a33250e8f896b51a7d205c52714103b51c5ef94eb4",
                }],
            },
        ],
    },
    LocalModel {
        id: "gemma-4-12b-heretic",
        name: "Gemma 4 12B Uncensored",
        description: "Gemma 4 12B uncensored heretic fine-tune with 94% fewer refusals. Good default on 12-16 GB laptops.",
        source: "llmfan46/gemma-4-12B-it-uncensored-heretic-GGUF · heretic",
        license: "Gemma 4 license",
        params: "12B",
        context_tokens: 32_768,
        repo: "llmfan46/gemma-4-12B-it-uncensored-heretic-GGUF",
        revision: "ced175ef8b93b1a26797c863ad19a933df581685",
        vision: Some(LocalModelFile {
            path: "gemma-4-12B-it-uncensored-heretic-mmproj-BF16.gguf",
            bytes: 175115328,
            sha256: "260bf379fb313557642b51f55699530cf76d3b76555ca84b7ac7434873512cef",
        }),
        quants: &[
            LocalQuant {
                id: "q8-0",
                label: "Q8_0",
                note: "Highest fidelity; needs the most memory and disk.",
                files: &[LocalModelFile {
                    path: "gemma-4-12B-it-uncensored-heretic-Q8_0.gguf",
                    bytes: 12669649056,
                    sha256: "a88061c9442e12aff20b670b1909acdd3c0939add274a1fc8fabf889cdc9b481",
                }],
            },
            LocalQuant {
                id: "q6-k",
                label: "Q6_K",
                note: "Very close to full quality in a smaller file.",
                files: &[LocalModelFile {
                    path: "gemma-4-12B-it-uncensored-heretic-Q6_K.gguf",
                    bytes: 9786024096,
                    sha256: "2ea1c682181462a9cab0f980b884a4f77b9bb5580551db1ed01f69a221232041",
                }],
            },
            LocalQuant {
                id: "q4-k-m",
                label: "Q4_K_M",
                note: "Recommended balance of quality and size.",
                files: &[LocalModelFile {
                    path: "gemma-4-12B-it-uncensored-heretic-Q4_K_M.gguf",
                    bytes: 8544075936,
                    sha256: "0930ee39b491bfef38c2d8d843576672648b2b0460ff8bd2870a35d4f50e6735",
                }],
            },
        ],
    },
    LocalModel {
        id: "inkling-2-mini",
        name: "Inkling 2 Mini Uncensored",
        description: "Inkling 2 Mini uncensored LoRA build. Compact multimodal-family model with AtomicChat imatrix quants.",
        source: "AtomicChat/Inkling-2-Mini-Uncensored-GGUF · uncensored LoRA",
        license: "Apache-2.0",
        params: "Mini",
        context_tokens: 32_768,
        repo: "AtomicChat/Inkling-2-Mini-Uncensored-GGUF",
        revision: "a1bdae364aa5bcb98ea30e74834cda71ab3f2626",
        vision: Some(LocalModelFile {
            path: "mmproj-Inkling-2-Mini-Uncensored-F16.gguf",
            bytes: 639348448,
            sha256: "5a72e0b6e2bef13c3f455f4edb85df0c752b92ff76ab46af879eae088163efe6",
        }),
        quants: &[
            LocalQuant {
                id: "q8-0",
                label: "Q8_0",
                note: "Highest fidelity; needs the most memory and disk.",
                files: &[LocalModelFile {
                    path: "Inkling-2-Mini-Uncensored-Q8_0.gguf",
                    bytes: 27820099328,
                    sha256: "6fd27246406fa346f4cf27f5253b2beec5da0586ee257801394fa39f6cc0ce1d",
                }],
            },
            LocalQuant {
                id: "q4-k",
                label: "AD Q4_K",
                note: "Recommended balance of quality and size.",
                files: &[LocalModelFile {
                    path: "Inkling-2-Mini-Uncensored-AD-Q4_K.gguf",
                    bytes: 16525559776,
                    sha256: "36e99f1f56ca33cb356f19d7e3822938f65af1cde978ad13170238928d4c955f",
                }],
            },
            LocalQuant {
                id: "iq2-m",
                label: "AD IQ2_M",
                note: "Smallest useful file; lower fidelity.",
                files: &[LocalModelFile {
                    path: "Inkling-2-Mini-Uncensored-AD-IQ2_M.gguf",
                    bytes: 8665091680,
                    sha256: "fca99d488bff5d401c8bc6b0110c5377c743f0ffb3a6d19c1ae4a3b9071fa2cd",
                }],
            },
        ],
    },
    LocalModel {
        id: "deepseek-v4-pro-qwen3.5-9b",
        name: "DeepSeek-V4-Pro Qwen3.5 9B Uncensored",
        description: "DeepSeek-V4-Pro Qwen3.5 9B uncensored heretic distillation. Reasoning-friendly 9B that fits 8-12 GB machines.",
        source: "mradermacher/DeepSeek-V4-Pro-Qwen3.5-9B-UNCENSORED-heretic-GGUF",
        license: "Apache-2.0",
        params: "9B",
        context_tokens: 32_768,
        repo: "mradermacher/DeepSeek-V4-Pro-Qwen3.5-9B-UNCENSORED-heretic-GGUF",
        revision: "a713868aa6cd2df2225dee8f77d1b8b07414d742",
        vision: Some(LocalModelFile {
            path: "DeepSeek-V4-Pro-Qwen3.5-9B-UNCENSORED-heretic.mmproj-Q8_0.gguf",
            bytes: 624230112,
            sha256: "21b2f36f6a4fd8302b68ebd4fc81cd62e12acaa0d6034a24e2dd6817cd5ce643",
        }),
        quants: &[
            LocalQuant {
                id: "q8-0",
                label: "Q8_0",
                note: "Highest fidelity; needs the most memory and disk.",
                files: &[LocalModelFile {
                    path: "DeepSeek-V4-Pro-Qwen3.5-9B-UNCENSORED-heretic.Q8_0.gguf",
                    bytes: 9786062688,
                    sha256: "75109e50a24e435e0670b5d8154f5507207d1566bff85ba58c6f02dcc2fdb840",
                }],
            },
            LocalQuant {
                id: "q6-k",
                label: "Q6_K",
                note: "Very close to full quality in a smaller file.",
                files: &[LocalModelFile {
                    path: "DeepSeek-V4-Pro-Qwen3.5-9B-UNCENSORED-heretic.Q6_K.gguf",
                    bytes: 7558903648,
                    sha256: "a0abb45272377b819c80dcf666e32f5249e7afda1f22cd1bed930baa35a785da",
                }],
            },
            LocalQuant {
                id: "q4-k-m",
                label: "Q4_K_M",
                note: "Recommended balance of quality and size.",
                files: &[LocalModelFile {
                    path: "DeepSeek-V4-Pro-Qwen3.5-9B-UNCENSORED-heretic.Q4_K_M.gguf",
                    bytes: 5780092768,
                    sha256: "b4363b5710a29a03cab49bc10df92ca688f891eba1a63cae912e4d96f3fd7a65",
                }],
            },
            LocalQuant {
                id: "q3-k-m",
                label: "Q3_K_M",
                note: "Smaller file for tight memory.",
                files: &[LocalModelFile {
                    path: "DeepSeek-V4-Pro-Qwen3.5-9B-UNCENSORED-heretic.Q3_K_M.gguf",
                    bytes: 4737611616,
                    sha256: "fc4da244a865eeb4203c86c9b0240e7e181d7723d400d5f2bb6f84ffbdf7d889",
                }],
            },
        ],
    },
    LocalModel {
        id: "deepseek-v4-pro-qwen3.5-4b",
        name: "DeepSeek-V4-Pro Qwen3.5 4B Uncensored",
        description: "DeepSeek-V4-Pro Qwen3.5 4B uncensored heretic distillation. Smallest and fastest entry; runs on 6-8 GB laptops.",
        source: "mradermacher/DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic-GGUF",
        license: "Apache-2.0",
        params: "4B",
        context_tokens: 32_768,
        repo: "mradermacher/DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic-GGUF",
        revision: "8b9d295420a253e789ab41c3f6099d06a0a492be",
        vision: Some(LocalModelFile {
            path: "DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic.mmproj-Q8_0.gguf",
            bytes: 366895008,
            sha256: "8213ca8a0b3fa60d0c592af4d8acc7b7fce79927629eade8563e8a35fb0a6972",
        }),
        quants: &[
            LocalQuant {
                id: "q8-0",
                label: "Q8_0",
                note: "Highest fidelity; needs the most memory and disk.",
                files: &[LocalModelFile {
                    path: "DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic.Q8_0.gguf",
                    bytes: 4610582592,
                    sha256: "0ddb4fa7bb5fc1766e767b3592d6eae0a912f734b19048089b9ef3d95039d3c8",
                }],
            },
            LocalQuant {
                id: "q4-k-m",
                label: "Q4_K_M",
                note: "Recommended balance of quality and size.",
                files: &[LocalModelFile {
                    path: "DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic.Q4_K_M.gguf",
                    bytes: 2783449152,
                    sha256: "1f4fc7260a536f3fbbb9bf23fe85f6fe7e544b7a858bedb6fc7f7000e7622b81",
                }],
            },
            LocalQuant {
                id: "q3-k-m",
                label: "Q3_K_M",
                note: "Smaller file for tight memory.",
                files: &[LocalModelFile {
                    path: "DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic.Q3_K_M.gguf",
                    bytes: 2318809152,
                    sha256: "cdf56f772febcbbde7b282c75b697500a87841ed9f3f0086f970995f5be4225d",
                }],
            },
        ],
    },
    LocalModel {
        id: "dory2-4b-abliterated",
        name: "NVIDIA Dory 2.0 4B Uncensored",
        description: "NVIDIA Nemotron Labs Dory 2.0 4B looped transformer, abliterated. Strong reasoning and coding benchmarks for a 4B model; needs a recent llama.cpp build with Dory 2.0 support.",
        source: "javiermtinez/NVIDIA-Nemotron-Labs-Dory2.0-4B-abliterated-GGUF · abliterated",
        license: "OpenMDW-1.1",
        params: "4B",
        context_tokens: 32_768,
        repo: "javiermtinez/NVIDIA-Nemotron-Labs-Dory2.0-4B-abliterated-GGUF",
        revision: "fbc996281c0a52aa97324f6904eefc15e14827fb",
        vision: None,
        quants: &[
            LocalQuant {
                id: "q4-k-m",
                label: "Q4_K_M",
                note: "Recommended balance of quality and size.",
                files: &[LocalModelFile {
                    path: "NVIDIA-Nemotron-Labs-Dory2.0-4B-abliterated-Q4_K_M.gguf",
                    bytes: 2693928128,
                    sha256: "db5385bfb08b0341a4fa6017387dad723045fb3a8e636f030cbdcf5315d14462",
                }],
            },
            LocalQuant {
                id: "q5-k-m",
                label: "Q5_K_M",
                note: "High quality with a smaller memory footprint.",
                files: &[LocalModelFile {
                    path: "NVIDIA-Nemotron-Labs-Dory2.0-4B-abliterated-Q5_K_M.gguf",
                    bytes: 3031299264,
                    sha256: "0f7709e1eafc3fa7f7e77e3be0fa648ce60dfd9d175780be2fa7140d052d293a",
                }],
            },
            LocalQuant {
                id: "q6-k",
                label: "Q6_K",
                note: "Very close to full quality in a smaller file.",
                files: &[LocalModelFile {
                    path: "NVIDIA-Nemotron-Labs-Dory2.0-4B-abliterated-Q6_K.gguf",
                    bytes: 3389756096,
                    sha256: "1253edfe620f2d38e0f4e67c31d84eb22d21e5771d7ee5b3f8303c92bb6bb365",
                }],
            },
            LocalQuant {
                id: "q8-0",
                label: "Q8_0",
                note: "Highest fidelity; needs the most memory and disk.",
                files: &[LocalModelFile {
                    path: "NVIDIA-Nemotron-Labs-Dory2.0-4B-abliterated-Q8_0.gguf",
                    bytes: 4386247872,
                    sha256: "24310ec44f3585bc79a2bccd576d98ab4f96fd9fe7219d7ad5bfdd3bc994df42",
                }],
            },
        ],
    },
];

pub fn local_model(id: &str) -> Option<&'static LocalModel> {
    LOCAL_MODELS.iter().find(|model| model.id == id)
}

pub fn local_quant(model: &LocalModel, id: &str) -> Option<&'static LocalQuant> {
    model.quants.iter().find(|quant| quant.id == id)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModelsStatusView {
    pub hardware: HardwareInfo,
    pub recommendation: LocalRecommendationView,
    pub models: Vec<LocalModelView>,
    pub server: LocalServerView,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRecommendationView {
    pub model_id: String,
    pub model_name: String,
    pub quant_id: String,
    pub quant_label: String,
    pub total_bytes: u64,
    pub reason: String,
    pub downloaded: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModelView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub source: String,
    pub license: String,
    pub params: String,
    pub context_tokens: u32,
    pub vision: bool,
    pub vision_bytes: u64,
    pub quants: Vec<LocalQuantView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalQuantView {
    pub id: String,
    pub label: String,
    pub note: String,
    pub total_bytes: u64,
    pub downloaded: bool,
    pub recommended: bool,
    pub fit_memory: bool,
    pub fit_disk: bool,
    pub state: String,
    pub bytes_downloaded: u64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalServerView {
    pub state: String,
    pub model_id: Option<String>,
    pub model_name: Option<String>,
    pub quant_id: Option<String>,
    pub port: Option<u16>,
    pub endpoint: Option<String>,
    pub error: Option<String>,
    pub binary_path: Option<String>,
    pub log_path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActiveLocalModel {
    model_id: String,
    quant_id: String,
}

#[derive(Clone)]
struct DownloadSlot {
    key: String,
    state: String,
    bytes: u64,
}

struct ServerSlot {
    child: Option<Child>,
    state: String,
    model_id: Option<String>,
    quant_id: Option<String>,
    port: Option<u16>,
    error: Option<String>,
    binary_path: Option<String>,
    log_path: PathBuf,
    generation: u64,
}

impl Default for ServerSlot {
    fn default() -> Self {
        Self {
            child: None,
            state: "stopped".to_owned(),
            model_id: None,
            quant_id: None,
            port: None,
            error: None,
            binary_path: None,
            log_path: PathBuf::new(),
            generation: 0,
        }
    }
}

struct LocalModelsInner {
    active_download: Option<DownloadSlot>,
    errors: HashMap<String, String>,
    verified: HashSet<String>,
    server: ServerSlot,
}

impl LocalModelsInner {
    fn new(log_path: PathBuf) -> Self {
        Self {
            active_download: None,
            errors: HashMap::new(),
            verified: HashSet::new(),
            server: ServerSlot {
                log_path,
                ..ServerSlot::default()
            },
        }
    }
}

pub(crate) struct LocalModelsRuntime {
    data_dir: PathBuf,
    store: Arc<Store>,
    inner: Mutex<LocalModelsInner>,
}

impl Drop for LocalModelsRuntime {
    fn drop(&mut self) {
        let child = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .server
            .child
            .take();
        if let Some(mut child) = child {
            terminate_child(&mut child);
        }
    }
}

fn quant_key(model_id: &str, quant_id: &str) -> String {
    format!("{model_id}:{quant_id}")
}

fn format_gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

fn sha256_file(path: &Path) -> Result<String, EngineError> {
    let mut handle = File::open(path).map_err(|error| {
        EngineError::LocalModels(format!("could not open {}: {error}", path.display()))
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        let read = handle.read(&mut buffer).map_err(|error| {
            EngineError::LocalModels(format!("could not read {}: {error}", path.display()))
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
        .collect::<String>())
}

fn verify_quant_file(path: &Path, file: &LocalModelFile) -> Result<(), EngineError> {
    let metadata = fs::metadata(path).map_err(|_| {
        EngineError::LocalModels(format!("model file is missing: {}", path.display()))
    })?;
    if metadata.len() != file.bytes {
        return Err(EngineError::LocalModels(format!(
            "model file {} is {} bytes, expected {}",
            path.display(),
            metadata.len(),
            file.bytes
        )));
    }
    let digest = sha256_file(path)?;
    if !digest.eq_ignore_ascii_case(file.sha256) {
        return Err(EngineError::LocalModels(format!(
            "model file {} failed SHA-256 verification",
            path.display()
        )));
    }
    Ok(())
}

fn marker_text(model: &LocalModel) -> String {
    format!("{}@{}", model.repo, model.revision)
}

fn detect_llama_server() -> Option<PathBuf> {
    for variable in ["ELUCID_LLAMA_SERVER", "LLAMA_SERVER"] {
        if let Some(value) = std::env::var_os(variable) {
            let path = PathBuf::from(value);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    let executable = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    if let Some(paths) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&paths) {
            let candidate = directory.join(executable);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let mut candidates = vec![
        PathBuf::from("/usr/local/bin").join(executable),
        PathBuf::from("/opt/homebrew/bin").join(executable),
        PathBuf::from("/usr/bin").join(executable),
    ];
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = PathBuf::from(home);
        candidates.push(home.join("Developer/llama.cpp/build/bin").join(executable));
        candidates.push(home.join("llama.cpp/build/bin").join(executable));
        candidates.push(home.join(".local/bin").join(executable));
        candidates.push(home.join("models/llama.cpp/build/bin").join(executable));
    }
    candidates.into_iter().find(|path| path.is_file())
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

fn tail_file(path: &Path, max_chars: usize) -> String {
    let Ok(content) = fs::read_to_string(path) else {
        return String::new();
    };
    let trimmed = content.trim();
    let chars = trimmed.chars().count();
    if chars <= max_chars {
        trimmed.to_owned()
    } else {
        trimmed.chars().skip(chars - max_chars).collect::<String>()
    }
}

fn llama_server_supports_reasoning_budget(binary: &Path) -> bool {
    let Ok(output) = engine_env::command(binary).arg("--help").output() else {
        return false;
    };
    String::from_utf8_lossy(&output.stdout).contains("--reasoning-budget")
        || String::from_utf8_lossy(&output.stderr).contains("--reasoning-budget")
}

fn llama_server_health(port: u16) -> bool {
    let Ok(client) = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
    else {
        return false;
    };
    client
        .get(format!("http://127.0.0.1:{port}/health"))
        .send()
        .is_ok_and(|response| response.status().is_success())
}

fn local_server_args(
    model: &LocalModel,
    quant: &LocalQuant,
    directory: &Path,
    port: u16,
    reasoning_budget: bool,
) -> Vec<std::ffi::OsString> {
    let main_file = directory.join(
        quant
            .files
            .first()
            .expect("quant has at least one weight file")
            .path,
    );
    let mut args: Vec<std::ffi::OsString> = vec![
        "--model".into(),
        main_file.into_os_string(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string().into(),
        "--ctx-size".into(),
        model.context_tokens.to_string().into(),
        "--n-gpu-layers".into(),
        "999".into(),
        "--alias".into(),
        model.id.into(),
    ];
    if let Some(vision) = &model.vision {
        args.push("--mmproj".into());
        args.push(directory.join(vision.path).into_os_string());
    }
    // reasoning models otherwise spend the whole agent token budget in
    // reasoning_content, which leaves the visible answer empty.
    if reasoning_budget {
        args.push("--reasoning-budget".into());
        args.push("0".into());
    }
    args
}

fn recommend_quant(
    model: &'static LocalModel,
    usable_memory: u64,
    disk_free: u64,
) -> (&'static LocalQuant, bool) {
    let fits = |quant: &LocalQuant| {
        model
            .quant_total_bytes(quant)
            .saturating_add(MEMORY_HEADROOM)
            <= usable_memory
            && (disk_free == 0
                || model.quant_total_bytes(quant).saturating_add(DISK_HEADROOM) <= disk_free)
    };
    if let Some(quant) = model.quants.iter().find(|quant| fits(quant)) {
        return (quant, true);
    }
    let smallest = model
        .quants
        .last()
        .expect("every local model has at least one quant")
        .id;
    let quant = local_quant(model, smallest).expect("fallback quant exists");
    (quant, false)
}

fn recommend_model(
    usable_memory: u64,
    disk_free: u64,
) -> (&'static LocalModel, &'static LocalQuant, String) {
    for model in LOCAL_MODELS {
        let (quant, fits) = recommend_quant(model, usable_memory, disk_free);
        if fits {
            return (
                model,
                quant,
                format!(
                    "{} · {} ({}) fits this computer. {}",
                    model.name,
                    quant.label,
                    format_gb(model.quant_total_bytes(quant)),
                    quant.note
                ),
            );
        }
    }
    let smallest_model = LOCAL_MODELS
        .last()
        .expect("the local model catalog is not empty");
    let (quant, _) = recommend_quant(smallest_model, usable_memory, disk_free);
    let total = smallest_model.quant_total_bytes(quant);
    let reason = if disk_free > 0 && total.saturating_add(DISK_HEADROOM) > disk_free {
        format!(
            "Only {} of disk space is free; free space before downloading {} · {} ({}).",
            format_gb(disk_free),
            smallest_model.name,
            quant.label,
            format_gb(total)
        )
    } else if total.saturating_add(MEMORY_HEADROOM) > usable_memory {
        format!(
            "Only {} of usable memory was detected. {} · {} ({}) is the smallest entry and may run slowly or need CPU offloading.",
            format_gb(usable_memory),
            smallest_model.name,
            quant.label,
            format_gb(total)
        )
    } else {
        format!(
            "{} · {} ({}) is the safest choice for this computer.",
            smallest_model.name,
            quant.label,
            format_gb(total)
        )
    };
    (smallest_model, quant, reason)
}

impl LocalModelsRuntime {
    pub(crate) fn new(data_dir: &Path, store: Arc<Store>) -> Self {
        let log_path = data_dir
            .join("models")
            .join("local-uncensored")
            .join("llama-server.log");
        Self {
            data_dir: data_dir.to_path_buf(),
            store,
            inner: Mutex::new(LocalModelsInner::new(log_path)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, LocalModelsInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn quant_dir(&self, model_id: &str, quant_id: &str) -> PathBuf {
        self.data_dir
            .join("models")
            .join("local-uncensored")
            .join(model_id)
            .join(quant_id)
    }

    fn is_installed_fast(&self, model: &LocalModel, quant: &LocalQuant) -> bool {
        let directory = self.quant_dir(model.id, quant.id);
        let marker = directory.join(".verified");
        let Ok(content) = fs::read_to_string(marker) else {
            return false;
        };
        if content.trim() != marker_text(model) {
            return false;
        }
        model.files_for_quant(quant).all(|file| {
            fs::metadata(directory.join(file.path))
                .is_ok_and(|metadata| metadata.len() == file.bytes)
        })
    }

    fn verify_quant(&self, model: &LocalModel, quant: &LocalQuant) -> Result<(), EngineError> {
        let key = quant_key(model.id, quant.id);
        if self.lock().verified.contains(&key) {
            return Ok(());
        }
        let directory = self.quant_dir(model.id, quant.id);
        for file in model.files_for_quant(quant) {
            verify_quant_file(&directory.join(file.path), file)?;
        }
        fs::write(directory.join(".verified"), marker_text(model))
            .map_err(|error| EngineError::LocalModels(error.to_string()))?;
        self.lock().verified.insert(key);
        Ok(())
    }

    pub(crate) fn download(
        self: &Arc<Self>,
        model_id: &str,
        quant_id: &str,
    ) -> Result<(), EngineError> {
        let model = local_model(model_id)
            .ok_or_else(|| EngineError::LocalModels(format!("unknown local model: {model_id}")))?;
        let quant = local_quant(model, quant_id).ok_or_else(|| {
            EngineError::LocalModels(format!("unknown quant for {model_id}: {quant_id}"))
        })?;
        if self.is_installed_fast(model, quant) {
            self.lock().errors.remove(&quant_key(model.id, quant.id));
            return Ok(());
        }
        let key = quant_key(model.id, quant.id);
        let mut inner = self.lock();
        if let Some(active) = &inner.active_download {
            if active.key == key {
                return Ok(());
            }
            return Err(EngineError::LocalModels(
                "another local model download is already running".to_owned(),
            ));
        }
        inner.errors.remove(&key);
        inner.active_download = Some(DownloadSlot {
            key,
            state: "downloading".to_owned(),
            bytes: 0,
        });
        drop(inner);
        let runtime = Arc::clone(self);
        let model_id = model.id.to_owned();
        let quant_id = quant.id.to_owned();
        std::thread::Builder::new()
            .name("elucid-local-model-download".into())
            .spawn(move || runtime.run_download(&model_id, &quant_id))
            .map_err(|error| {
                let mut inner = self.lock();
                inner.active_download = None;
                EngineError::LocalModels(format!("could not start download thread: {error}"))
            })?;
        Ok(())
    }

    fn run_download(&self, model_id: &str, quant_id: &str) {
        let key = quant_key(model_id, quant_id);
        let result = self.download_files(model_id, quant_id);
        let mut inner = self.lock();
        inner.active_download = None;
        match result {
            Ok(()) => {
                inner.verified.insert(key.clone());
                inner.errors.remove(&key);
            }
            Err(error) => {
                inner.errors.insert(key, error.to_string());
            }
        }
    }

    fn update_progress(&self, bytes: u64) {
        let mut inner = self.lock();
        if let Some(slot) = inner.active_download.as_mut() {
            slot.bytes = bytes;
        }
    }

    fn download_files(&self, model_id: &str, quant_id: &str) -> Result<(), EngineError> {
        let model = local_model(model_id)
            .ok_or_else(|| EngineError::LocalModels(format!("unknown local model: {model_id}")))?;
        let quant = local_quant(model, quant_id).ok_or_else(|| {
            EngineError::LocalModels(format!("unknown quant for {model_id}: {quant_id}"))
        })?;
        let directory = self.quant_dir(model.id, quant.id);
        fs::create_dir_all(&directory)?;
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
            .user_agent("Elucid/0.8 (local uncensored model downloader)")
            .build()
            .map_err(|error| EngineError::LocalModels(format!("HTTP client failed: {error}")))?;
        let mut completed = 0_u64;
        for file in model.files_for_quant(quant) {
            let final_path = directory.join(file.path);
            if final_path.is_file()
                && fs::metadata(&final_path).is_ok_and(|metadata| metadata.len() == file.bytes)
                && verify_quant_file(&final_path, file).is_ok()
            {
                completed = completed.saturating_add(file.bytes);
                self.update_progress(completed);
                continue;
            }
            let part_path = directory.join(format!("{}.part", file.path));
            let mut existing = fs::metadata(&part_path)
                .map(|metadata| metadata.len())
                .unwrap_or(0);
            if existing >= file.bytes {
                if existing == file.bytes && verify_quant_file(&part_path, file).is_ok() {
                    fs::rename(&part_path, &final_path)?;
                    completed = completed.saturating_add(file.bytes);
                    self.update_progress(completed);
                    continue;
                }
                let _ = fs::remove_file(&part_path);
                existing = 0;
            }
            let url = format!(
                "https://huggingface.co/{}/resolve/{}/{}",
                model.repo, model.revision, file.path
            );
            let mut request = client.get(&url);
            if existing > 0 {
                request = request.header("Range", format!("bytes={existing}-"));
            }
            let response = request.send().map_err(|error| {
                EngineError::LocalModels(format!(
                    "could not download {}: {}",
                    file.path,
                    error.without_url()
                ))
            })?;
            let status = response.status();
            let resuming = existing > 0 && status == reqwest::StatusCode::PARTIAL_CONTENT;
            if !status.is_success() {
                return Err(EngineError::LocalModels(format!(
                    "model file {} returned HTTP {}",
                    file.path, status
                )));
            }
            let start_offset = if resuming { existing } else { 0 };
            let remaining = file.bytes.saturating_sub(start_offset);
            if let Some(length) = response.content_length()
                && length != remaining
            {
                return Err(EngineError::LocalModels(format!(
                    "model file {} has Content-Length {length}, expected {remaining}",
                    file.path
                )));
            }
            let mut hasher = Sha256::new();
            let mut handle;
            if resuming {
                let mut existing_file = File::open(&part_path)?;
                let mut buffer = vec![0_u8; 256 * 1024];
                let mut hashed = 0_u64;
                loop {
                    let read = existing_file.read(&mut buffer)?;
                    if read == 0 {
                        break;
                    }
                    hashed += read as u64;
                    if hashed > start_offset {
                        break;
                    }
                    hasher.update(&buffer[..read]);
                }
                if hashed != start_offset {
                    let _ = fs::remove_file(&part_path);
                    return Err(EngineError::LocalModels(format!(
                        "partial file for {} changed while resuming",
                        file.path
                    )));
                }
                handle = fs::OpenOptions::new().append(true).open(&part_path)?;
                self.update_progress(completed.saturating_add(start_offset));
            } else {
                let _ = fs::remove_file(&part_path);
                handle = File::create(&part_path)?;
            }
            let mut reader = response.take(remaining.saturating_add(1));
            let mut buffer = vec![0_u8; 256 * 1024];
            let mut written = 0_u64;
            let mut reported = 0_u64;
            loop {
                let read = reader.read(&mut buffer).map_err(|error| {
                    EngineError::LocalModels(format!("download of {} failed: {error}", file.path))
                })?;
                if read == 0 {
                    break;
                }
                written += read as u64;
                if written > remaining {
                    let _ = fs::remove_file(&part_path);
                    return Err(EngineError::LocalModels(format!(
                        "model file {} was larger than expected",
                        file.path
                    )));
                }
                handle.write_all(&buffer[..read])?;
                hasher.update(&buffer[..read]);
                if written.saturating_sub(reported) >= DOWNLOAD_PROGRESS_STEP {
                    reported = written;
                    self.update_progress(
                        completed
                            .saturating_add(start_offset)
                            .saturating_add(written),
                    );
                }
            }
            drop(handle);
            if start_offset + written != file.bytes {
                return Err(EngineError::LocalModels(format!(
                    "model file {} downloaded {} bytes, expected {}; the partial file is kept for resume",
                    file.path,
                    start_offset + written,
                    file.bytes
                )));
            }
            let digest = hasher
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            if !digest.eq_ignore_ascii_case(file.sha256) {
                let _ = fs::remove_file(&part_path);
                return Err(EngineError::LocalModels(format!(
                    "model file {} failed SHA-256 verification",
                    file.path
                )));
            }
            fs::rename(&part_path, &final_path)?;
            completed = completed.saturating_add(file.bytes);
            self.update_progress(completed);
        }
        {
            let mut inner = self.lock();
            if let Some(slot) = inner.active_download.as_mut() {
                slot.state = "verifying".to_owned();
            }
        }
        fs::write(directory.join(".verified"), marker_text(model))
            .map_err(|error| EngineError::LocalModels(error.to_string()))?;
        Ok(())
    }

    fn resolve_server_binary(&self) -> Option<PathBuf> {
        if let Some(path) = self
            .store
            .app_setting(SETTING_BINARY)
            .ok()
            .flatten()
            .filter(|path| !path.trim().is_empty())
        {
            let candidate = PathBuf::from(path);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        detect_llama_server()
    }

    fn server_view_from_slot(&self, inner: &LocalModelsInner) -> LocalServerView {
        let slot = &inner.server;
        let model_name = slot
            .model_id
            .as_deref()
            .and_then(local_model)
            .map(|model| model.name.to_owned());
        LocalServerView {
            state: slot.state.clone(),
            model_id: slot.model_id.clone(),
            model_name,
            quant_id: slot.quant_id.clone(),
            port: slot.port,
            endpoint: slot.port.map(|port| format!("http://127.0.0.1:{port}/v1")),
            error: slot.error.clone(),
            binary_path: slot.binary_path.clone().or_else(|| {
                self.resolve_server_binary()
                    .map(|path| path.to_string_lossy().into_owned())
            }),
            log_path: slot.log_path.to_string_lossy().into_owned(),
        }
    }

    pub(crate) fn status(&self) -> LocalModelsStatusView {
        let hardware = system_hardware(&self.data_dir);
        let (rec_model, rec_quant, reason) =
            recommend_model(hardware.usable_memory_bytes, hardware.disk_free_bytes);
        let mut inner = self.lock();
        // Detect a dead server process without waiting for the monitor thread.
        if let Some(child) = inner.server.child.as_mut()
            && let Ok(Some(status)) = child.try_wait()
        {
            let log_tail = tail_file(&inner.server.log_path, 400);
            inner.server.child = None;
            inner.server.state = "failed".to_owned();
            inner.server.error = Some(format!(
                "llama-server exited ({status}){}",
                if log_tail.is_empty() {
                    String::new()
                } else {
                    format!(": {log_tail}")
                }
            ));
        }
        let active = inner.active_download.clone();
        let errors = inner.errors.clone();
        let server = self.server_view_from_slot(&inner);
        let mut models = Vec::new();
        for model in LOCAL_MODELS {
            let (model_recommended, _) = recommend_quant(
                model,
                hardware.usable_memory_bytes,
                hardware.disk_free_bytes,
            );
            let quants = model
                .quants
                .iter()
                .map(|quant| {
                    let key = quant_key(model.id, quant.id);
                    let downloaded = self.is_installed_fast(model, quant);
                    let fit_memory = model
                        .quant_total_bytes(quant)
                        .saturating_add(MEMORY_HEADROOM)
                        <= hardware.usable_memory_bytes;
                    let fit_disk = hardware.disk_free_bytes == 0
                        || model.quant_total_bytes(quant).saturating_add(DISK_HEADROOM)
                            <= hardware.disk_free_bytes;
                    let mut state = if downloaded {
                        "ready".to_owned()
                    } else {
                        "missing".to_owned()
                    };
                    let quant_total = model.quant_total_bytes(quant);
                    let mut bytes_downloaded = if downloaded { quant_total } else { 0 };
                    let mut error = errors.get(&key).cloned();
                    if let Some(slot) = &active
                        && slot.key == key
                    {
                        state = slot.state.clone();
                        bytes_downloaded = slot.bytes;
                        error = None;
                    } else if error.is_some() && state != "ready" {
                        state = "failed".to_owned();
                    }
                    LocalQuantView {
                        id: quant.id.to_owned(),
                        label: quant.label.to_owned(),
                        note: quant.note.to_owned(),
                        total_bytes: quant_total,
                        downloaded,
                        recommended: model_recommended.id == quant.id,
                        fit_memory,
                        fit_disk,
                        state,
                        bytes_downloaded,
                        error,
                    }
                })
                .collect();
            models.push(LocalModelView {
                id: model.id.to_owned(),
                name: model.name.to_owned(),
                description: model.description.to_owned(),
                source: model.source.to_owned(),
                license: model.license.to_owned(),
                params: model.params.to_owned(),
                context_tokens: model.context_tokens,
                vision: model.has_vision(),
                vision_bytes: model.vision.as_ref().map_or(0, |file| file.bytes),
                quants,
            });
        }
        let recommendation = LocalRecommendationView {
            model_id: rec_model.id.to_owned(),
            model_name: rec_model.name.to_owned(),
            quant_id: rec_quant.id.to_owned(),
            quant_label: rec_quant.label.to_owned(),
            total_bytes: rec_model.quant_total_bytes(rec_quant),
            reason,
            downloaded: self.is_installed_fast(rec_model, rec_quant),
        };
        LocalModelsStatusView {
            hardware,
            recommendation,
            models,
            server,
        }
    }

    fn free_port() -> Result<u16, EngineError> {
        for offset in 0..PORT_SCAN {
            let port = DEFAULT_SERVER_PORT + offset;
            if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
                return Ok(port);
            }
        }
        Err(EngineError::LocalModels(
            "no free loopback port found for llama-server (19096-19127)".to_owned(),
        ))
    }

    pub(crate) fn start_server(
        self: &Arc<Self>,
        model_id: &str,
        quant_id: &str,
    ) -> Result<LocalServerView, EngineError> {
        let model = local_model(model_id)
            .ok_or_else(|| EngineError::LocalModels(format!("unknown local model: {model_id}")))?;
        let quant = local_quant(model, quant_id).ok_or_else(|| {
            EngineError::LocalModels(format!("unknown quant for {model_id}: {quant_id}"))
        })?;
        if let Some(active) = &self.lock().active_download
            && active.key == quant_key(model.id, quant.id)
        {
            return Err(EngineError::LocalModels(
                "the model is still downloading".to_owned(),
            ));
        }
        if !self.is_installed_fast(model, quant) {
            return Err(EngineError::LocalModels(format!(
                "download {} · {} before using it",
                model.name, quant.label
            )));
        }
        {
            let mut inner = self.lock();
            if let Some(child) = inner.server.child.as_mut()
                && child.try_wait().ok().flatten().is_none()
                && inner.server.model_id.as_deref() == Some(model.id)
                && inner.server.quant_id.as_deref() == Some(quant.id)
            {
                let inner = &*inner;
                return Ok(self.server_view_from_slot(inner));
            }
        }
        self.verify_quant(model, quant)?;
        let binary = self.resolve_server_binary().ok_or_else(|| {
            EngineError::LocalModels(
                "llama-server was not found. Install llama.cpp (llama-server in PATH) or set ELUCID_LLAMA_SERVER to its full path."
                    .to_owned(),
            )
        })?;
        let old_child = {
            let mut inner = self.lock();
            inner.server.generation = inner.server.generation.wrapping_add(1);
            inner.server.state = "stopped".to_owned();
            inner.server.child.take()
        };
        if let Some(mut child) = old_child {
            terminate_child(&mut child);
        }
        let port = Self::free_port()?;
        let directory = self.quant_dir(model.id, quant.id);
        let log_path = self
            .data_dir
            .join("models")
            .join("local-uncensored")
            .join("llama-server.log");
        if let Some(parent) = log_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let log_handle = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;
        let log_error = log_handle.try_clone()?;
        let mut command = engine_env::command(&binary);
        let reasoning_budget = llama_server_supports_reasoning_budget(&binary);
        for arg in local_server_args(model, quant, &directory, port, reasoning_budget) {
            command.arg(arg);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(log_handle))
            .stderr(Stdio::from(log_error));
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let child = command.spawn().map_err(|error| {
            EngineError::LocalModels(format!("could not start llama-server: {error}"))
        })?;
        let generation = {
            let mut inner = self.lock();
            let generation = inner.server.generation;
            inner.server.child = Some(child);
            inner.server.state = "starting".to_owned();
            inner.server.model_id = Some(model.id.to_owned());
            inner.server.quant_id = Some(quant.id.to_owned());
            inner.server.port = Some(port);
            inner.server.error = None;
            inner.server.binary_path = Some(binary.to_string_lossy().into_owned());
            inner.server.log_path = log_path.clone();
            generation
        };
        if let Ok(encoded) = serde_json::to_string(&ActiveLocalModel {
            model_id: model.id.to_owned(),
            quant_id: quant.id.to_owned(),
        }) {
            let _ = self.store.set_app_setting(SETTING_ACTIVE, &encoded);
        }
        let runtime = Arc::clone(self);
        let log_path_for_monitor = log_path.clone();
        std::thread::Builder::new()
            .name("elucid-local-model-monitor".into())
            .spawn(move || {
                let started = Instant::now();
                loop {
                    {
                        let mut inner = runtime.lock();
                        if inner.server.generation != generation
                            || inner.server.child.is_none()
                        {
                            return;
                        }
                        if let Some(child) = inner.server.child.as_mut()
                            && let Ok(Some(status)) = child.try_wait()
                        {
                            let log_tail = tail_file(&log_path_for_monitor, 500);
                            inner.server.child = None;
                            inner.server.state = "failed".to_owned();
                            inner.server.error = Some(format!(
                                "llama-server exited ({status}){}",
                                if log_tail.is_empty() {
                                    String::new()
                                } else {
                                    format!(": {log_tail}")
                                }
                            ));
                            return;
                        }
                    }
                    if llama_server_health(port) {
                        let mut inner = runtime.lock();
                        if inner.server.generation == generation
                            && inner.server.child.is_some()
                        {
                            inner.server.state = "ready".to_owned();
                            inner.server.error = None;
                        }
                        return;
                    }
                    if started.elapsed() > SERVER_LOAD_TIMEOUT {
                        let mut inner = runtime.lock();
                        if inner.server.generation == generation {
                            let child = inner.server.child.take();
                            inner.server.state = "failed".to_owned();
                            inner.server.error = Some(format!(
                                "timed out after {} seconds waiting for llama-server to load the model; see {}",
                                SERVER_LOAD_TIMEOUT.as_secs(),
                                log_path_for_monitor.display()
                            ));
                            drop(inner);
                            if let Some(mut child) = child {
                                terminate_child(&mut child);
                            }
                        }
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
            })
            .map_err(|error| EngineError::LocalModels(error.to_string()))?;
        let inner = self.lock();
        Ok(self.server_view_from_slot(&inner))
    }

    pub(crate) fn stop_server(&self) -> LocalServerView {
        let child = {
            let mut inner = self.lock();
            inner.server.generation = inner.server.generation.wrapping_add(1);
            let child = inner.server.child.take();
            inner.server.state = "stopped".to_owned();
            inner.server.model_id = None;
            inner.server.quant_id = None;
            inner.server.port = None;
            inner.server.error = None;
            child
        };
        if let Some(mut child) = child {
            terminate_child(&mut child);
        }
        let _ = self.store.set_app_setting(SETTING_ACTIVE, "");
        let inner = self.lock();
        self.server_view_from_slot(&inner)
    }

    pub(crate) fn set_binary_path(&self, path: &str) -> Result<(), EngineError> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            self.store.set_app_setting(SETTING_BINARY, "")?;
            self.lock().server.binary_path = None;
            return Ok(());
        }
        let candidate = PathBuf::from(trimmed);
        if !candidate.is_file() {
            return Err(EngineError::LocalModels(format!(
                "llama-server binary not found at {trimmed}"
            )));
        }
        self.store.set_app_setting(SETTING_BINARY, trimmed)?;
        self.lock().server.binary_path = None;
        Ok(())
    }

    fn active_setting(&self) -> Option<ActiveLocalModel> {
        self.store
            .app_setting(SETTING_ACTIVE)
            .ok()
            .flatten()
            .and_then(|encoded| serde_json::from_str(&encoded).ok())
    }
}

impl Engine {
    pub(crate) fn local_models_runtime(&self) -> Arc<LocalModelsRuntime> {
        Arc::clone(&self.inner.local_models)
    }

    pub fn local_models_status(&self) -> LocalModelsStatusView {
        self.local_models_runtime().status()
    }

    pub fn local_model_download(
        &self,
        model_id: &str,
        quant_id: &str,
    ) -> Result<LocalModelsStatusView, EngineError> {
        let runtime = self.local_models_runtime();
        runtime.download(model_id, quant_id)?;
        Ok(runtime.status())
    }

    fn configure_local_provider(
        &self,
        model: &LocalModel,
        port: u16,
        make_default: bool,
    ) -> Result<(), EngineError> {
        let name = format!("Local {}", model.name);
        let existing = self
            .ai_providers()?
            .into_iter()
            .find(|provider| provider.name == name);
        let is_default = if make_default {
            true
        } else {
            existing
                .as_ref()
                .is_some_and(|provider| provider.is_default)
        };
        self.ai_save_provider(crate::ai::AiProviderInput {
            id: existing.map(|provider| provider.id),
            name,
            kind: ProviderKind::OpenAiCompatible,
            base_url: format!("http://127.0.0.1:{port}/v1"),
            model: model.id.to_owned(),
            timeout_ms: PROVIDER_TIMEOUT_MS,
            context_tokens: model.context_tokens,
            is_default,
        })?;
        Ok(())
    }

    pub async fn local_model_use(
        &self,
        model_id: &str,
        quant_id: &str,
    ) -> Result<LocalModelsStatusView, EngineError> {
        let runtime = self.local_models_runtime();
        let model_id_owned = model_id.to_owned();
        let quant_id_owned = quant_id.to_owned();
        let view = tokio::task::spawn_blocking(move || {
            runtime.start_server(&model_id_owned, &quant_id_owned)
        })
        .await??;
        if let Some(model) = local_model(model_id)
            && let Some(port) = view.port
        {
            self.configure_local_provider(model, port, true)?;
        }
        Ok(self.local_models_runtime().status())
    }

    pub fn local_model_set_binary_path(
        &self,
        path: &str,
    ) -> Result<LocalModelsStatusView, EngineError> {
        let runtime = self.local_models_runtime();
        runtime.set_binary_path(path)?;
        Ok(runtime.status())
    }

    pub fn local_model_stop(&self) -> Result<LocalModelsStatusView, EngineError> {
        let runtime = self.local_models_runtime();
        runtime.stop_server();
        Ok(runtime.status())
    }

    pub async fn local_models_autostart(&self) {
        let runtime = self.local_models_runtime();
        let Some(active) = runtime.active_setting() else {
            return;
        };
        let Some(model) = local_model(&active.model_id) else {
            return;
        };
        let Some(quant) = local_quant(model, &active.quant_id) else {
            return;
        };
        if !runtime.is_installed_fast(model, quant) {
            return;
        }
        let runtime_clone = Arc::clone(&runtime);
        let model_id = active.model_id.clone();
        let quant_id = active.quant_id.clone();
        let view = match tokio::task::spawn_blocking(move || {
            runtime_clone.start_server(&model_id, &quant_id)
        })
        .await
        {
            Ok(Ok(view)) => view,
            _ => return,
        };
        if let Some(port) = view.port {
            let _ = self.configure_local_provider(model, port, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_ids_and_hashes_are_unique_and_valid() {
        let mut model_ids = HashSet::new();
        let mut quant_keys = HashSet::new();
        for model in LOCAL_MODELS {
            assert!(model_ids.insert(model.id), "duplicate model {}", model.id);
            assert!(!model.quants.is_empty());
            for quant in model.quants {
                let key = quant_key(model.id, quant.id);
                assert!(quant_keys.insert(key.clone()), "duplicate quant {key}");
                assert!(!quant.files.is_empty());
                for file in model.files_for_quant(quant) {
                    assert_eq!(file.sha256.len(), 64, "{}", file.path);
                    assert!(file.sha256.chars().all(|ch| ch.is_ascii_hexdigit()));
                    assert!(file.bytes > 0);
                }
                assert!(
                    model.quant_total_bytes(quant)
                        >= quant.files.iter().map(|f| f.bytes).sum::<u64>()
                );
            }
        }
        assert!(LOCAL_MODELS.len() >= 9);
        let vision_models = LOCAL_MODELS
            .iter()
            .filter(|model| model.has_vision())
            .count();
        assert!(vision_models >= 8);
    }

    #[test]
    fn recommendation_scales_from_laptop_to_workstation() {
        let (model_low, quant_low, _) =
            recommend_model(6 * 1024 * 1024 * 1024, 100 * 1024 * 1024 * 1024);
        assert_eq!(model_low.id, "deepseek-v4-pro-qwen3.5-4b");
        assert_eq!(quant_low.id, "q4-k-m");
        let (model_mid, _, _) = recommend_model(16 * 1024 * 1024 * 1024, 100 * 1024 * 1024 * 1024);
        assert_eq!(model_mid.id, "gemma-4-26b-a4b-heretic");
        let (model_high, quant_high, _) =
            recommend_model(128 * 1024 * 1024 * 1024, 1000 * 1024 * 1024 * 1024);
        assert_eq!(model_high.id, "qwen4-35b-a3b");
        assert_eq!(quant_high.id, "q8-0");
    }

    #[test]
    fn launch_args_add_mmproj_only_when_the_model_sees_images() {
        let vision_model = local_model("deepseek-v4-pro-qwen3.5-4b").unwrap();
        let vision_quant = local_quant(vision_model, "q3-k-m").unwrap();
        let args = local_server_args(
            vision_model,
            vision_quant,
            Path::new("/models/ds4"),
            19100,
            true,
        )
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
        let mmproj = args
            .windows(2)
            .find(|pair| pair[0] == "--mmproj")
            .expect("--mmproj flag");
        assert!(
            mmproj[1].ends_with("DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic.mmproj-Q8_0.gguf")
        );
        assert!(args.iter().any(|arg| arg == "--reasoning-budget"));

        let text_model = local_model("dory2-4b-abliterated").unwrap();
        let text_quant = local_quant(text_model, "q4-k-m").unwrap();
        let text_args = local_server_args(
            text_model,
            text_quant,
            Path::new("/models/dory"),
            19101,
            false,
        );
        assert!(!text_args.iter().any(|arg| arg == "--mmproj"));
        assert!(!text_args.iter().any(|arg| arg == "--reasoning-budget"));
    }
}
